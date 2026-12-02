use sat_crawler::CrawlerConfig;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use thiserror::Error;

const DOCUMENTS_ENV_VAR: &str = "SATCLI_DOCUMENTS_FOLDER";

#[derive(Debug, Error)]
pub enum ConfigStoreError {
    #[error("home directory is unavailable")]
    MissingHomeDirectory,
    #[error("cannot read configuration at {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("configuration at {path} is invalid: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("cannot serialize configuration: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("cannot create configuration directory {path}: {source}")]
    CreateDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot write configuration at {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

pub fn app_root() -> Result<PathBuf, ConfigStoreError> {
    Ok(dirs::home_dir()
        .ok_or(ConfigStoreError::MissingHomeDirectory)?
        .join("sat-cli"))
}

pub fn mass_download_registry_root() -> Result<PathBuf, ConfigStoreError> {
    Ok(app_root()?.join("mass-download"))
}

pub fn config_path() -> Result<PathBuf, ConfigStoreError> {
    Ok(app_root()?.join("config.json"))
}

pub fn load() -> Result<CrawlerConfig, ConfigStoreError> {
    let path = config_path()?;
    let json = match fs::read_to_string(&path) {
        Ok(json) => json,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(CrawlerConfig::default());
        }
        Err(source) => return Err(ConfigStoreError::Read { path, source }),
    };

    serde_json::from_str(&json).map_err(|source| ConfigStoreError::Parse { path, source })
}

pub fn save(config: &CrawlerConfig) -> Result<PathBuf, ConfigStoreError> {
    let path = config_path()?;
    let directory = path
        .parent()
        .ok_or(ConfigStoreError::MissingHomeDirectory)?;
    fs::create_dir_all(directory).map_err(|source| ConfigStoreError::CreateDirectory {
        path: directory.to_path_buf(),
        source,
    })?;
    let json = serde_json::to_vec_pretty(config)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|source| ConfigStoreError::Write {
            path: path.clone(),
            source,
        })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|source| ConfigStoreError::Write {
                path: path.clone(),
                source,
            })?;
    }
    file.write_all(&json)
        .map_err(|source| ConfigStoreError::Write {
            path: path.clone(),
            source,
        })?;
    Ok(path)
}

pub fn documents_folder(username: &str) -> Result<PathBuf, ConfigStoreError> {
    if let Some(path) = env::var_os(DOCUMENTS_ENV_VAR) {
        return Ok(PathBuf::from(path));
    }

    Ok(app_root()?.join("documents").join(username))
}
