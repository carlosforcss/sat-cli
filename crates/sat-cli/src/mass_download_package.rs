use crate::mass_download_store::{self, RequestRecord};
use chrono::Utc;
use sat_mass_download::{MassDownloadClient, MassDownloadService};
use std::collections::HashSet;
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

pub async fn download_packages(
    client: &mut MassDownloadClient,
    record: &mut RequestRecord,
) -> Result<(), Box<dyn Error>> {
    let package_ids = record
        .last_verification
        .as_ref()
        .map(|verification| verification.package_ids.clone())
        .unwrap_or_default();
    let documents = crate::config_store::documents_folder(&record.rfc)?;
    let xml_directory = xml_directory(&documents, record.service);
    fs::create_dir_all(&xml_directory)?;
    let package_directory = documents
        .join("mass-download")
        .join(safe_component(&record.request_id)?);
    fs::create_dir_all(&package_directory)?;

    let mut failures = Vec::new();
    for package_id in package_ids {
        if record
            .packages
            .get(&package_id)
            .is_some_and(|progress| progress.extracted_at.is_some())
        {
            continue;
        }
        if let Err(error) = process_package(
            client,
            record,
            &xml_directory,
            &package_directory,
            &package_id,
        )
        .await
        {
            failures.push(format!("{package_id}: {error}"));
        }
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "one or more packages failed: {}",
            failures.join("; ")
        ))
        .into())
    }
}

/// CFDI XML goes to the RFC document folder; retentions to its `retentions/` subfolder so
/// both kinds never mix.
fn xml_directory(documents: &Path, service: MassDownloadService) -> PathBuf {
    match service {
        MassDownloadService::Cfdi => documents.to_path_buf(),
        MassDownloadService::Retentions => documents.join("retentions"),
    }
}

async fn process_package(
    client: &mut MassDownloadClient,
    record: &mut RequestRecord,
    xml_directory: &Path,
    package_directory: &Path,
    package_id: &str,
) -> Result<(), Box<dyn Error>> {
    safe_component(package_id)?;
    let zip_path = package_directory.join(format!("{package_id}.zip"));
    if zip_path.exists() {
        validate_zip(&zip_path)?;
        let progress = record.packages.entry(package_id.to_owned()).or_default();
        if progress.saved_at.is_none() {
            progress.saved_at = Some(Utc::now());
            mass_download_store::save(record)?;
        }
    } else {
        let result = client.download(package_id).await?;
        if !result.status.is_success() {
            return Err(io::Error::other(format!(
                "SAT download failed with {}: {}",
                result.status.code, result.status.message
            ))
            .into());
        }
        let package = result.package.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "successful SAT download did not contain package bytes",
            )
        })?;
        atomic_write(&zip_path, &package)?;
        record
            .packages
            .entry(package_id.to_owned())
            .or_default()
            .saved_at = Some(Utc::now());
        mass_download_store::save(record)?;
        validate_zip(&zip_path)?;
    }

    extract_zip(&zip_path, xml_directory)?;
    record
        .packages
        .entry(package_id.to_owned())
        .or_default()
        .extracted_at = Some(Utc::now());
    mass_download_store::save(record)?;
    Ok(())
}

fn validate_zip(path: &Path) -> Result<(), Box<dyn Error>> {
    let file = File::open(path)?;
    ZipArchive::new(file).map(|_| ()).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "saved package {} is not a valid ZIP: {error}",
                path.display()
            ),
        )
        .into()
    })
}

