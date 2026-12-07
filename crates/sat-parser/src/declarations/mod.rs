//! SAT declaration PDFs: declarations, acuses de recibo, payment records and payment forms.
//!
//! [`parse_declaration`] reads one PDF into a [`ParsedDeclaration`]: the document kind
//! (provisional, annual or DIOT, in the current or the legacy renderer), the header block every
//! page repeats, and a body specific to the kind of document. Acuses, payment records and
//! payment forms are read completely (concepts, capture line, bank payment, seal). Declaration
//! bodies are read into sections of label/value fields, tables with named columns and typed
//! 12-month histories, with the unambiguous figures (ingresos, deducciones, base gravable,
//! impuesto a cargo, IVA, cantidad a pagar…) as `key_figures`; whatever is not recognized stays
//! verbatim.
//!
//! Parsing is partial: only an unreadable PDF, an unrecognized document type or a missing
//! operation number is an error. Anything else unexpected becomes a [`ParsedDeclaration::warnings`]
//! entry, and warnings never contain text from the document.
//!
//! Layout is read from positioned glyphs ([`crate::pdf`]); labels are matched ignoring case and
//! accents. Money is `i64` centavos; dates and times are Mexico local time (the PDFs carry no
//! time zone).

mod acknowledgement;
mod annual;
mod body;
mod capture;
mod concepts;
mod detect;
mod diot;
mod doc;
mod error;
mod figures;
mod form;
mod header;
mod model;
mod payment;
mod payment_form;
mod provisional;

pub use error::DeclarationError;
pub use model::{
    BankPayment, Body, CaptureLine, DocumentKind, Family, Field, Header, History, HistoryRow,
    InstallmentItem, Layout, ObligationSection, ParsedDeclaration, PaymentConcept, PaymentDetail,
    PersonalDeduction, PersonalDeductions, Section, Table, TableRow,
};

use crate::pdf::{lines_from_pdf, Line};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_annual_diot;
#[cfg(test)]
mod tests_provisional;

/// Version of the output shape and semantics. Bumped with every change to either, so stored
/// results can be re-parsed.
pub const PARSER_VERSION: u32 = 2;

/// Parses a SAT declaration, acuse, payment record or payment form PDF.
///
/// PDFs followed by an HTML page (as the legacy application serves them) are accepted.
pub fn parse_declaration(bytes: &[u8]) -> Result<ParsedDeclaration, DeclarationError> {
    parse_lines(&lines_from_pdf(bytes)?)
}

fn parse_lines(lines: &[Line]) -> Result<ParsedDeclaration, DeclarationError> {
    if lines.is_empty() {
        return Err(DeclarationError::EmptyPdf);
    }
    let kind = detect::detect(lines).ok_or(DeclarationError::UnknownType)?;
    let doc = doc::Doc::new(lines, kind);
    let mut warnings = Vec::new();
    let mut header = header::read(&doc, &mut warnings);
    let body = match (kind.document, kind.family) {
        (DocumentKind::Acknowledgement, _) => {
            acknowledgement::read(&doc, &mut header, &mut warnings)
        }
        (DocumentKind::Payment, _) => payment::read(&doc, &mut header, &mut warnings),
        (DocumentKind::PaymentForm, _) => payment_form::read(&doc, &mut warnings),
        (DocumentKind::Declaration, Family::Provisional) => provisional::read(&doc, &mut warnings),
        (DocumentKind::Declaration, Family::Annual) => annual::read(&doc, &mut warnings),
        (DocumentKind::Declaration, Family::Diot) => diot::read(&doc, &mut warnings),
    };
    if kind.document == DocumentKind::PaymentForm {
        header.operation_number = payment_form::operation_number(&body);
    }
    if header.operation_number.is_empty() {
        return Err(DeclarationError::MissingOperationNumber);
    }
    check_pages(&doc, &mut warnings);
    if header.rfc.is_none() {
        warnings.push("header: no RFC was found".to_owned());
    }
    if header.filed_at.is_none() && kind.document != DocumentKind::PaymentForm {
        warnings.push("header: no filing date was found".to_owned());
    }
    Ok(ParsedDeclaration {
        parser_version: PARSER_VERSION,
        family: kind.family,
        layout: kind.layout,
        document: kind.document,
        header,
        body,
        pages: doc.pages,
        warnings,
    })
}

/// Warns when a page footer's total (`Hoja N de M`) differs from the pages the PDF has.
fn check_pages(doc: &doc::Doc, warnings: &mut Vec<String>) {
    let totals: std::collections::BTreeSet<u32> = doc
        .all
        .iter()
        .filter_map(form::page_marker)
        .map(|(_, total)| total)
        .collect();
    if totals.iter().any(|total| *total != doc.pages) {
        warnings.push(format!(
            "page-count: the page footers announce {} page(s) and the PDF has {}",
            totals
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            doc.pages
        ));
    }
}
