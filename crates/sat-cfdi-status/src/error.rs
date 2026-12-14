use thiserror::Error;

/// Why a status query failed. A CFDI SAT does not find is not an error
/// ([`CfdiState::NotFound`](crate::CfdiState::NotFound)).
#[derive(Debug, Error)]
pub enum CfdiStatusError {
    #[error("invalid endpoint URL {0:?}")]
    InvalidEndpoint(String),
    /// The query data cannot form a valid printed expression; nothing was sent.
    #[error("invalid CFDI status query: {0}")]
    InvalidQuery(String),
    #[error("cannot build the HTTP client: {0}")]
    Client(#[source] reqwest::Error),
    /// Connection, TLS or timeout failure; worth retrying later.
    #[error("cannot reach the SAT CFDI status service: {0}")]
    Request(#[source] reqwest::Error),
    #[error("SAT CFDI status service answered HTTP {0}")]
    HttpStatus(u16),
    #[error("SAT CFDI status service fault {code}: {message}")]
    SoapFault { code: String, message: String },
    #[error("malformed SAT CFDI status response: {0}")]
    MalformedResponse(String),
}
