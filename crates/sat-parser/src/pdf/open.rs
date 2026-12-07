//! Opening a PDF the way SAT documents need it.
//!
//! Real SAT declaration PDFs are a valid PDF followed by an HTML page (`<!DOCTYPE html>…`), which
//! makes `pdf-extract` fail unless the bytes after the last `%%EOF` are dropped first.
//! `pdf-extract` also panics on some malformed documents; those become ordinary errors.

use pdf_extract::{Document, OutputError, PlainTextOutput};
use std::panic::{catch_unwind, AssertUnwindSafe};
use thiserror::Error;

const EOF_MARKER: &[u8] = b"%%EOF";

/// The PDF could not be read.
#[derive(Debug, Error)]
pub enum PdfError {
    /// The bytes are not a PDF or the text extractor failed on them.
    #[error("{0}")]
    Unreadable(String),
}

/// The bytes up to and including the last `%%EOF`, or all of them when there is none.
pub(crate) fn truncate_after_last_eof(pdf: &[u8]) -> &[u8] {
    pdf.windows(EOF_MARKER.len())
        .rposition(|window| window == EOF_MARKER)
        .map_or(pdf, |start| &pdf[..start + EOF_MARKER.len()])
}

/// Opens `pdf` (truncated at the last `%%EOF`, decrypted with the empty password when encrypted)
/// and runs `read` on it, turning extractor panics into errors.
pub(crate) fn with_document<T>(
    pdf: &[u8],
    read: impl FnOnce(&Document) -> Result<T, OutputError>,
) -> Result<T, PdfError> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut document = Document::load_mem(truncate_after_last_eof(pdf))?;
        if document.is_encrypted() {
            document.decrypt("")?;
        }
        read(&document)
    }))
    .map_err(|_| {
        PdfError::Unreadable("the PDF text extractor aborted on this document".to_owned())
    })?
    .map_err(|error| PdfError::Unreadable(error.to_string()))
}

/// The plain text layer of a PDF, in the extractor's reading order.
///
/// Reading order is unreliable for tables; use [`lines_from_pdf`](super::lines_from_pdf) when
/// layout matters.
pub(crate) fn text_from_pdf(pdf: &[u8]) -> Result<String, PdfError> {
    with_document(pdf, |document| {
        let mut text = String::new();
        pdf_extract::output_doc(document, &mut PlainTextOutput::new(&mut text))?;
        Ok(text)
    })
}

/// A one-page PDF drawing `text` at the left of the page, for tests.
#[cfg(test)]
pub(crate) fn minimal_pdf(text: &str) -> Vec<u8> {
    minimal_pdf_rows(&[(100.0, text)])
}

/// A one-page PDF (600 x 200 points, Helvetica 10) drawing each `(y, text)` row at the left of
/// the page, `y` in points from the bottom, for tests. `text` must be ASCII without parentheses.
#[cfg(test)]
pub(crate) fn minimal_pdf_rows(rows: &[(f64, &str)]) -> Vec<u8> {
    let stream: String = rows
        .iter()
        .map(|(y, text)| format!("BT /F1 10 Tf 10 {y} Td ({text}) Tj ET\n"))
        .collect();
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 200]/Contents 4 0 R\
         /Resources<</Font<</F1 5 0 R>>>>>>"
            .to_owned(),
        format!("<</Length {}>>\nstream\n{stream}\nendstream", stream.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::lines_from_pdf;

    #[test]
    fn truncates_after_the_last_eof_marker() {
        assert_eq!(
            truncate_after_last_eof(b"a%%EOF\nb%%EOF\n<html>"),
            b"a%%EOF\nb%%EOF"
        );
        assert_eq!(truncate_after_last_eof(b"no marker"), b"no marker");
    }

    #[test]
    fn reads_a_minimal_pdf() {
        let lines = lines_from_pdf(&minimal_pdf("Hola mundo")).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text(), "Hola mundo");
        assert!(text_from_pdf(&minimal_pdf("Hola mundo"))
            .unwrap()
            .contains("Hola mundo"));
    }

    #[test]
    fn reads_a_pdf_followed_by_an_html_page() {
        let mut pdf = minimal_pdf("Hola mundo");
        pdf.extend(b"<!DOCTYPE html><html><body>%PDF not a document</body></html>");
        let lines = lines_from_pdf(&pdf).unwrap();
        assert_eq!(lines[0].text(), "Hola mundo");
        assert!(text_from_pdf(&pdf).unwrap().contains("Hola mundo"));
    }

    #[test]
    fn non_pdf_bytes_are_an_error_not_a_panic() {
        assert!(matches!(
            text_from_pdf(b"this is not a pdf"),
            Err(PdfError::Unreadable(_))
        ));
    }
}
