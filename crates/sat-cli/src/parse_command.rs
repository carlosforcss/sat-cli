use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ParseCommandError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot parse {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: sat_cfdi::CfdiError,
    },
    #[error("cannot serialize {path}: {source}")]
    Serialize {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("one or more CFDI files could not be parsed")]
    DirectoryEntriesFailed,
}

pub fn run(path: &Path, compact: bool) -> Result<(), ParseCommandError> {
    if !path.is_dir() {
        return print_invoice(path, compact);
    }

    let entries = fs::read_dir(path).map_err(|source| ParseCommandError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let mut paths = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| ParseCommandError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    paths.retain(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    });
    paths.sort_unstable();

    let mut failed = false;
    for file_path in paths {
        if let Err(error) = print_invoice(&file_path, true) {
            failed = true;
            eprintln!("[ERROR] {error}");
        }
    }

    if failed {
        Err(ParseCommandError::DirectoryEntriesFailed)
    } else {
        Ok(())
    }
}

fn print_invoice(path: &Path, compact: bool) -> Result<(), ParseCommandError> {
    let bytes = fs::read(path).map_err(|source| ParseCommandError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let invoice = sat_cfdi::parse_bytes(&bytes).map_err(|source| ParseCommandError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    let json = if compact {
        serde_json::to_string(&invoice)
    } else {
        serde_json::to_string_pretty(&invoice)
    }
    .map_err(|source| ParseCommandError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    println!("{json}");
    Ok(())
}
