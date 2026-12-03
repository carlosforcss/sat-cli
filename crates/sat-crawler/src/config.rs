use crate::events::{DeclarationDocument, DeclarationKind};
use crate::fiel::FielSource;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum LoginType {
    #[default]
    Ciec,
    Fiel,
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Credentials {
    pub login_type: LoginType,
    pub username: String,
    pub password: String,
    /// FIEL certificate (`.cer`), as a file path or in-memory bytes.
    #[serde(alias = "crt_path")]
    pub certificate: Option<FielSource>,
    /// FIEL private key (`.key`), as a file path or in-memory bytes.
    #[serde(alias = "key_path")]
    pub private_key: Option<FielSource>,
}

impl Credentials {
    pub fn ciec(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            login_type: LoginType::Ciec,
            username: username.into(),
            password: password.into(),
            certificate: None,
            private_key: None,
        }
    }

    /// FIEL credentials. `certificate` and `private_key` accept a `PathBuf`/`&Path`
    /// or `Vec<u8>` with the file contents.
    pub fn fiel(
        username: impl Into<String>,
        password: impl Into<String>,
        certificate: impl Into<FielSource>,
        private_key: impl Into<FielSource>,
    ) -> Self {
        Self {
            login_type: LoginType::Fiel,
            username: username.into(),
            password: password.into(),
            certificate: Some(certificate.into()),
            private_key: Some(private_key.into()),
        }
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("login_type", &self.login_type)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("certificate", &self.certificate)
            .field("private_key", &self.private_key)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrawlerOptions {
    pub headless: bool,
    pub sandbox: bool,
}

impl Default for CrawlerOptions {
    fn default() -> Self {
        Self {
            headless: true,
            sandbox: true,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CrawlerFilters {
    pub start_date: Option<chrono::NaiveDate>,
    pub end_date: Option<chrono::NaiveDate>,
}

/// Which declarations `CrawlerType::DownloadDeclarations` queries.
///
/// Years are fiscal years (ejercicios). `start_year` defaults to five years before
/// `end_year` (the legal record-keeping period); `end_year` defaults to the current year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationFilters {
    pub start_year: Option<i32>,
    pub end_year: Option<i32>,
    pub kinds: Vec<DeclarationKind>,
    pub documents: Vec<DeclarationDocument>,
}

impl Default for DeclarationFilters {
    fn default() -> Self {
        Self {
            start_year: None,
            end_year: None,
            kinds: DeclarationKind::ALL.to_vec(),
            documents: DeclarationDocument::ALL.to_vec(),
        }
    }
}

impl DeclarationFilters {
    /// Earliest fiscal year SAT's declaration applications accept.
    pub const FIRST_YEAR: i32 = 2002;
    const DEFAULT_LOOKBACK_YEARS: i32 = 5;

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.kinds.is_empty() {
            return Err(ConfigError::NoDeclarationKinds);
        }
        if self.documents.is_empty() {
            return Err(ConfigError::NoDeclarationDocuments);
        }
        let (start, end) = self.year_range(chrono::Datelike::year(&chrono::Local::now()));
        if start < Self::FIRST_YEAR {
            return Err(ConfigError::YearOutOfRange(start));
        }
        if start > end {
            return Err(ConfigError::InvalidYearRange { start, end });
        }
        Ok(())
    }

    /// Inclusive fiscal-year range with defaults applied.
    pub(crate) fn year_range(&self, current_year: i32) -> (i32, i32) {
        let end = self.end_year.unwrap_or(current_year);
        let start = self
            .start_year
            .unwrap_or_else(|| (end - Self::DEFAULT_LOOKBACK_YEARS).max(Self::FIRST_YEAR));
        (start, end)
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrawlerConfig {
    pub credentials: Credentials,
    pub options: CrawlerOptions,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("username is required")]
    MissingUsername,
    #[error("password is required")]
    MissingPassword,
    #[error("FIEL login requires a certificate")]
    MissingCertificate,
    #[error("FIEL certificate is empty")]
    EmptyCertificate,
    #[error("FIEL certificate file not found: {0}")]
    CertificateNotFound(PathBuf),
    #[error("FIEL login requires a private key")]
    MissingPrivateKey,
    #[error("FIEL private key is empty")]
    EmptyPrivateKey,
    #[error("FIEL private key file not found: {0}")]
    PrivateKeyNotFound(PathBuf),
    #[error("start date {start} must not be after end date {end}")]
    InvalidDateRange {
        start: chrono::NaiveDate,
        end: chrono::NaiveDate,
    },
    #[error("start year {start} must not be after end year {end}")]
    InvalidYearRange { start: i32, end: i32 },
    #[error(
        "fiscal year {0} is before 2002, the first year SAT's declaration applications accept"
    )]
    YearOutOfRange(i32),
    #[error("at least one declaration kind is required")]
    NoDeclarationKinds,
    #[error("at least one declaration document type is required")]
    NoDeclarationDocuments,
    #[error("declaration downloads require FIEL (e.firma) credentials")]
    DeclarationsRequireFiel,
}

#[derive(Debug, Default)]
pub struct CrawlerConfigBuilder {
    credentials: Option<Credentials>,
    options: CrawlerOptions,
}

impl CrawlerConfigBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_credentials(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        self.credentials = Some(Credentials::ciec(username, password));
        self
    }

    pub fn with_fiel_credentials(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
        certificate: impl Into<FielSource>,
        private_key: impl Into<FielSource>,
    ) -> Self {
        self.credentials = Some(Credentials::fiel(
            username,
            password,
            certificate,
            private_key,
        ));
        self
    }

    pub fn with_head(mut self) -> Self {
        self.options.headless = false;
        self
    }

    pub fn no_sandbox(mut self) -> Self {
        self.options.sandbox = false;
        self
    }

    pub fn build(self) -> Result<CrawlerConfig, ConfigError> {
        let config = CrawlerConfig::new(self.credentials.unwrap_or_default(), self.options);
        config.validate()?;
        Ok(config)
    }
}

impl CrawlerConfig {
    pub fn new(credentials: Credentials, options: CrawlerOptions) -> Self {
        Self {
            credentials,
            options,
        }
    }

    pub fn builder() -> CrawlerConfigBuilder {
        CrawlerConfigBuilder::new()
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.credentials.username.trim().is_empty() {
            return Err(ConfigError::MissingUsername);
        }
        if self.credentials.password.is_empty() {
            return Err(ConfigError::MissingPassword);
        }
        if self.credentials.login_type == LoginType::Fiel {
            validate_fiel_source(
                self.credentials.certificate.as_ref(),
                ConfigError::MissingCertificate,
                ConfigError::EmptyCertificate,
                ConfigError::CertificateNotFound,
            )?;
            validate_fiel_source(
                self.credentials.private_key.as_ref(),
                ConfigError::MissingPrivateKey,
                ConfigError::EmptyPrivateKey,
                ConfigError::PrivateKeyNotFound,
            )?;
        }
        Ok(())
    }
}

impl CrawlerFilters {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if let (Some(start), Some(end)) = (self.start_date, self.end_date) {
            if start > end {
                return Err(ConfigError::InvalidDateRange { start, end });
            }
        }
        Ok(())
    }
}

