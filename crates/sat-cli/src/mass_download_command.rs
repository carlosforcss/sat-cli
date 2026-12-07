use crate::args::{
    MassDownloadCommands, MassDownloadCredentialArgs, MassDownloadDirection,
    MassDownloadDownloadArgs, MassDownloadRequestArgs, MassDownloadServiceArg,
    MassDownloadStatusArgs,
};
use crate::mass_download_store::{self, RequestRecord};
use chrono::{NaiveDate, Utc};
use sat_crawler::{FielSource, LoginType};
use sat_mass_download::{
    DownloadDirection, Fiel, MassDownloadClient, MassDownloadService, Query, ServiceEndpoints,
    SubmitResult,
};
use serde::Serialize;
use std::collections::hash_map::{Entry, HashMap};
use std::error::Error;
use std::io;

/// Endpoints used for each service; tests point them at a mock server.
type EndpointsFor<'a> = &'a dyn Fn(MassDownloadService) -> ServiceEndpoints;

#[derive(Debug, Serialize)]
struct RequestAttempt {
    direction: DownloadDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<SubmitResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl RequestAttempt {
    fn failed(&self) -> bool {
        self.error.is_some()
            || self
                .result
                .as_ref()
                .is_none_or(|result| !result.status.is_success() || result.request_id.is_none())
    }
}

#[derive(Debug, Serialize)]
struct StatusAttempt {
    request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<RequestRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub async fn run(command: MassDownloadCommands) -> Result<(), Box<dyn Error>> {
    run_with_endpoints(command, &MassDownloadService::endpoints).await
}

async fn run_with_endpoints(
    command: MassDownloadCommands,
    endpoints: EndpointsFor<'_>,
) -> Result<(), Box<dyn Error>> {
    match command {
        MassDownloadCommands::List => {
            println!(
                "{}",
                serde_json::to_string(&mass_download_store::list_all()?)?
            );
            Ok(())
        }
        MassDownloadCommands::Request(arguments) => run_request(arguments, endpoints).await,
        MassDownloadCommands::Status(arguments) => run_status(arguments, endpoints).await,
        MassDownloadCommands::Download(arguments) => run_download(arguments, endpoints).await,
    }
}

async fn run_request(
    arguments: MassDownloadRequestArgs,
    endpoints: EndpointsFor<'_>,
) -> Result<(), Box<dyn Error>> {
    let service = MassDownloadService::from(arguments.service);
    let end_date = arguments
        .end_date
        .unwrap_or_else(|| Utc::now().date_naive());
    let start = date_start(arguments.start_date)?;
    let end = date_end(end_date)?;
    let directions: &[DownloadDirection] = match arguments.direction {
        MassDownloadDirection::Issued => &[DownloadDirection::Issued],
        MassDownloadDirection::Received => &[DownloadDirection::Received],
        MassDownloadDirection::Both => &[DownloadDirection::Issued, DownloadDirection::Received],
    };
    let fiel = load_fiel(&arguments.credentials)?;
    let rfc = fiel.rfc().to_owned();
    let mut client = MassDownloadClient::with_endpoints(fiel, endpoints(service));
    let mut attempts = Vec::with_capacity(directions.len());

    for &direction in directions {
        let attempt = match Query::new(start, end, direction) {
            Ok(query) => match client.submit(&query).await {
                Ok(result) => {
                    let mut error = None;
                    if let Some(request_id) = result.request_id.clone() {
                        let record = RequestRecord::from_submit(
                            request_id,
                            rfc.clone(),
                            service,
                            direction,
                            start,
                            end,
                            &result,
                            Utc::now(),
                        );
                        if let Err(store_error) = mass_download_store::save(&record) {
                            error = Some(store_error.to_string());
                        }
                    }
                    RequestAttempt {
                        direction,
                        result: Some(result),
                        error,
                    }
                }
                Err(error) => RequestAttempt {
                    direction,
                    result: None,
                    error: Some(error.to_string()),
                },
            },
            Err(error) => RequestAttempt {
                direction,
                result: None,
                error: Some(error.to_string()),
            },
        };
        attempts.push(attempt);
    }

    if attempts.len() == 1 {
        println!("{}", serde_json::to_string(&attempts[0])?);
    } else {
        println!("{}", serde_json::to_string(&attempts)?);
    }
    if attempts.iter().any(RequestAttempt::failed) {
        return Err(io::Error::other("one or more mass-download requests failed").into());
    }
    Ok(())
}

async fn run_status(
    arguments: MassDownloadStatusArgs,
    endpoints: EndpointsFor<'_>,
) -> Result<(), Box<dyn Error>> {
    if let Some(request_id) = arguments.request_id {
        let mut record = mass_download_store::load_by_id(&request_id)?;
        ensure_service_matches(&record, arguments.service)?;
        let fiel = load_fiel(&arguments.credentials)?;
        ensure_rfc_matches(&record, fiel.rfc())?;
        let mut client = MassDownloadClient::with_endpoints(fiel, endpoints(record.service));
        let result = client.verify(&request_id).await?;
        record.apply_verification(&result, Utc::now());
        mass_download_store::save(&record)?;
        println!("{}", serde_json::to_string(&record)?);
        if !result.status.is_success() {
            return Err(io::Error::other(format!(
                "SAT verification failed with {}: {}",
                result.status.code, result.status.message
            ))
            .into());
        }
        return Ok(());
    }

    debug_assert!(arguments.all);
    let fiel = load_fiel(&arguments.credentials)?;
    let rfc = fiel.rfc().to_owned();
    let mut unused_fiel = Some(fiel);
    let mut records = mass_download_store::records_for_rfc(&rfc)?;
    let only = arguments.service.map(MassDownloadService::from);
    records.retain(|record| {
        !record.is_terminal() && only.is_none_or(|service| record.service == service)
    });
    // Each service authenticates against its own SAT host, so it needs its own client.
    let mut clients = HashMap::new();
    let mut attempts = Vec::with_capacity(records.len());
    let mut failed = false;
    for mut record in records {
        let request_id = record.request_id.clone();
        let client = match clients.entry(record.service) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let fiel = match unused_fiel.take() {
                    Some(fiel) => fiel,
                    None => load_fiel(&arguments.credentials)?,
                };
                entry.insert(MassDownloadClient::with_endpoints(
                    fiel,
                    endpoints(record.service),
                ))
            }
        };
        match client.verify(&request_id).await {
            Ok(result) => {
                record.apply_verification(&result, Utc::now());
                match mass_download_store::save(&record) {
                    Ok(_) if result.status.is_success() => attempts.push(StatusAttempt {
                        request_id,
                        record: Some(record),
                        error: None,
                    }),
                    Ok(_) => {
                        failed = true;
                        attempts.push(StatusAttempt {
                            request_id,
                            record: Some(record),
                            error: Some(format!(
                                "SAT verification failed with {}: {}",
                                result.status.code, result.status.message
                            )),
                        });
                    }
                    Err(error) => {
                        failed = true;
                        attempts.push(StatusAttempt {
                            request_id,
                            record: Some(record),
                            error: Some(error.to_string()),
                        });
                    }
                }
            }
            Err(error) => {
                failed = true;
                attempts.push(StatusAttempt {
                    request_id,
                    record: None,
                    error: Some(error.to_string()),
                });
            }
        }
    }
    println!("{}", serde_json::to_string(&attempts)?);
    if failed {
        return Err(io::Error::other("one or more request status refreshes failed").into());
    }
    Ok(())
}

