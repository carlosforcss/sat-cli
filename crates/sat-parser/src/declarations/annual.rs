//! Annual declaration of personas físicas.
//!
//! Sections follow SAT's headings (`DATOS DE NÓMINA` … `DETERMINACIÓN DEL PAGO ISR PERSONAS
//! FÍSICAS`), read by [`read_sections`]. The pre-loaded personal deductions become
//! [`PersonalDeductions`], the payment block [`PaymentDetail`], and the labels that name a known
//! figure get a `key` (see [`figures`]).

use super::body::{read_sections, Style};
use super::doc::Doc;
use super::figures::{annual_key, assign_fields, payment_key};
use super::form::parse_money;
use super::model::{
    Body, Field, PaymentDetail, PersonalDeduction, PersonalDeductions, Section, Table,
};
use crate::pdf::fold_str;

const STYLE: Style = Style { subsections: true };

pub(super) fn read(doc: &Doc, warnings: &mut Vec<String>) -> Body {
    let mut sections = read_sections(&doc.body, &STYLE, warnings);

    let mut payment_detail = None;
    let mut rest = Vec::new();
    for section in sections.drain(..) {
        let folded = fold_str(&section.heading);
        match folded.strip_prefix("determinacion del pago") {
            Some(tail) if payment_detail.is_none() => {
                let skip = folded.chars().count() - tail.chars().count();
                let name: String = section.heading.chars().skip(skip).collect();
                let name = name.trim();
                let mut fields = Vec::new();
                let left = take_fields(section, &mut fields);
                payment_detail = Some(PaymentDetail {
                    code: None,
                    name: (!name.is_empty()).then(|| name.to_owned()),
                    fields,
                });
                rest.extend(left);
            }
            _ => rest.push(section),
        }
    }
    let mut sections = rest;

    let mut key_figures = Vec::new();
    for section in &mut sections {
        let heading = section.heading.clone();
        key_in_section(
            section,
            &|label| annual_key(&heading, label),
            &mut key_figures,
        );
    }
    // Declarations with nothing to pay or claim have no payment block.
    if let Some(detail) = payment_detail.as_mut() {
        assign_fields(&mut detail.fields, &payment_key, &mut key_figures);
    }
    let personal_deductions = personal_deductions(&mut sections, warnings);
    Body::Annual {
        sections,
        key_figures,
        payment_detail,
        personal_deductions,
    }
}

fn key_in_section(
    section: &mut Section,
    key_of: &dyn Fn(&str) -> Option<&'static str>,
    found: &mut Vec<Field>,
) {
    assign_fields(&mut section.fields, key_of, found);
    for nested in &mut section.sections {
        key_in_section(nested, key_of, found);
    }
}

/// Moves the fields of a block (and of its nested blocks) into `fields`; what is not a field
/// stays in the block that is returned.
fn take_fields(mut section: Section, fields: &mut Vec<Field>) -> Option<Section> {
    fields.append(&mut section.fields);
    let nested = std::mem::take(&mut section.sections);
    section.sections = nested
        .into_iter()
        .filter_map(|nested| take_fields(nested, fields))
        .collect();
    (!section.is_empty()).then_some(section)
}

/// `RFC DEL EMISOR` / `MONTO DEDUCIBLE` tables of the `DEDUCCIONES PERSONALES` blocks.
fn personal_deductions(
    sections: &mut [Section],
    warnings: &mut Vec<String>,
) -> Vec<PersonalDeductions> {
    let mut groups = Vec::new();
    for section in sections
        .iter_mut()
        .filter(|section| fold_str(&section.heading).starts_with("deducciones personales"))
    {
        collect_deductions(section, &mut groups, warnings);
    }
    groups
}

fn collect_deductions(
    section: &mut Section,
    groups: &mut Vec<PersonalDeductions>,
    warnings: &mut Vec<String>,
) {
    for nested in &mut section.sections {
        collect_deductions(nested, groups, warnings);
    }
    let is_deductions = |table: &Table| {
        let columns: Vec<String> = table.columns.iter().map(|c| fold_str(c)).collect();
        columns == ["rfc del emisor", "monto deducible"]
    };
    if !section.tables.iter().any(is_deductions) {
        return;
    }
    let accepted = section.fields.iter().find_map(|field| {
        fold_str(&field.label)
            .starts_with("¿aceptas y reconoces")
            .then(|| match fold_str(&field.value).as_str() {
                "si" => Some(true),
                "no" => Some(false),
                _ => None,
            })
            .flatten()
    });
    let mut items = Vec::new();
    let mut kept = Vec::new();
    for table in std::mem::take(&mut section.tables) {
        if !is_deductions(&table) {
            kept.push(table);
            continue;
        }
        let parsed: Option<Vec<PersonalDeduction>> = table
            .rows
            .iter()
            .map(|row| {
                Some(PersonalDeduction {
                    issuer_rfc: row.cells.first().filter(|cell| is_rfc(cell))?.clone(),
                    amount_cents: parse_money(row.cells.get(1)?)?,
                })
            })
            .collect();
        match parsed {
            Some(parsed) if table.total.is_none() => items.extend(parsed),
            _ => {
                warnings.push(
                    "personal-deductions: a deductions table has a row that is not an RFC and an amount"
                        .to_owned(),
                );
                kept.push(table);
            }
        }
    }
    section.tables = kept;
    groups.push(PersonalDeductions {
        category: section.heading.clone(),
        accepted,
        items,
    });
}

/// A taxpayer RFC: 12 (moral) or 13 (física) letters and digits.
fn is_rfc(text: &str) -> bool {
    matches!(text.chars().count(), 12 | 13)
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '&')
}
