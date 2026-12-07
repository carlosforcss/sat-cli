//! Annual declaration of personas físicas.
//!
//! First, generic version: the body is split at its headings into [`Section`]s whose label/value
//! rows and raw tables are kept verbatim (see [`read_generic`]). Every page repeats the heading
//! of the section it continues, so consecutive parts with the same heading are merged.

use super::doc::Doc;
use super::form::{read_generic, Item};
use super::model::{Body, PaymentDetail, Section};
use crate::pdf::fold_str;

pub(super) fn read(doc: &Doc, _warnings: &mut Vec<String>) -> Body {
    let mut sections = sections(doc);
    let payment_detail = sections
        .iter()
        .position(|section| fold_str(&section.heading).starts_with("determinacion del pago"))
        .map(|at| sections.remove(at))
        .map(|section| PaymentDetail {
            code: None,
            name: Some(section.heading),
            fields: section.fields,
        });
    Body::Annual {
        sections,
        payment_detail,
    }
}

/// Sections of the document body, by heading, in print order. Text before the first heading is
/// the section with an empty heading.
pub(super) fn sections(doc: &Doc) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let open = |heading: &str, sections: &mut Vec<Section>| {
        if sections.last().is_none_or(|last| last.heading != heading) {
            sections.push(Section {
                heading: heading.to_owned(),
                fields: Vec::new(),
                tables: Vec::new(),
            });
        }
    };
    for item in read_generic(&doc.body) {
        match item {
            Item::Heading(heading) => open(&heading, &mut sections),
            Item::Field(field) => {
                open(field.section.as_deref().unwrap_or(""), &mut sections);
                sections.last_mut().expect("opened").fields.push(field);
            }
            Item::Table(table) => {
                open(table.heading.as_deref().unwrap_or(""), &mut sections);
                sections.last_mut().expect("opened").tables.push(table);
            }
        }
    }
    sections
}
