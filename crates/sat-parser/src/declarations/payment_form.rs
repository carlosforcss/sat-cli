//! Formato para pago de contribuciones federales: one row per annual installment, a totals row
//! and the capture line.
//!
//! The form has no operation number of its own: each row names the annual declaration it pays as
//! `Documento: <operation number> Parcialidad: n/N`.

use super::capture::read_capture_line;
use super::doc::Doc;
use super::form::{is_digits, parse_date, parse_money};
use super::header::{scan_labels, Key};
use super::model::{Body, InstallmentItem};
use crate::pdf::fold_str;

pub(super) fn read(doc: &Doc, warnings: &mut Vec<String>) -> Body {
    let mut adr = None;
    let mut document_number = None;
    for found in doc
        .headers
        .iter()
        .flat_map(|(_, lines)| lines.iter())
        .flat_map(|line| scan_labels(line))
    {
        let slot = match found.key {
            Key::Adr => &mut adr,
            Key::DocumentNumber => &mut document_number,
            _ => continue,
        };
        if slot.is_none() && !found.value.is_empty() {
            *slot = Some(found.value);
        }
    }

    let mut items = Vec::new();
    let mut totals = None;
    let mut updated_on = None;
    for line in &doc.body {
        let words: Vec<String> = line.words().into_iter().map(|word| word.text).collect();
        let folded: Vec<String> = words.iter().map(|word| fold_str(word)).collect();
        match folded.first().map(String::as_str) {
            Some("documento:") => items.push(read_item(&words, &folded)),
            Some("totales") => totals = Some(amounts(&words)),
            _ => {}
        }
        if folded.iter().any(|word| word == "actualizado(s)") {
            updated_on = words.iter().find_map(|word| parse_date(word));
        }
    }
    items.retain(|item: &InstallmentItem| !item.document.is_empty());
    if items.is_empty() {
        warnings.push("payment-form: no installment rows were found".to_owned());
    }
    let (total_updated, total_to_pay) = totals.unwrap_or((None, None));
    Body::PaymentForm {
        adr,
        document_number,
        items,
        total_updated,
        total_to_pay,
        updated_on,
        capture_line: read_capture_line(doc, warnings),
    }
}

/// The first two `$` amounts of a row: updated amount and amount to pay.
fn amounts(words: &[String]) -> (Option<i64>, Option<i64>) {
    let mut money = words
        .iter()
        .filter(|word| word.starts_with('$'))
        .map(|word| parse_money(word));
    (money.next().flatten(), money.next().flatten())
}

fn read_item(words: &[String], folded: &[String]) -> InstallmentItem {
    let after = |label: &str| {
        folded
            .iter()
            .position(|word| word == label)
            .and_then(|at| words.get(at + 1))
    };
    let document = after("documento:")
        .filter(|word| is_digits(word))
        .cloned()
        .unwrap_or_default();
    let (installment, installments) = after("parcialidad:")
        .and_then(|word| word.split_once('/'))
        .map_or((None, None), |(number, total)| {
            (number.parse().ok(), total.parse().ok())
        });
    let (updated_amount, amount_to_pay) = amounts(words);
    InstallmentItem {
        document,
        installment,
        installments,
        updated_amount,
        amount_to_pay,
    }
}

/// The operation number the form pays: the `Documento:` of its first row.
pub(super) fn operation_number(body: &Body) -> String {
    match body {
        Body::PaymentForm { items, .. } => items
            .first()
            .map(|item| item.document.clone())
            .unwrap_or_default(),
        _ => String::new(),
    }
}
