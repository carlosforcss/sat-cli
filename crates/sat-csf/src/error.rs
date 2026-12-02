use thiserror::Error;

#[derive(Debug, Error)]
pub enum CsfError {
    #[error("invalid RFC {0:?}: expected 12 (moral) or 13 (física) characters in SAT format")]
    InvalidRfc(String),
    #[error("invalid idCIF {0:?}: expected a non-empty ASCII alphanumeric value")]
    InvalidIdCif(String),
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
    #[error("cannot read the PDF: {0}")]
    Pdf(String),
    #[error("the PDF contains no text")]
    EmptyPdf,
    #[error("the PDF has no RFC line")]
    RfcNotInPdf,
    #[error("the PDF has no idCIF line")]
    IdCifNotInPdf,
}
