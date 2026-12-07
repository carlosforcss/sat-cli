//! Provisional and definitive declarations (current and legacy renderers).
//!
//! First, generic version: the body is split by obligation and each obligation keeps its
//! label/value rows and raw tables verbatim (see [`read_generic`]). Typed readers per obligation
//! can replace [`obligation_from_lines`] without changing the output model.

use super::doc::Doc;
use super::form::{read_generic, Item};
use super::model::{Body, Layout, ObligationSection, PaymentDetail};
use crate::pdf::{fold_str, Line};

pub(super) fn read(doc: &Doc, _warnings: &mut Vec<String>) -> Body {
    let obligations = match doc.kind.layout {
        Layout::Current => current_obligations(doc),
        Layout::Legacy => legacy_obligations(doc),
    };
    Body::Declaration {
        obligations,
        extra_sections: Vec::new(),
    }
}

/// Current layout: every page names the obligation it belongs to in a subtitle under the title,
/// so consecutive pages with the same subtitle form one obligation.
fn current_obligations(doc: &Doc) -> Vec<ObligationSection> {
    let mut obligations = Vec::new();
    let mut group: Vec<&Line> = Vec::new();
    let mut group_name: Option<String> = None;
    for (page, header) in &doc.headers {
        let name = subtitle(header);
        if group_name.as_ref() != Some(&name) && !group.is_empty() {
            obligations.push(obligation_from_lines(
                group_name.take().unwrap_or_default(),
                &group,
            ));
            group.clear();
        }
        group_name = Some(name);
        group.extend(doc.body_of_page(*page));
    }
    if !group.is_empty() {
        obligations.push(obligation_from_lines(
            group_name.unwrap_or_default(),
            &group,
        ));
    }
    obligations
}

/// The text of the unlabeled line under the title (the first unlabeled line is the title).
fn subtitle(header: &[&Line]) -> String {
    header
        .iter()
        .take_while(|line| !fold_str(&line.text()).starts_with("rfc"))
        .nth(1)
        .map(|line| line.text())
        .unwrap_or_default()
}

/// Legacy layout: one obligation per `DETERMINACIÓN DEL IMPUESTO …` heading.
fn legacy_obligations(doc: &Doc) -> Vec<ObligationSection> {
    let mut obligations = Vec::new();
    let mut group: Vec<&Line> = Vec::new();
    let mut name = String::new();
    for line in &doc.body {
        let text = line.text();
        if fold_str(&text).starts_with("determinacion del impuesto") {
            if !group.is_empty() {
                obligations.push(obligation_from_lines(std::mem::take(&mut name), &group));
                group.clear();
            }
            name = text;
            continue;
        }
        group.push(line);
    }
    if !group.is_empty() {
        obligations.push(obligation_from_lines(name, &group));
    }
    obligations
}

/// One obligation from its lines: fields and tables verbatim, `DETALLE DEL PAGO` apart.
///
/// Current layouts print the obligation's name in the heading (`DETALLE DEL PAGO ISR …`); legacy
/// layouts print it in a second heading that starts with SAT's concept code (`R122 ISR …`).
fn obligation_from_lines(name: String, lines: &[&Line]) -> ObligationSection {
    let mut fields = Vec::new();
    let mut tables = Vec::new();
    let mut payment_detail: Option<PaymentDetail> = None;
    let mut in_detail = false;
    for item in read_generic(lines) {
        match item {
            Item::Heading(heading) => {
                let folded = fold_str(&heading);
                if let Some(rest) = folded.strip_prefix("detalle del pago") {
                    let name: String = heading.chars().skip(folded.len() - rest.len()).collect();
                    let name = name.trim();
                    payment_detail = Some(PaymentDetail {
                        code: None,
                        name: (!name.is_empty()).then(|| name.to_owned()),
                        fields: Vec::new(),
                    });
                    in_detail = true;
                } else if let (true, Some((code, rest)), Some(detail)) =
                    (in_detail, split_code(&heading), payment_detail.as_mut())
                {
                    detail.code = Some(code);
                    detail.name = Some(rest);
                } else {
                    in_detail = false;
                }
            }
            Item::Field(field) => match payment_detail.as_mut() {
                Some(detail) if in_detail => detail.fields.push(field),
                _ => fields.push(field),
            },
            Item::Table(table) => tables.push(table),
        }
    }
    ObligationSection {
        code: None,
        name,
        fields,
        tables,
        payment_detail,
    }
}

/// `R122 ISR PERSONAS FÍSICAS` → (`R122`, `ISR PERSONAS FÍSICAS`).
fn split_code(heading: &str) -> Option<(String, String)> {
    let (code, rest) = heading.split_once(' ')?;
    let digits = code.strip_prefix('R')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| (code.to_owned(), rest.trim().to_owned()))
}
