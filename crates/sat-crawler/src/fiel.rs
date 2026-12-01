use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

/// Where a FIEL certificate or private key comes from.
///
/// Serializes as a path string, or as a byte array for in-memory content.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum FielSource {
    /// A `.cer` or `.key` file already on disk.
    Path(PathBuf),
    /// Raw file contents, e.g. loaded from a database or secret manager.
    Bytes(Vec<u8>),
}

impl From<PathBuf> for FielSource {
    fn from(path: PathBuf) -> Self {
        Self::Path(path)
    }
}

impl From<&Path> for FielSource {
    fn from(path: &Path) -> Self {
        Self::Path(path.to_path_buf())
    }
}

impl From<Vec<u8>> for FielSource {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Bytes(bytes)
    }
}

impl fmt::Debug for FielSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => formatter.debug_tuple("Path").field(path).finish(),
            Self::Bytes(bytes) => write!(formatter, "Bytes([REDACTED; {} bytes])", bytes.len()),
        }
    }
}

impl Drop for FielSource {
    fn drop(&mut self) {
        if let Self::Bytes(bytes) = self {
            bytes.zeroize();
        }
    }
}

impl FielSource {
    /// Returns a file the browser can upload. In-memory content is written to a
    /// private temporary file that is deleted when the returned value is dropped.
    pub(crate) fn materialize(&self, suffix: &str) -> std::io::Result<FielFile> {
        match self {
            Self::Path(path) => Ok(FielFile::Existing(path.clone())),
            Self::Bytes(bytes) => {
                let mut file = tempfile::Builder::new().suffix(suffix).tempfile()?;
                file.write_all(bytes)?;
                file.flush()?;
                Ok(FielFile::Temporary(file))
            }
        }
    }
}

pub(crate) enum FielFile {
    Existing(PathBuf),
    Temporary(tempfile::NamedTempFile),
}

impl FielFile {
    pub(crate) fn upload_path(&self) -> String {
        match self {
            Self::Existing(path) => path.to_string_lossy().into_owned(),
            Self::Temporary(file) => file.path().to_string_lossy().into_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_written_to_a_temporary_file_and_removed_on_drop() {
        let source = FielSource::from(b"secret-key".to_vec());

        let file = source.materialize(".key").unwrap();
        let path = PathBuf::from(file.upload_path());

        assert_eq!(std::fs::read(&path).unwrap(), b"secret-key");
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn debug_output_redacts_bytes() {
        let output = format!("{:?}", FielSource::from(b"secret-key".to_vec()));

        assert!(!output.contains("secret"));
        assert!(output.contains("10 bytes"));
    }

    #[test]
    fn legacy_path_json_deserializes_as_path() {
        let source: FielSource = serde_json::from_str("\"/tmp/cert.cer\"").unwrap();

        assert_eq!(source, FielSource::Path(PathBuf::from("/tmp/cert.cer")));
    }
}