async fn run_download(
    arguments: MassDownloadDownloadArgs,
    endpoints: EndpointsFor<'_>,
) -> Result<(), Box<dyn Error>> {
    let mut record = mass_download_store::load_by_id(&arguments.request_id)?;
    ensure_service_matches(&record, arguments.service)?;
    let fiel = load_fiel(&arguments.credentials)?;
    ensure_rfc_matches(&record, fiel.rfc())?;
    let mut client = MassDownloadClient::with_endpoints(fiel, endpoints(record.service));
    let verification = client.verify(&record.request_id).await?;
    record.apply_verification(&verification, Utc::now());
    mass_download_store::save(&record)?;
    if !verification.status.is_success() {
        return Err(io::Error::other(format!(
            "SAT verification failed with {}: {}",
            verification.status.code, verification.status.message
        ))
        .into());
    }
    if record.state() != Some(sat_mass_download::RequestState::Finished) {
        return Err(io::Error::other(format!(
            "request {} is not finished; current state is {}",
            record.request_id,
            record
                .state()
                .map(|state| format!("{state:?}"))
                .unwrap_or_else(|| "unknown".to_owned())
        ))
        .into());
    }
    crate::mass_download_package::download_packages(&mut client, &mut record).await?;
    println!("{}", serde_json::to_string(&record)?);
    Ok(())
}

