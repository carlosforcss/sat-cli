use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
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
    pub crt_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
}

impl Credentials {
    pub fn ciec(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            login_type: LoginType::Ciec,
            username: username.into(),
            password: password.into(),
            crt_path: None,
            key_path: None,
        }
    }

    pub fn fiel(
        username: impl Into<String>,
        password: impl Into<String>,
        crt_path: impl Into<PathBuf>,
        key_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            login_type: LoginType::Fiel,
            username: username.into(),
            password: password.into(),
            crt_path: Some(crt_path.into()),
            key_path: Some(key_path.into()),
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
            .field("crt_path", &self.crt_path)
            .field("key_path", &self.key_path)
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
    #[error("FIEL login requires a certificate path")]
    MissingCertificate,
    #[error("FIEL certificate file not found: {0}")]
    CertificateNotFound(PathBuf),
    #[error("FIEL login requires a private key path")]
    MissingPrivateKey,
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
        crt_path: impl Into<PathBuf>,
        key_path: impl Into<PathBuf>,
    ) -> Self {
        self.credentials = Some(Credentials::fiel(username, password, crt_path, key_path));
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
            validate_fiel_path(
                self.credentials.crt_path.as_deref(),
                ConfigError::MissingCertificate,
                ConfigError::CertificateNotFound,
            )?;
            validate_fiel_path(
                self.credentials.key_path.as_deref(),
                ConfigError::MissingPrivateKey,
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

fn validate_fiel_path(
    path: Option<&Path>,
    missing: ConfigError,
    not_found: fn(PathBuf) -> ConfigError,
) -> Result<(), ConfigError> {
    let path = path.ok_or(missing)?;
    if !path.is_file() {
        return Err(not_found(path.to_path_buf()));
    }
    Ok(())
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
