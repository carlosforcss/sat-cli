//! Información registrada de pagos de contribuciones federales: the acuse's concepts and capture
//! line, plus the bank block with the payment as the bank recorded it.

use super::acknowledgement::{check_total, complete_complementary_type};
use super::capture::{is_seal_chunk, is_seal_label, read_capture_line, read_seal};
use super::concepts::read_concepts;
use super::doc::Doc;
use super::form::{clusters, column_groups, folded_label, parse_date, parse_money, CLUSTER_GAP};
use super::model::{BankPayment, Body, Header};
use crate::pdf::{fold_str, Line};

pub(super) fn read(doc: &Doc, header: &mut Header, warnings: &mut Vec<String>) -> Body {
    let concepts = read_concepts(doc, warnings);
    let capture_line = read_capture_line(doc, warnings);
    let seal = read_seal(doc);
    if seal.is_none() {
        warnings.push("seal: the document has no digital seal".to_owned());
    }
    complete_complementary_type(header, &concepts);
    check_total(&concepts, capture_line.as_ref(), warnings);
    let bank_payment = read_bank_payment(doc, warnings);
    if bank_payment.is_none() && capture_line.is_some() {
        warnings.push("bank-payment: the payment record has no bank block".to_owned());
    }
    Body::Payment {
        concepts,
        capture_line,
        bank_payment,
        seal,
    }
}

const BANK_LABELS: [&str; 7] = [
    "institucion de credito",
    "fecha del pago",
    "linea de captura",
    "medio de presentacion",
    "importe pagado",
    "no. de operacion",
    "llave de pago",
];

/// Reads `INFORMACIÓN DEL PAGO RECIBIDO EN LA INSTITUCIÓN DE CRÉDITO AUTORIZADA`.
///
/// Labels wrap onto two or three lines with the value on the middle one, so each cluster of
/// lines is read by column: a column whose text is a known label takes the next column as value.
fn read_bank_payment(doc: &Doc, warnings: &mut Vec<String>) -> Option<BankPayment> {
    let start = doc
        .body
        .iter()
        .position(|line| fold_str(&line.text()).starts_with("informacion del pago recibido"))?;
    let lines: Vec<&Line> = doc.body[start + 1..]
        .iter()
        .copied()
        .filter(|line| !is_seal_chunk(line) && !is_seal_label(line))
        .collect();
    let mut values: Vec<(String, String)> = Vec::new();
    for cluster in clusters(&lines, CLUSTER_GAP) {
        let groups = column_groups(&cluster, 6.0);
        let mut index = 0;
        while index < groups.len() {
            let label = folded_label(&groups[index].text);
            if BANK_LABELS.contains(&label.as_str()) {
                if let Some(value) = groups.get(index + 1) {
                    if !BANK_LABELS.contains(&folded_label(&value.text).as_str()) {
                        values.push((label, value.text.trim().to_owned()));
                        index += 1;
                    }
                }
            }
            index += 1;
        }
    }
    let get = |label: &str| {
        values
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, v)| v.clone())
            .filter(|v| !v.is_empty())
    };
    let bank = BankPayment {
        institution: get("institucion de credito"),
        paid_on: get("fecha del pago").and_then(|v| parse_date(&v)),
        line: get("linea de captura").map(|v| v.split_whitespace().collect()),
        medium: get("medio de presentacion"),
        amount: get("importe pagado").and_then(|v| parse_money(&v)),
        bank_operation_number: get("no. de operacion"),
        payment_key: get("llave de pago"),
    };
    if values.len() < BANK_LABELS.len() {
        warnings.push("bank-payment: some bank block fields were not found".to_owned());
    }
    if bank == BankPayment::default() {
        return None;
    }
    Some(bank)
}
