use crate::error::CsfError;
use crate::identifiers::{validate_id_cif, Rfc};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// RFC and idCIF printed on a Constancia de Situación Fiscal PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsfIdentifiers {
    pub rfc: Rfc,
    pub id_cif: String,
}

/// Reads the `RFC:` and `idCIF:` lines from the text of a CSF PDF.
///
/// The text layer is extracted in-process; no external `pdftotext` is needed.
pub fn identifiers_from_pdf(pdf: &[u8]) -> Result<CsfIdentifiers, CsfError> {
    // `pdf-extract` panics on some malformed documents; report those as ordinary errors.
    let text = catch_unwind(AssertUnwindSafe(|| pdf_extract::extract_text_from_mem(pdf)))
        .map_err(|_| CsfError::Pdf("the PDF text extractor aborted on this document".to_owned()))?
        .map_err(|error| CsfError::Pdf(error.to_string()))?;
    identifiers_from_text(&text)
}

pub(crate) fn identifiers_from_text(text: &str) -> Result<CsfIdentifiers, CsfError> {
    if text.trim().is_empty() {
        return Err(CsfError::EmptyPdf);
    }
    // Some extractors glue the page separator (`\f`) to the next line, so split on it too.
    let lines: Vec<&str> = text.split(['\n', '\r', '\u{c}']).collect();
    let rfc = line_value(&lines, "RFC:").ok_or(CsfError::RfcNotInPdf)?;
    let id_cif = line_value(&lines, "idCIF:").ok_or(CsfError::IdCifNotInPdf)?;
    Ok(CsfIdentifiers {
        rfc: Rfc::parse(rfc)?,
        id_cif: validate_id_cif(id_cif)?,
    })
}

/// First whitespace-delimited token after `prefix` on the first line that starts with it.
fn line_value<'a>(lines: &[&'a str], prefix: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.trim_start().strip_prefix(prefix))
        .and_then(|rest| rest.split_whitespace().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_identifiers_from_pdftotext_style_content() {
        let content = "Página [1] de [3]\nCÉDULA DE IDENTIFICACIÓN FISCAL\nDIM8701081LA\nidCIF: 12345678\nDatos de Identificación del Contribuyente:\nRFC: DIM8701081LA\nDenominación/Razón Social: MI EMPRESA\n";
        let identifiers = identifiers_from_text(content).unwrap();
        assert_eq!(identifiers.rfc.as_str(), "DIM8701081LA");
        assert_eq!(identifiers.id_cif, "12345678");
    }

    #[test]
    fn page_separator_glued_to_the_next_line_is_split() {
        let identifiers = identifiers_from_text(
            "CONSTANCIA DE SITUACION FISCAL\u{c}idCIF: 12345678\nRFC: DIM8701081LA",
        )
        .unwrap();
        assert_eq!(identifiers.id_cif, "12345678");
        assert_eq!(identifiers.rfc.as_str(), "DIM8701081LA");
    }

    #[test]
    fn reports_which_identifier_is_missing() {
        assert!(matches!(
            identifiers_from_text("idCIF: 12345678\n"),
            Err(CsfError::RfcNotInPdf)
        ));
        assert!(matches!(
            identifiers_from_text("RFC: DIM8701081LA\n"),
            Err(CsfError::IdCifNotInPdf)
        ));
        assert!(matches!(
            identifiers_from_text("  \n"),
            Err(CsfError::EmptyPdf)
        ));
    }

    #[test]
    fn rejects_identifiers_that_are_not_valid() {
        assert!(matches!(
            identifiers_from_text("RFC: nope\nidCIF: 1\n"),
            Err(CsfError::InvalidRfc(_))
        ));
        assert!(matches!(
            identifiers_from_text("RFC: DIM8701081LA\nidCIF: 1/2\n"),
            Err(CsfError::InvalidIdCif(_))
        ));
    }

    #[test]
    fn non_pdf_bytes_are_an_error_not_a_panic() {
        assert!(matches!(
            identifiers_from_pdf(b"this is not a pdf"),
            Err(CsfError::Pdf(_))
        ));
    }
}
