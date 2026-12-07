use crate::pdf::PdfError;
use thiserror::Error;

/// Why a declaration PDF could not be parsed.
///
/// Messages never include text extracted from the document.
#[derive(Debug, Error)]
pub enum DeclarationError {
    #[error("cannot read the PDF: {0}")]
    Pdf(#[from] PdfError),
    #[error("the PDF contains no text")]
    EmptyPdf,
    #[error("the PDF is not a recognized SAT declaration, acuse or payment document")]
    UnknownType,
    #[error("the document has no operation number")]
    MissingOperationNumber,
}