fn validate_fiel_source(
    source: Option<&FielSource>,
    missing: ConfigError,
    empty: ConfigError,
    not_found: fn(PathBuf) -> ConfigError,
) -> Result<(), ConfigError> {
    match source.ok_or(missing)? {
        FielSource::Path(path) if !path.is_file() => Err(not_found(path.clone())),
        FielSource::Bytes(bytes) if bytes.is_empty() => Err(empty),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_debug_output_redacts_password() {
        let credentials = Credentials::ciec("RFC123", "top-secret");

        let output = format!("{credentials:?}");

        assert!(output.contains("[REDACTED]"));
        assert!(!output.contains("top-secret"));
    }

    #[test]
    fn fiel_credentials_accept_in_memory_content() {
        let config = CrawlerConfig::new(
            Credentials::fiel("RFC123", "secret", b"cer".to_vec(), b"key".to_vec()),
            Default::default(),
        );

        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn fiel_credentials_reject_empty_content() {
        let config = CrawlerConfig::new(
            Credentials::fiel("RFC123", "secret", Vec::new(), b"key".to_vec()),
            Default::default(),
        );

        assert_eq!(config.validate(), Err(ConfigError::EmptyCertificate));
    }

    #[test]
    fn legacy_config_json_with_path_fields_still_loads() {
        let json = r#"{"login_type":"Fiel","username":"R","password":"p",
            "crt_path":"/a.cer","key_path":"/a.key"}"#;

        let credentials: Credentials = serde_json::from_str(json).unwrap();

        assert_eq!(
            credentials.certificate,
            Some(FielSource::Path(PathBuf::from("/a.cer")))
        );
    }

    #[test]
    fn filters_reject_reversed_date_range() {
        let start = chrono::NaiveDate::from_ymd_opt(2025, 2, 1).unwrap();
        let end = chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let filters = CrawlerFilters {
            start_date: Some(start),
            end_date: Some(end),
        };

        assert_eq!(
            filters.validate(),
            Err(ConfigError::InvalidDateRange { start, end })
        );
    }

    #[test]
    fn declaration_years_default_to_a_five_year_window_ending_this_year() {
        let defaults = DeclarationFilters::default();
        assert_eq!(defaults.year_range(2026), (2021, 2026));

        let explicit_end = DeclarationFilters {
            end_year: Some(2024),
            ..Default::default()
        };
        assert_eq!(explicit_end.year_range(2026), (2019, 2024));

        let near_first_year = DeclarationFilters {
            end_year: Some(2004),
            ..Default::default()
        };
        assert_eq!(near_first_year.year_range(2026), (2002, 2004));
    }

    #[test]
    fn declaration_filters_reject_unusable_selections() {
        let reversed = DeclarationFilters {
            start_year: Some(2025),
            end_year: Some(2024),
            ..Default::default()
        };
        assert_eq!(
            reversed.validate(),
            Err(ConfigError::InvalidYearRange {
                start: 2025,
                end: 2024
            })
        );

        let too_old = DeclarationFilters {
            start_year: Some(2001),
            ..Default::default()
        };
        assert_eq!(too_old.validate(), Err(ConfigError::YearOutOfRange(2001)));

        let no_kinds = DeclarationFilters {
            kinds: Vec::new(),
            ..Default::default()
        };
        assert_eq!(no_kinds.validate(), Err(ConfigError::NoDeclarationKinds));

        let no_documents = DeclarationFilters {
            documents: Vec::new(),
            ..Default::default()
        };
        assert_eq!(
            no_documents.validate(),
            Err(ConfigError::NoDeclarationDocuments)
        );
    }
}
