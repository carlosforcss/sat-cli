use sat_parser::csf::CsfError;
use thiserror::Error;

/// Why [`CsfClient`](super::CsfClient) or [`parse_page`](super::parse_page) failed.
#[derive(Debug, Error)]
pub enum CsfClientError {
    #[error("invalid endpoint URL {0:?}")]
    InvalidEndpoint(String),
    #[error("cannot build the HTTP client: {0}")]
    Client(#[source] reqwest::Error),
    #[error("cannot reach the SAT QR validator: {0}")]
    Request(#[source] reqwest::Error),
    #[error("SAT QR validator answered HTTP {0}")]
    HttpStatus(u16),
    #[error("SAT has no fiscal information for these data: {0}")]
    NotFound(String),
    #[error("SAT QR validator returned a page without fiscal data")]
    UnrecognizedPage,
    /// An invalid RFC or idCIF, or an unreadable CSF PDF.
    #[error(transparent)]
    Document(#[from] CsfError),
}