fn load_fiel(arguments: &MassDownloadCredentialArgs) -> Result<Fiel, Box<dyn Error>> {
    let mut config = crate::config_store::load()?;
    if config.credentials.login_type != LoginType::Fiel {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "mass-download requires saved e.firma/FIEL credentials; CIEC is not supported",
        )
        .into());
    }
    if let Some(password) = &arguments.password {
        config.credentials.password.clone_from(password);
    }
    if let Some(path) = &arguments.crt {
        config.credentials.certificate = Some(crate::resolve_path(path)?.into());
    }
    if let Some(path) = &arguments.key {
        config.credentials.private_key = Some(crate::resolve_path(path)?.into());
    }
    let certificate = read_source(
        config.credentials.certificate.as_ref(),
        "FIEL certificate is required",
    )?;
    let private_key = read_source(
        config.credentials.private_key.as_ref(),
        "FIEL private key is required",
    )?;
    let fiel = Fiel::from_der(
        certificate,
        private_key,
        config.credentials.password.as_bytes(),
    )?;
    let configured_rfc = config.credentials.username.trim();
    if !configured_rfc.is_empty() && !configured_rfc.eq_ignore_ascii_case(fiel.rfc()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "configured RFC {configured_rfc} does not match certificate RFC {}",
                fiel.rfc()
            ),
        )
        .into());
    }
    Ok(fiel)
}

fn read_source(source: Option<&FielSource>, missing: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    match source {
        Some(FielSource::Path(path)) => Ok(std::fs::read(path)?),
        Some(FielSource::Bytes(bytes)) => Ok(bytes.clone()),
        None => Err(io::Error::new(io::ErrorKind::InvalidInput, missing).into()),
    }
}

/// Status and download must talk to the service the request was submitted to.
fn ensure_service_matches(
    record: &RequestRecord,
    expected: Option<MassDownloadServiceArg>,
) -> Result<(), Box<dyn Error>> {
    let Some(expected) = expected.map(MassDownloadService::from) else {
        return Ok(());
    };
    if record.service == expected {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "request {} was submitted to the {} service, not {}",
            record.request_id,
            record.service.as_str(),
            expected.as_str()
        ),
    )
    .into())
}

fn ensure_rfc_matches(record: &RequestRecord, certificate_rfc: &str) -> Result<(), Box<dyn Error>> {
    if record.rfc.eq_ignore_ascii_case(certificate_rfc) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "request {} belongs to RFC {}, but the active certificate belongs to {}",
            record.request_id, record.rfc, certificate_rfc
        ),
    )
    .into())
}

