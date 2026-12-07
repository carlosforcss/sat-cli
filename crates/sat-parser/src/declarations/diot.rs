//! DIOT declaration (informative declaration of operations with third parties).
//!
//! First, generic version: the sections of the body are kept verbatim (see
//! [`read_generic`](super::form::read_generic)) and classified by heading.

use super::annual::sections;
use super::doc::Doc;
use super::model::Body;
use crate::pdf::fold_str;

pub(super) fn read(doc: &Doc, _warnings: &mut Vec<String>) -> Body {
    let mut totals = Vec::new();
    let mut additional = Vec::new();
    let mut informative = Vec::new();
    for section in sections(doc) {
        let heading = fold_str(&section.heading);
        if heading.starts_with("datos adicionales") {
            additional.push(section);
        } else if heading.starts_with("totales")
            || heading.starts_with("valor de actos")
            || heading.starts_with("iva ")
            || heading.is_empty()
        {
            totals.push(section);
        } else {
            informative.push(section);
        }
    }
    Body::Diot {
        totals,
        additional,
        informative,
    }
}
