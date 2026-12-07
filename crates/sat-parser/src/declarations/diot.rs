//! DIOT declaration (informative declaration of operations with third parties).

use super::body::{field, read_sections, Style};
use super::doc::Doc;
use super::form::parse_money;
use super::model::{Body, Field, Section, Table};
use crate::pdf::fold_str;

const STYLE: Style = Style { subsections: false };

pub(super) fn read(doc: &Doc, warnings: &mut Vec<String>) -> Body {
    let sections = read_sections(&doc.body, &STYLE, warnings);
    let mut totals = Vec::new();
    let mut additional = Vec::new();
    let mut informative = Vec::new();
    for section in sections {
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

    let mut key_figures = Vec::new();
    for section in totals.iter_mut().chain(additional.iter_mut()) {
        key_figures_of(section, &mut key_figures);
    }
    let operations = find_field(&totals, "total de operaciones que relaciona")
        .and_then(|field| field.value.trim().parse().ok());
    if operations.is_none() {
        warnings.push("totals: no `TOTAL DE OPERACIONES QUE RELACIONA` was found".to_owned());
    }
    let applied_incentives = find_field(&informative, "¿aplicaste estimulos fiscales?").and_then(
        |field| match fold_str(&field.value).as_str() {
            "si" => Some(true),
            "no" => Some(false),
            _ => None,
        },
    );
    Body::Diot {
        totals,
        additional,
        informative,
        key_figures,
        operations,
        applied_incentives,
    }
}

fn find_field<'a>(sections: &'a [Section], folded_label: &str) -> Option<&'a Field> {
    sections.iter().find_map(|section| {
        section
            .fields
            .iter()
            .find(|field| fold_str(&field.label) == folded_label)
            .or_else(|| find_field(&section.sections, folded_label))
    })
}

/// Row of a totals table → key of each of its amounts, by the folded row label and column.
fn table_key(label: &str, column: &str) -> Option<&'static str> {
    let column = fold_str(column);
    Some(match (label, column.as_str()) {
        (
            "actos o actividades totales pagados a la tasa del 16% de iva",
            "valor total de actos o actividades pagadas",
        ) => "actos_16_valor_total",
        (
            "actos o actividades totales pagados a la tasa del 16% de iva",
            "devoluciones, descuentos y bonificaciones",
        ) => "actos_16_devoluciones",
        (
            "actos o actividades totales pagados a la tasa del 16% de iva",
            "valor neto de actos o actividades",
        ) => "actos_16_valor_neto",
        ("actos o actividades totales pagados a la tasa del 16% de iva", "iva pagado") => {
            "actos_16_iva_pagado"
        }
        ("total del impuesto al valor agregado sin incluir importaciones", "iva pagado") => {
            "iva_pagado_sin_importaciones"
        }
        ("suma del impuesto al valor agregado incluyendo importaciones", "iva pagado") => {
            "iva_pagado_total"
        }
        ("suma del iva pagado (iva acreditable incluyendo importaciones)", "iva acreditable") => {
            "iva_acreditable_total"
        }
        ("suma del iva pagado (no acreditable incluyendo importaciones)", "total") => {
            "iva_no_acreditable_total"
        }
        _ => return None,
    })
}

/// Label of a `DATOS ADICIONALES` field → key.
fn additional_key(label: &str) -> Option<&'static str> {
    Some(match label {
        "iva retenido por el contribuyente:" => "iva_retenido",
        "valor de los demas actos o actividades pagados a la tasa del 0% de iva:" => "actos_tasa_0",
        "valor de los actos o actividades pagados por los que no se pagara el iva (exentos):" => {
            "actos_exentos"
        }
        "valor de los actos o actividades pagados en la importacion de bienes y servicios por los que no se pagara el iva (exentos):" => {
            "actos_exentos_importacion"
        }
        "actos o actividades no objeto del iva realizados en territorio nacional:" => {
            "actos_no_objeto_nacional"
        }
        "actos o actividades no objeto del iva por no contar con establecimiento en territorio nacional:" => {
            "actos_no_objeto_sin_establecimiento"
        }
        _ => return None,
    })
}

fn key_figures_of(section: &mut Section, found: &mut Vec<Field>) {
    for field in &mut section.fields {
        if let Some(key) = additional_key(&fold_str(&field.label)) {
            field.key = Some(key.to_owned());
            found.push(field.clone());
        }
    }
    for table in &section.tables {
        figures_of_table(table, found);
    }
    for nested in &mut section.sections {
        key_figures_of(nested, found);
    }
}

/// The amounts of the rows that name a known figure, as fields labeled `row / column`.
fn figures_of_table(table: &Table, found: &mut Vec<Field>) {
    for row in &table.rows {
        let Some(label) = row.cells.first() else {
            continue;
        };
        let folded = fold_str(label);
        for (column, cell) in table.columns.iter().zip(&row.cells).skip(1) {
            let Some(key) = table_key(&folded, column) else {
                continue;
            };
            if found.iter().any(|known| known.key.as_deref() == Some(key)) {
                continue;
            }
            let mut figure = field(format!("{label} / {column}"), cell.clone());
            figure.amount_cents = parse_money(cell);
            figure.key = Some(key.to_owned());
            found.push(figure);
        }
    }
}
