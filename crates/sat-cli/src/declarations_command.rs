use crate::args::{DeclarationsCommands, DeclarationsParseArgs};
use sat_parser::declarations::{parse_declaration, ParsedDeclaration};
use serde::Serialize;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DeclarationsCommandError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("one or more PDF files could not be parsed")]
    EntriesFailed,
}

/// One line of output: the file and either its parsed document or why it failed.
#[derive(Serialize)]
struct Outcome<'a> {
    file: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a ParsedDeclaration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a str>,
}

pub fn run(subcommand: DeclarationsCommands) -> Result<(), Box<dyn Error>> {
    match subcommand {
        DeclarationsCommands::Parse(args) => parse(&args),
    }
}

fn parse(args: &DeclarationsParseArgs) -> Result<(), Box<dyn Error>> {
    let path =
        crate::resolve_path(&args.path).map_err(|source| DeclarationsCommandError::Read {
            path: PathBuf::from(&args.path),
            source,
        })?;
    let (paths, compact) = if path.is_dir() {
        (pdf_files(&path)?, true)
    } else {
        (vec![path], args.compact)
    };
    let mut failed = false;
    for file in paths {
        failed |= !print_outcome(&file, compact);
    }
    if failed {
        Err(DeclarationsCommandError::EntriesFailed.into())
    } else {
        Ok(())
    }
}

/// The `.pdf` files directly inside `directory`, sorted by path.
fn pdf_files(directory: &Path) -> Result<Vec<PathBuf>, DeclarationsCommandError> {
    let read_error = |source| DeclarationsCommandError::Read {
        path: directory.to_path_buf(),
        source,
    };
    let mut paths = fs::read_dir(directory)
        .map_err(read_error)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(read_error)?;
    paths.retain(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    });
    paths.sort_unstable();
    Ok(paths)
}

/// Parses `file` and prints its outcome: successes to stdout, failures to stderr. Returns
/// whether it parsed.
fn print_outcome(file: &Path, compact: bool) -> bool {
    let name = file.display().to_string();
    let parsed = fs::read(file)
        .map_err(|error| format!("cannot read the file: {error}"))
        .and_then(|bytes| parse_declaration(&bytes).map_err(|error| error.to_string()));
    match parsed {
        Ok(result) => {
            let outcome = Outcome {
                file: &name,
                result: Some(&result),
                error: None,
            };
            let json = if compact {
                serde_json::to_string(&outcome)
            } else {
                serde_json::to_string_pretty(&outcome)
            };
            match json {
                Ok(json) => {
                    println!("{json}");
                    true
                }
                Err(error) => {
                    eprintln!("{{\"file\":{name:?},\"error\":\"cannot serialize: {error}\"}}");
                    false
                }
            }
        }
        Err(error) => {
            let outcome = Outcome {
                file: &name,
                result: None,
                error: Some(&error),
            };
            match serde_json::to_string(&outcome) {
                Ok(json) => eprintln!("{json}"),
                Err(_) => eprintln!("[ERROR] {name}: {error}"),
            }
            false
        }
    }
}
