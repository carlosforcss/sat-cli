use crate::pdf::PdfError;
use thiserror::Error;

/// Why a CSF identifier or document could not be read.
#[derive(Debug, Error)]
pub enum CsfError {
    #[error("invalid RFC {0:?}: expected 12 (moral) or 13 (física) characters in SAT format")]
    InvalidRfc(String),
    #[error("invalid idCIF {0:?}: expected a non-empty ASCII alphanumeric value")]
    InvalidIdCif(String),
    #[error("cannot read the PDF: {0}")]
    Pdf(#[from] PdfError),
    #[error("the PDF contains no text")]
    EmptyPdf,
    #[error("the PDF has no RFC line")]
    RfcNotInPdf,
    #[error("the PDF has no idCIF line")]
    IdCifNotInPdf,
}
