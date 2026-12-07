use chrono::{DateTime, NaiveDateTime, Utc};
use sat_mass_download::{
    DownloadDirection, MassDownloadService, RequestState, SubmitResult, VerifyResult,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

const RECORD_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredStatus {
    pub code: String,
    pub message: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationSnapshot {
    pub status: StoredStatus,
    pub state: Option<RequestState>,
    pub request_code: Option<String>,
    pub cfdi_count: Option<u64>,
    pub package_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageProgress {
    pub saved_at: Option<DateTime<Utc>>,
    pub extracted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestRecord {
    pub version: u32,
    pub request_id: String,
    pub rfc: String,
    /// Records written before retentions support have no service: they are CFDI.
    #[serde(default)]
    pub service: MassDownloadService,
    pub direction: DownloadDirection,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub submitted: StoredStatus,
    pub last_verification: Option<VerificationSnapshot>,
    #[serde(default)]
    pub packages: BTreeMap<String, PackageProgress>,
}

impl RequestRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn from_submit(
        request_id: String,
        rfc: String,
        service: MassDownloadService,
        direction: DownloadDirection,
        start: NaiveDateTime,
        end: NaiveDateTime,
        result: &SubmitResult,
        submitted_at: DateTime<Utc>,
    ) -> Self {
        Self {
            version: RECORD_VERSION,
            request_id,
            rfc,
            service,
            direction,
            start,
            end,
            submitted: StoredStatus {
                code: result.status.code.clone(),
                message: result.status.message.clone(),
                at: submitted_at,
            },
            last_verification: None,
            packages: BTreeMap::new(),
        }
    }

    /// Records a verification. A non-success SAT status carries no request state, so it
    /// updates only the stored status and keeps the last known state and packages.
    pub fn apply_verification(&mut self, result: &VerifyResult, verified_at: DateTime<Utc>) {
        let status = StoredStatus {
            code: result.status.code.clone(),
            message: result.status.message.clone(),
            at: verified_at,
        };
        if !result.status.is_success() {
            if let Some(previous) = &mut self.last_verification {
                previous.status = status;
                return;
            }
            self.last_verification = Some(VerificationSnapshot {
                status,
                state: None,
                request_code: None,
                cfdi_count: None,
                package_ids: Vec::new(),
            });
            return;
        }
        for package_id in &result.package_ids {
            self.packages.entry(package_id.clone()).or_default();
        }
        self.last_verification = Some(VerificationSnapshot {
            status,
            state: result.request_state,
            request_code: result.request_code.clone(),
            cfdi_count: result.cfdi_count,
            package_ids: result.package_ids.clone(),
        });
    }

    pub fn state(&self) -> Option<RequestState> {
        self.last_verification
            .as_ref()
            .and_then(|verification| verification.state)
    }

    pub fn is_terminal(&self) -> bool {
        self.state().is_some_and(RequestState::is_terminal)
    }
}

#[derive(Debug, Error)]
pub enum RequestStoreError {
    #[error("invalid registry path component '{0}'")]
    InvalidPathComponent(String),
    #[error("cannot create request registry directory {path}: {source}")]
    CreateDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot read request registry path {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("request record at {path} is invalid: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("request record at {path} has unsupported version {version}")]
    UnsupportedVersion { path: PathBuf, version: u32 },
    #[error("cannot serialize request record: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("cannot write request record at {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("request '{request_id}' is not present under registry root {root}")]
    UnknownRequest { request_id: String, root: PathBuf },
    #[error("request '{request_id}' has multiple records under registry root {root}")]
    AmbiguousRequest { request_id: String, root: PathBuf },
}

pub fn save(record: &RequestRecord) -> Result<PathBuf, RequestStoreError> {
    let root = crate::config_store::mass_download_registry_root().map_err(|error| {
        RequestStoreError::Read {
            path: PathBuf::from("~/sat-cli/mass-download"),
            source: std::io::Error::other(error),
        }
    })?;
    save_at(&root, record)
}

pub fn list_all() -> Result<Vec<RequestRecord>, RequestStoreError> {
    let root = crate::config_store::mass_download_registry_root().map_err(|error| {
        RequestStoreError::Read {
            path: PathBuf::from("~/sat-cli/mass-download"),
            source: std::io::Error::other(error),
        }
    })?;
    list_at(&root)
}

pub fn load_by_id(request_id: &str) -> Result<RequestRecord, RequestStoreError> {
    let root = crate::config_store::mass_download_registry_root().map_err(|error| {
        RequestStoreError::Read {
            path: PathBuf::from("~/sat-cli/mass-download"),
            source: std::io::Error::other(error),
        }
    })?;
    load_by_id_at(&root, request_id)
}

pub fn records_for_rfc(rfc: &str) -> Result<Vec<RequestRecord>, RequestStoreError> {
    let mut records = list_all()?;
    records.retain(|record| record.rfc.eq_ignore_ascii_case(rfc));
    Ok(records)
}

pub(crate) fn save_at(root: &Path, record: &RequestRecord) -> Result<PathBuf, RequestStoreError> {
    validate_component(&record.rfc)?;
    validate_component(&record.request_id)?;
    let directory = root.join(&record.rfc).join("requests");
    fs::create_dir_all(&directory).map_err(|source| RequestStoreError::CreateDirectory {
        path: directory.clone(),
        source,
    })?;
    let path = directory.join(format!("{}.json", record.request_id));
    let temporary = directory.join(format!(".{}.{}.tmp", record.request_id, std::process::id()));
    let bytes = serde_json::to_vec_pretty(record)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|source| RequestStoreError::Write {
            path: temporary.clone(),
            source,
        })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|source| RequestStoreError::Write {
                path: temporary.clone(),
                source,
            })?;
    }
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|source| RequestStoreError::Write {
            path: temporary.clone(),
            source,
        })?;
    fs::rename(&temporary, &path).map_err(|source| RequestStoreError::Write {
        path: path.clone(),
        source,
    })?;
    Ok(path)
}

pub(crate) fn list_at(root: &Path) -> Result<Vec<RequestRecord>, RequestStoreError> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut records = Vec::new();
    for rfc_entry in read_directory(root)? {
        let rfc_path = rfc_entry.path();
        if !rfc_path.is_dir() {
            continue;
        }
        let requests = rfc_path.join("requests");
        if !requests.is_dir() {
            continue;
        }
        for record_entry in read_directory(&requests)? {
            let path = record_entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            records.push(read_record(&path)?);
        }
    }
    records.sort_by(|left, right| {
        left.submitted
            .at
            .cmp(&right.submitted.at)
            .then_with(|| left.rfc.cmp(&right.rfc))
            .then_with(|| left.request_id.cmp(&right.request_id))
    });
    Ok(records)
}

