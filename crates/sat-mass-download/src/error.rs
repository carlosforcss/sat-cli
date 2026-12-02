use chrono::NaiveDateTime;
use openssl::error::ErrorStack;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MassDownloadError {
    #[error("invalid FIEL certificate: {0}")]
    InvalidCertificate(ErrorStack),
    #[error("invalid FIEL private key or passphrase: {0}")]
    InvalidPrivateKey(ErrorStack),
    #[error("FIEL private key does not match the certificate")]
    PrivateKeyMismatch,
    #[error("FIEL certificate does not contain RFC subject OID 2.5.4.45")]
    MissingRfc,
    #[error("FIEL certificate is not yet valid")]
    CertificateNotYetValid,
    #[error("FIEL certificate has expired")]
    CertificateExpired,
    #[error("CSD certificates are not accepted; Descarga Masiva requires an e.firma certificate")]
    CsdCertificate,
    #[error("query start {start} must not be after end {end}")]
    InvalidDateRange {
        start: NaiveDateTime,
        end: NaiveDateTime,
    },
    #[error("query end {end} must not be in the future")]
    FutureEnd { end: NaiveDateTime },
    #[error("query start {start} is earlier than the six-year limit {earliest}")]
    StartTooOld {
        start: NaiveDateTime,
        earliest: NaiveDateTime,
    },
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("SAT service returned HTTP status {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("SAT authentication returned an invalid token: {0}")]
    InvalidToken(String),
    #[error("SAT SOAP fault {code}: {message}")]
    SoapFault { code: String, message: String },
    #[error("malformed SAT response: {0}")]
    MalformedResponse(String),
    #[error("cannot build or sign SAT request: {0}")]
    Signature(String),
}
