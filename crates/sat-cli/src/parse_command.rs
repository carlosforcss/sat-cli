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
        source: sat_parser::cfdi::CfdiError,
    },
    #[error("cannot serialize {path}: {source}")]
    Serialize {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("one or more XML files could not be parsed")]
    DirectoryEntriesFailed,
}

pub fn run(path: &Path, compact: bool) -> Result<(), ParseCommandError> {
    if !path.is_dir() {
        return print_document(path, compact);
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
        if let Err(error) = print_document(&file_path, true) {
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

/// Prints a CFDI de Retenciones as `sat_parser::cfdi::retention::Retention` JSON and any other XML
/// as a CFDI `Invoice`.
fn print_document(path: &Path, compact: bool) -> Result<(), ParseCommandError> {
    let bytes = fs::read(path).map_err(|source| ParseCommandError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let parse_error = |source| ParseCommandError::Parse {
        path: path.to_path_buf(),
        source,
    };
    let json = match sat_parser::cfdi::retention::parse_retention(&bytes) {
        Ok(retention) => to_json(&retention, compact),
        Err(sat_parser::cfdi::CfdiError::NotRetention { .. }) => to_json(
            &sat_parser::cfdi::parse_bytes(&bytes).map_err(parse_error)?,
            compact,
        ),
        Err(source) => return Err(parse_error(source)),
    }
    .map_err(|source| ParseCommandError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    println!("{json}");
    Ok(())
}

fn to_json(value: &impl serde::Serialize, compact: bool) -> serde_json::Result<String> {
    if compact {
        serde_json::to_string(value)
    } else {
        serde_json::to_string_pretty(value)
    }
}
