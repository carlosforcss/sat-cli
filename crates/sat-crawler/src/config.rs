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
}