fn date_start(date: NaiveDate) -> Result<chrono::NaiveDateTime, io::Error> {
    date.and_hms_opt(0, 0, 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid start date"))
}

fn date_end(date: NaiveDate) -> Result<chrono::NaiveDateTime, io::Error> {
    date.and_hms_opt(23, 59, 59)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid end date"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mass_download_store::RequestRecord;
    use crate::test_support::HOME_LOCK;
    use chrono::Duration;
    use openssl::asn1::Asn1Time;
    use openssl::bn::{BigNum, MsbOption};
    use openssl::hash::MessageDigest;
    use openssl::pkey::PKey;
    use openssl::rsa::Rsa;
    use openssl::symm::Cipher;
    use openssl::x509::{X509NameBuilder, X509};
    use sat_crawler::{CrawlerConfig, CrawlerOptions, Credentials};
    use sat_mass_download::ServiceStatus;
    use std::ffi::OsString;
    use std::path::Path;
    use wiremock::matchers::{body_string_contains, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PASSPHRASE: &str = "fixture-passphrase";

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

    fn configure_fiel(home: &Path) {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("C", "MX").unwrap();
        name.append_entry_by_text("O", "CLI Test").unwrap();
        name.append_entry_by_text("2.5.4.45", "AAA010101AAA")
            .unwrap();
        name.append_entry_by_text("CN", "NON PRODUCTION FIXTURE")
            .unwrap();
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
        let certificate_path = home.join("fixture.cer");
        let key_path = home.join("fixture.key");
        std::fs::write(
            certificate_path.as_path(),
            certificate.build().to_der().unwrap(),
        )
        .unwrap();
        std::fs::write(
            key_path.as_path(),
            key.private_key_to_pkcs8_passphrase(Cipher::aes_256_cbc(), PASSPHRASE.as_bytes())
                .unwrap(),
        )
        .unwrap();
        let config = CrawlerConfig::new(
            Credentials::fiel("AAA010101AAA", PASSPHRASE, certificate_path, key_path),
            CrawlerOptions::default(),
        );
        crate::config_store::save(&config).unwrap();
    }

    /// CFDI endpoints at the server root, retention endpoints under `/retentions`.
    fn endpoints(server: &MockServer) -> impl Fn(MassDownloadService) -> ServiceEndpoints {
        let uri = server.uri();
        move |service| {
            let base = match service {
                MassDownloadService::Cfdi => uri.clone(),
                MassDownloadService::Retentions => format!("{uri}/retentions"),
            };
            ServiceEndpoints::new(
                format!("{base}/authenticate"),
                format!("{base}/submit"),
                format!("{base}/verify"),
                format!("{base}/download"),
            )
        }
    }

    fn token() -> String {
        use base64::Engine;
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({ "exp": Utc::now().timestamp() + 3600 }))
                .unwrap(),
        );
        format!("{header}.{payload}.fixture")
    }

    async fn mock_authentication(server: &MockServer, expected: u64) {
        mock_authentication_at(server, "/authenticate", expected).await;
    }

    async fn mock_authentication_at(server: &MockServer, at: &str, expected: u64) {
        let token = token();
        Mock::given(method("POST"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<Envelope><Body><AutenticaResult>{token}</AutenticaResult></Body></Envelope>"
            )))
            .expect(expected)
            .mount(server)
            .await;
    }

    fn stored_record(request_id: &str) -> RequestRecord {
        stored_service_record(request_id, MassDownloadService::Cfdi)
    }

    fn stored_service_record(request_id: &str, service: MassDownloadService) -> RequestRecord {
        let result = SubmitResult {
            status: ServiceStatus {
                code: "5000".to_owned(),
                message: "accepted".to_owned(),
            },
            request_id: Some(request_id.to_owned()),
        };
        let end = Utc::now().naive_utc() - Duration::days(1);
        RequestRecord::from_submit(
            request_id.to_owned(),
            "AAA010101AAA".to_owned(),
            service,
            DownloadDirection::Issued,
            end - Duration::hours(1),
            end,
            &result,
            Utc::now(),
        )
    }

    #[tokio::test]
    async fn both_persists_accepted_direction_before_rejected_direction() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        configure_fiel(temporary.path());
        let server = MockServer::start().await;
        mock_authentication(&server, 1).await;
        Mock::given(method("POST"))
            .and(path("/submit"))
            .and(header(
                "SOAPAction",
                "http://DescargaMasivaTerceros.sat.gob.mx/ISolicitaDescargaService/SolicitaDescargaEmitidos",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><SolicitaDescargaEmitidosResult IdSolicitud=\"issued-request\" CodEstatus=\"5000\" Mensaje=\"accepted\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/submit"))
            .and(header(
                "SOAPAction",
                "http://DescargaMasivaTerceros.sat.gob.mx/ISolicitaDescargaService/SolicitaDescargaRecibidos",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><SolicitaDescargaRecibidosResult CodEstatus=\"5003\" Mensaje=\"maximum records\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        let date = Utc::now().date_naive() - Duration::days(1);
        let command = MassDownloadCommands::Request(MassDownloadRequestArgs {
            credentials: MassDownloadCredentialArgs {
                password: None,
                crt: None,
                key: None,
            },
            start_date: date,
            end_date: Some(date),
            direction: MassDownloadDirection::Both,
            service: MassDownloadServiceArg::Cfdi,
        });

        assert!(run_with_endpoints(command, &endpoints(&server))
            .await
            .is_err());
        let records = mass_download_store::list_all().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id, "issued-request");
        server.verify().await;
    }

    #[tokio::test]
    async fn status_all_persists_success_and_reports_other_failure() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        configure_fiel(temporary.path());
        mass_download_store::save(&stored_record("request-a")).unwrap();
        mass_download_store::save(&stored_record("request-b")).unwrap();
        let server = MockServer::start().await;
        mock_authentication(&server, 1).await;
        Mock::given(method("POST"))
            .and(path("/verify"))
            .and(body_string_contains("request-a"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"2\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"0\" Mensaje=\"processing\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/verify"))
            .and(body_string_contains("request-b"))
            .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
            .expect(1)
            .mount(&server)
            .await;
        let command = MassDownloadCommands::Status(MassDownloadStatusArgs {
            credentials: MassDownloadCredentialArgs {
                password: None,
                crt: None,
                key: None,
            },
            request_id: None,
            all: true,
            service: None,
        });

        assert!(run_with_endpoints(command, &endpoints(&server))
            .await
            .is_err());
        assert_eq!(
            mass_download_store::load_by_id("request-a")
                .unwrap()
                .state(),
            Some(sat_mass_download::RequestState::InProgress)
        );
        assert!(mass_download_store::load_by_id("request-b")
            .unwrap()
            .last_verification
            .is_none());
        server.verify().await;
    }

    fn no_credential_overrides() -> MassDownloadCredentialArgs {
        MassDownloadCredentialArgs {
            password: None,
            crt: None,
            key: None,
        }
    }

    fn verify_response(state: u8) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_string(format!(
            "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"{state}\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"0\" Mensaje=\"processing\"/></Body></Envelope>"
        ))
    }

    #[tokio::test]
    async fn retentions_request_uses_retention_endpoints_and_status_follows_saved_service() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        configure_fiel(temporary.path());
        let server = MockServer::start().await;
        mock_authentication_at(&server, "/retentions/authenticate", 2).await;
        Mock::given(method("POST"))
            .and(path("/retentions/submit"))
            .and(header(
                "SOAPAction",
                "http://DescargaMasivaTerceros.sat.gob.mx/ISolicitaDescargaService/SolicitaDescargaRecibidos",
            ))
            .and(body_string_contains("EstadoComprobante=\"Vigente\""))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><SolicitaDescargaRecibidosResult IdSolicitud=\"retention-request\" CodEstatus=\"5000\" Mensaje=\"accepted\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/retentions/verify"))
            .and(body_string_contains("retention-request"))
            .respond_with(verify_response(2))
            .expect(1)
            .mount(&server)
            .await;
        let date = Utc::now().date_naive() - Duration::days(1);
        let request = MassDownloadCommands::Request(MassDownloadRequestArgs {
            credentials: no_credential_overrides(),
            start_date: date,
            end_date: Some(date),
            direction: MassDownloadDirection::Received,
            service: MassDownloadServiceArg::Retentions,
        });
        run_with_endpoints(request, &endpoints(&server))
            .await
            .unwrap();
        let record = mass_download_store::load_by_id("retention-request").unwrap();
        assert_eq!(record.service, MassDownloadService::Retentions);

        let mismatched = MassDownloadCommands::Status(MassDownloadStatusArgs {
            credentials: no_credential_overrides(),
            request_id: Some("retention-request".to_owned()),
            all: false,
            service: Some(MassDownloadServiceArg::Cfdi),
        });
        let error = run_with_endpoints(mismatched, &endpoints(&server))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("retentions service"));

        let status = MassDownloadCommands::Status(MassDownloadStatusArgs {
            credentials: no_credential_overrides(),
            request_id: Some("retention-request".to_owned()),
            all: false,
            service: None,
        });
        run_with_endpoints(status, &endpoints(&server))
            .await
            .unwrap();
        assert_eq!(
            mass_download_store::load_by_id("retention-request")
                .unwrap()
                .state(),
            Some(sat_mass_download::RequestState::InProgress)
        );
        server.verify().await;
    }

    #[tokio::test]
    async fn status_all_verifies_each_record_with_its_own_service() {
        let _lock = HOME_LOCK.lock().await;
        let temporary = tempfile::tempdir().unwrap();
        let _home = HomeOverride::set(temporary.path());
        configure_fiel(temporary.path());
        mass_download_store::save(&stored_record("cfdi-request")).unwrap();
        mass_download_store::save(&stored_service_record(
            "retention-request",
            MassDownloadService::Retentions,
        ))
        .unwrap();
        let server = MockServer::start().await;
        mock_authentication(&server, 1).await;
        mock_authentication_at(&server, "/retentions/authenticate", 2).await;
        Mock::given(method("POST"))
            .and(path("/verify"))
            .and(body_string_contains("cfdi-request"))
            .respond_with(verify_response(2))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/retentions/verify"))
            .and(body_string_contains("retention-request"))
            .respond_with(verify_response(2))
            .expect(2)
            .mount(&server)
            .await;

        let all = MassDownloadCommands::Status(MassDownloadStatusArgs {
            credentials: no_credential_overrides(),
            request_id: None,
            all: true,
            service: None,
        });
        run_with_endpoints(all, &endpoints(&server)).await.unwrap();
        let only_retentions = MassDownloadCommands::Status(MassDownloadStatusArgs {
            credentials: no_credential_overrides(),
            request_id: None,
            all: true,
            service: Some(MassDownloadServiceArg::Retentions),
        });
        run_with_endpoints(only_retentions, &endpoints(&server))
            .await
            .unwrap();
        server.verify().await;
    }
}
