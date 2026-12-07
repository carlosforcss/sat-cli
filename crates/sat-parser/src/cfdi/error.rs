use thiserror::Error;

#[derive(Debug, Error)]
pub enum CfdiError {
    #[error("XML deserialization error: {0}")]
    Xml(#[from] quick_xml::DeError),

    #[error("File is not a CFDI document (HTML content)")]
    NotCfdi,

    /// The root element is not `Retenciones`; the document is some other XML (e.g. a CFDI).
    #[error("XML root element '{root}' is not a CFDI de Retenciones document")]
    NotRetention { root: String },

    /// A `Retenciones` root with a namespace or `Version` other than Retenciones 1.0/2.0.
    #[error("unsupported CFDI de Retenciones document: {0}")]
    UnsupportedRetention(String),

    /// A Retenciones document missing a required node/attribute or holding an invalid value.
    #[error("invalid CFDI de Retenciones document: {0}")]
    InvalidRetention(String),
}