fn extract_zip(path: &Path, documents: &Path) -> Result<(), Box<dyn Error>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut basenames = HashSet::new();
    let mut entries = Vec::with_capacity(archive.len());

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let entry_name = entry.name()?.into_owned();
        if entry.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("ZIP entry '{entry_name}' is a directory"),
            )
            .into());
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("ZIP entry '{entry_name}' is a symbolic link"),
            )
            .into());
        }
        let enclosed = entry.enclosed_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("ZIP entry '{entry_name}' has an unsafe path"),
            )
        })?;
        let basename = enclosed
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("ZIP entry '{entry_name}' has no UTF-8 basename"),
                )
            })?
            .to_owned();
        if Path::new(&basename)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("xml"))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("ZIP entry '{entry_name}' is not an XML file"),
            )
            .into());
        }
        if !basenames.insert(basename.to_ascii_lowercase()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("ZIP contains duplicate basename '{basename}'"),
            )
            .into());
        }
        let mut bytes = Vec::with_capacity(entry.size().try_into().unwrap_or(0));
        entry.read_to_end(&mut bytes)?;
        entries.push((basename, bytes));
    }

    let conflicts = entries
        .iter()
        .filter_map(|(basename, bytes)| {
            let destination = documents.join(basename);
            match fs::read(&destination) {
                Ok(existing) if existing != *bytes => Some(Ok(destination)),
                Ok(_) => None,
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => Some(Err(error)),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !conflicts.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "XML conflicts with existing files: {}",
                conflicts
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
        .into());
    }

    for (basename, bytes) in entries {
        let destination = documents.join(basename);
        match fs::read(&destination) {
            Ok(existing) if existing == bytes => continue,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("XML conflict appeared at {}", destination.display()),
                )
                .into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                atomic_write(&destination, &bytes)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), io::Error> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no UTF-8 name"))?;
    let temporary = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

fn safe_component(value: &str) -> Result<PathBuf, io::Error> {
    let mut components = Path::new(value).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(component)), None) if !value.is_empty() => {
            Ok(PathBuf::from(component))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsafe path component '{value}'"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::HOME_LOCK;
    use openssl::asn1::Asn1Time;
    use openssl::bn::{BigNum, MsbOption};
    use openssl::hash::MessageDigest;
    use openssl::pkey::PKey;
    use openssl::rsa::Rsa;
    use openssl::symm::Cipher;
    use openssl::x509::{X509NameBuilder, X509};
    use sat_mass_download::{
        DownloadDirection, Fiel, RequestState, ServiceEndpoints, ServiceStatus, SubmitResult,
        VerifyResult,
    };
    use std::ffi::OsString;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zip::write::SimpleFileOptions;

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut bytes);
            for (name, contents) in entries {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(contents).unwrap();
            }
            writer.finish().unwrap();
        }
        bytes.into_inner()
    }

    #[test]
    fn extracts_xml_and_skips_identical_existing_file() {
        let temporary = tempfile::tempdir().unwrap();
        let package = temporary.path().join("package.zip");
        fs::write(&package, zip(&[("nested/UUID.xml", b"<cfdi/>")])).unwrap();
        fs::write(temporary.path().join("UUID.xml"), b"<cfdi/>").unwrap();

        extract_zip(&package, temporary.path()).unwrap();
        assert_eq!(
            fs::read(temporary.path().join("UUID.xml")).unwrap(),
            b"<cfdi/>"
        );
    }

    #[test]
    fn rejects_parent_traversal_without_writing_files() {
        let temporary = tempfile::tempdir().unwrap();
        let package = temporary.path().join("package.zip");
        fs::write(&package, zip(&[("../escape.xml", b"bad")])).unwrap();

        let error = extract_zip(&package, temporary.path()).unwrap_err();
        assert!(error.to_string().contains("unsafe path"));
        assert!(!temporary
            .path()
            .parent()
            .unwrap()
            .join("escape.xml")
            .exists());
    }

    #[test]
    fn differing_existing_xml_is_a_conflict_and_is_not_overwritten() {
        let temporary = tempfile::tempdir().unwrap();
        let package = temporary.path().join("package.zip");
        fs::write(&package, zip(&[("UUID.xml", b"downloaded")])).unwrap();
        let destination = temporary.path().join("UUID.xml");
        fs::write(&destination, b"existing").unwrap();

        let error = extract_zip(&package, temporary.path()).unwrap_err();
        assert!(error.to_string().contains("conflicts"));
        assert_eq!(fs::read(destination).unwrap(), b"existing");
        assert!(package.exists());
    }

    #[test]
    fn rejects_non_xml_entries_and_duplicate_basenames() {
        let temporary = tempfile::tempdir().unwrap();
        let non_xml = temporary.path().join("non-xml.zip");
        fs::write(&non_xml, zip(&[("readme.txt", b"no")])).unwrap();
        assert!(extract_zip(&non_xml, temporary.path()).is_err());

        let duplicate = temporary.path().join("duplicate.zip");
        fs::write(
            &duplicate,
            zip(&[("a/UUID.xml", b"one"), ("b/uuid.XML", b"two")]),
        )
        .unwrap();
        assert!(extract_zip(&duplicate, temporary.path()).is_err());
    }

    struct HomeOverride {
        previous: Option<OsString>,
    }

    impl HomeOverride {
        fn set(path: &Path) -> Self {
            let previous = std::env::var_os("HOME");
            std::env::set_var("HOME", path);
            Self { previous }
        }
    }

    impl Drop for HomeOverride {
        fn drop(&mut self) {
            if let Some(previous) = self.previous.take() {
                std::env::set_var("HOME", previous);
            } else {
                std::env::remove_var("HOME");
            }
        }
    }

    fn client(server: &MockServer) -> MassDownloadClient {
        let key = PKey::from_rsa(Rsa::generate(1024).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("C", "MX").unwrap();
        name.append_entry_by_text("2.5.4.45", "AAA010101AAA")
            .unwrap();
        name.append_entry_by_text("CN", "PACKAGE TEST").unwrap();
        let name = name.build();
        let mut serial = BigNum::new().unwrap();
        serial.rand(64, MsbOption::MAYBE_ZERO, false).unwrap();
        let serial = serial.to_asn1_integer().unwrap();
        let mut certificate = X509::builder().unwrap();
        certificate.set_version(2).unwrap();
        certificate.set_serial_number(&serial).unwrap();
        certificate.set_subject_name(&name).unwrap();
        certificate.set_issuer_name(&name).unwrap();
        certificate.set_pubkey(&key).unwrap();
        certificate
            .set_not_before(&Asn1Time::from_str_x509("20200101000000Z").unwrap())
            .unwrap();
        certificate
            .set_not_after(&Asn1Time::from_str_x509("20991231235959Z").unwrap())
            .unwrap();
        certificate.sign(&key, MessageDigest::sha256()).unwrap();
        let passphrase = b"fixture";
        let fiel = Fiel::from_der(
            certificate.build().to_der().unwrap(),
            key.private_key_to_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
                .unwrap(),
            passphrase,
        )
        .unwrap();
        MassDownloadClient::with_endpoints(
            fiel,
            ServiceEndpoints::new(
                format!("{}/authenticate", server.uri()),
                format!("{}/submit", server.uri()),
                format!("{}/verify", server.uri()),
                format!("{}/download", server.uri()),
            ),
        )
    }

    fn record() -> RequestRecord {
        let submit = SubmitResult {
            status: ServiceStatus {
                code: "5000".to_owned(),
                message: "accepted".to_owned(),
            },
            request_id: Some("request-1".to_owned()),
        };
        let now = Utc::now().naive_utc();
        let mut record = RequestRecord::from_submit(
            "request-1".to_owned(),
            "AAA010101AAA".to_owned(),
            MassDownloadService::Cfdi,
            DownloadDirection::Issued,
            now,
            now,
            &submit,
            Utc::now(),
        );
        record.apply_verification(
            &VerifyResult {
                status: ServiceStatus {
                    code: "5000".to_owned(),
                    message: "finished".to_owned(),
                },
                request_state: Some(RequestState::Finished),
                request_code: Some("5000".to_owned()),
                cfdi_count: Some(1),
                package_ids: vec!["package-1".to_owned()],
            },
            Utc::now(),
        );
        record
    }

    #[tokio::test]
    async fn restart_reuses_saved_zip_without_an_http_request() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        let documents = temporary.path().join("documents");
        let package_directory = documents.join("mass-download").join("request-1");
        fs::create_dir_all(&package_directory).unwrap();
        fs::write(
            package_directory.join("package-1.zip"),
            zip(&[("UUID.xml", b"<cfdi/>")]),
        )
        .unwrap();
        let mut record = record();
        record.packages.get_mut("package-1").unwrap().saved_at = Some(Utc::now());
        let server = MockServer::start().await;
        let mut client = client(&server);

        process_package(
            &mut client,
            &mut record,
            &documents,
            &package_directory,
            "package-1",
        )
        .await
        .unwrap();

        assert_eq!(fs::read(documents.join("UUID.xml")).unwrap(), b"<cfdi/>");
        assert!(record
            .packages
            .get("package-1")
            .unwrap()
            .extracted_at
            .is_some());
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(mass_download_store::load_by_id("request-1")
            .unwrap()
            .packages
            .get("package-1")
            .unwrap()
            .extracted_at
            .is_some());
    }

    #[tokio::test]
    async fn retention_packages_extract_into_retentions_folder() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        let documents = crate::config_store::documents_folder("AAA010101AAA").unwrap();
        let package_directory = documents.join("mass-download").join("request-1");
        fs::create_dir_all(&package_directory).unwrap();
        fs::write(
            package_directory.join("package-1.zip"),
            zip(&[("UUID.xml", b"<retenciones/>")]),
        )
        .unwrap();
        let mut record = record();
        record.service = MassDownloadService::Retentions;
        let server = MockServer::start().await;
        let mut client = client(&server);

        download_packages(&mut client, &mut record).await.unwrap();

        assert_eq!(
            fs::read(documents.join("retentions").join("UUID.xml")).unwrap(),
            b"<retenciones/>"
        );
        assert!(!documents.join("UUID.xml").exists());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn downloaded_package_is_saved_once_and_reused_for_extraction_retry() {
        use base64::Engine;

        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        let documents = temporary.path().join("documents");
        let package_directory = documents.join("mass-download").join("request-1");
        fs::create_dir_all(&package_directory).unwrap();
        let package = zip(&[("UUID.xml", b"<cfdi/>")]);
        let token_header =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#);
        let token_payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({ "exp": Utc::now().timestamp() + 3600 }))
                .unwrap(),
        );
        let token = format!("{token_header}.{token_payload}.fixture");
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/authenticate"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<Envelope><Body><AutenticaResult>{token}</AutenticaResult></Body></Envelope>"
            )))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/download"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<Envelope><Header><respuesta CodEstatus=\"5000\" Mensaje=\"ok\"/></Header><Body><Paquete>{}</Paquete></Body></Envelope>",
                base64::engine::general_purpose::STANDARD.encode(&package)
            )))
            .expect(1)
            .mount(&server)
            .await;
        let mut client = client(&server);
        let mut record = record();

        process_package(
            &mut client,
            &mut record,
            &documents,
            &package_directory,
            "package-1",
        )
        .await
        .unwrap();
        fs::remove_file(documents.join("UUID.xml")).unwrap();
        record.packages.get_mut("package-1").unwrap().extracted_at = None;
        process_package(
            &mut client,
            &mut record,
            &documents,
            &package_directory,
            "package-1",
        )
        .await
        .unwrap();

        assert_eq!(fs::read(documents.join("UUID.xml")).unwrap(), b"<cfdi/>");
        assert_eq!(
            fs::read(package_directory.join("package-1.zip")).unwrap(),
            package
        );
        server.verify().await;
    }
}
