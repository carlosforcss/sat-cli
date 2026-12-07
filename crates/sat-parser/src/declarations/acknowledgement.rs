//! Acuse de recibo: concepts, capture line, digital seal, and (annual) income types or (DIOT) the
//! declared information rows.

use super::capture::{is_seal_chunk, is_seal_label, read_capture_line, read_seal};
use super::concepts::{payable_total, read_concepts};
use super::doc::Doc;
use super::form::{cells, CELL_GAP};
use super::model::{Body, CaptureLine, Family, Field, Header, PaymentConcept};
use crate::pdf::{fold_str, Line};

pub(super) fn read(doc: &Doc, header: &mut Header, warnings: &mut Vec<String>) -> Body {
    let diot = doc.kind.family == Family::Diot;
    let concepts = if diot {
        Vec::new()
    } else {
        read_concepts(doc, warnings)
    };
    let capture_line = read_capture_line(doc, warnings);
    let seal = read_seal(doc);
    if seal.is_none() {
        warnings.push("seal: the document has no digital seal".to_owned());
    }
    complete_complementary_type(header, &concepts);
    check_total(&concepts, capture_line.as_ref(), warnings);
    Body::Acknowledgement {
        concepts,
        capture_line,
        seal,
        income_types: read_income_types(doc),
        declared: if diot { read_declared(doc) } else { Vec::new() },
    }
}

/// Legacy acuses print `Tipo de declaración: Complementaria` and give the subtype only in the
/// `(Complementaria de …)` note of each concept.
pub(super) fn complete_complementary_type(header: &mut Header, concepts: &[PaymentConcept]) {
    let complementary = header
        .declaration_type
        .as_deref()
        .is_some_and(|text| fold_str(text).starts_with("complementaria"));
    if complementary && header.complementary_type.is_none() {
        header.complementary_type = concepts
            .iter()
            .find_map(|concept| concept.note.as_deref())
            .and_then(|note| super::header::split_complementary(note).1);
    }
}

/// Warns when the payable concepts and the capture line disagree.
pub(super) fn check_total(
    concepts: &[PaymentConcept],
    capture_line: Option<&CaptureLine>,
    warnings: &mut Vec<String>,
) {
    if concepts.is_empty() {
        return;
    }
    let payable = payable_total(concepts);
    match capture_line {
        Some(line) if line.total_to_pay.is_some_and(|total| total != payable) => warnings
            .push("concept-total: the payable amounts of the concepts do not add up to the capture-line total".to_owned()),
        None if payable > 0 => {
            warnings.push("capture-line: an amount is payable but there is no capture line".to_owned());
        }
        _ => {}
    }
}

/// The lines under `INGRESOS QUE DECLARA:` up to the digital seal.
fn read_income_types(doc: &Doc) -> Vec<String> {
    doc.body
        .iter()
        .copied()
        .skip_while(|line| !fold_str(&line.text()).starts_with("ingresos que declara"))
        .skip(1)
        .take_while(|line| !is_seal_label(line) && !is_seal_chunk(line))
        .map(Line::text)
        .collect()
}

/// A value sits right of this x in `Información que declara` rows.
const VALUE_MIN_X: f64 = 300.0;

/// The rows under `Información que declara:` up to the closing paragraphs, in print order.
fn read_declared(doc: &Doc) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut pending = String::new();
    let lines = doc
        .body
        .iter()
        .copied()
        .skip_while(|line| !fold_str(&line.text()).starts_with("informacion que declara"))
        .skip(1)
        .take_while(|line| {
            let text = fold_str(&line.text());
            !(text.starts_with("los datos personales")
                || is_seal_label(line)
                || is_seal_chunk(line))
        });
    for line in lines {
        let row = cells(line, CELL_GAP);
        match row.as_slice() {
            [] => {}
            [only] if only.x0 < VALUE_MIN_X => {
                pending.push(' ');
                pending.push_str(&only.text);
            }
            [rest @ .., value] if value.x0 >= VALUE_MIN_X => {
                let mut label = std::mem::take(&mut pending);
                for cell in rest {
                    label.push(' ');
                    label.push_str(&cell.text);
                }
                let label = label.trim().to_owned();
                match (fold_str(&label).as_str(), fold_str(&value.text).as_str()) {
                    // SAT prints the word "vacio" in stray rows and as the value of group
                    // headings.
                    ("vacio", _) => {}
                    (_, "vacio") => fields.push(Field::new(label, "")),
                    _ => fields.push(Field::new(label, value.text.clone())),
                }
            }
            _ => pending.clear(),
        }
    }
    fields
}