pub(crate) fn load_by_id_at(
    root: &Path,
    request_id: &str,
) -> Result<RequestRecord, RequestStoreError> {
    validate_component(request_id)?;
    let mut matches = list_at(root)?
        .into_iter()
        .filter(|record| record.request_id == request_id);
    let record = matches
        .next()
        .ok_or_else(|| RequestStoreError::UnknownRequest {
            request_id: request_id.to_owned(),
            root: root.to_path_buf(),
        })?;
    if matches.next().is_some() {
        return Err(RequestStoreError::AmbiguousRequest {
            request_id: request_id.to_owned(),
            root: root.to_path_buf(),
        });
    }
    Ok(record)
}

fn read_record(path: &Path) -> Result<RequestRecord, RequestStoreError> {
    let bytes = fs::read(path).map_err(|source| RequestStoreError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let record: RequestRecord =
        serde_json::from_slice(&bytes).map_err(|source| RequestStoreError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    if record.version != RECORD_VERSION {
        return Err(RequestStoreError::UnsupportedVersion {
            path: path.to_path_buf(),
            version: record.version,
        });
    }
    Ok(record)
}

fn read_directory(path: &Path) -> Result<Vec<fs::DirEntry>, RequestStoreError> {
    fs::read_dir(path)
        .map_err(|source| RequestStoreError::Read {
            path: path.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| RequestStoreError::Read {
            path: path.to_path_buf(),
            source,
        })
}

fn validate_component(value: &str) -> Result<(), RequestStoreError> {
    let mut components = Path::new(value).components();
    if value.is_empty()
        || !matches!(components.next(), Some(Component::Normal(_)))
        || components.next().is_some()
    {
        return Err(RequestStoreError::InvalidPathComponent(value.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use sat_mass_download::ServiceStatus;

    fn record(request_id: &str, rfc: &str, submitted_at: DateTime<Utc>) -> RequestRecord {
        let result = SubmitResult {
            status: ServiceStatus {
                code: "5000".to_owned(),
                message: "accepted".to_owned(),
            },
            request_id: Some(request_id.to_owned()),
        };
        RequestRecord::from_submit(
            request_id.to_owned(),
            rfc.to_owned(),
            MassDownloadService::Cfdi,
            DownloadDirection::Issued,
            NaiveDateTime::default(),
            NaiveDateTime::default(),
            &result,
            submitted_at,
        )
    }

    #[test]
    fn records_without_service_are_cfdi_and_service_round_trips() {
        let temporary = tempfile::tempdir().unwrap();
        let mut retention = record("request-r", "AAA010101AAA", Utc::now());
        retention.service = MassDownloadService::Retentions;
        let path = save_at(temporary.path(), &retention).unwrap();
        assert_eq!(
            load_by_id_at(temporary.path(), "request-r")
                .unwrap()
                .service,
            MassDownloadService::Retentions
        );

        let mut legacy: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(legacy["service"], "retentions");
        legacy.as_object_mut().unwrap().remove("service");
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(
            load_by_id_at(temporary.path(), "request-r")
                .unwrap()
                .service,
            MassDownloadService::Cfdi
        );
    }

    #[test]
    fn records_round_trip_with_private_permissions_and_deterministic_order() {
        let temporary = tempfile::tempdir().unwrap();
        let later = Utc.timestamp_opt(2, 0).unwrap();
        let earlier = Utc.timestamp_opt(1, 0).unwrap();
        save_at(
            temporary.path(),
            &record("request-b", "BBB010101BBB", later),
        )
        .unwrap();
        let first_path = save_at(
            temporary.path(),
            &record("request-a", "AAA010101AAA", earlier),
        )
        .unwrap();

        let records = list_at(temporary.path()).unwrap();
        assert_eq!(
            records
                .iter()
                .map(|record| record.request_id.as_str())
                .collect::<Vec<_>>(),
            ["request-a", "request-b"]
        );
        assert_eq!(
            load_by_id_at(temporary.path(), "request-b").unwrap().rfc,
            "BBB010101BBB"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(first_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn verification_updates_packages_and_terminal_state() {
        let mut record = record("request-a", "AAA010101AAA", Utc::now());
        let result = VerifyResult {
            status: sat_mass_download::ServiceStatus {
                code: "5000".to_owned(),
                message: "finished".to_owned(),
            },
            request_state: Some(RequestState::Finished),
            request_code: Some("5000".to_owned()),
            cfdi_count: Some(2),
            package_ids: vec!["package-a".to_owned(), "package-b".to_owned()],
        };
        record.apply_verification(&result, Utc::now());

        assert!(record.is_terminal());
        assert_eq!(record.packages.len(), 2);
    }

    #[test]
    fn error_status_keeps_last_known_state_and_packages() {
        let mut record = record("request-a", "AAA010101AAA", Utc::now());
        let finished = VerifyResult {
            status: sat_mass_download::ServiceStatus {
                code: "5000".to_owned(),
                message: "finished".to_owned(),
            },
            request_state: Some(RequestState::Finished),
            request_code: Some("5000".to_owned()),
            cfdi_count: Some(2),
            package_ids: vec!["package-a".to_owned()],
        };
        record.apply_verification(&finished, Utc::now());
        let transient = VerifyResult {
            status: sat_mass_download::ServiceStatus {
                code: "404".to_owned(),
                message: "Error no controlado".to_owned(),
            },
            request_state: None,
            request_code: None,
            cfdi_count: None,
            package_ids: Vec::new(),
        };
        record.apply_verification(&transient, Utc::now());

        let snapshot = record.last_verification.as_ref().unwrap();
        assert_eq!(snapshot.status.code, "404");
        assert_eq!(snapshot.status.message, "Error no controlado");
        assert_eq!(record.state(), Some(RequestState::Finished));
        assert_eq!(snapshot.package_ids, ["package-a"]);

        let mut fresh = self::record("request-b", "AAA010101AAA", Utc::now());
        fresh.apply_verification(&transient, Utc::now());
        assert_eq!(fresh.state(), None);
        assert!(!fresh.is_terminal());
    }

    #[test]
    fn unknown_request_reports_registry_root() {
        let temporary = tempfile::tempdir().unwrap();
        let error = load_by_id_at(temporary.path(), "missing").unwrap_err();
        assert!(error
            .to_string()
            .contains(&temporary.path().display().to_string()));
    }
}
