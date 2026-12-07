//! Provisional and definitive declarations (current and legacy renderers).
//!
//! The body is split by obligation. Each obligation is read by [`read_sections`] into sections,
//! label/value fields and tables (12-month histories included); `DETALLE DEL PAGO` is moved to
//! [`PaymentDetail`] and the figures that name a known amount get a `key` (see [`figures`]).

use super::body::{read_sections, Style};
use super::doc::Doc;
use super::figures::{assign_fields, assign_keys, determination_key, kind_of, payment_key, Kind};
use super::model::{Body, Field, Layout, ObligationSection, PaymentDetail, Section};
use crate::pdf::{fold_str, Glyph, Line};

const STYLE: Style = Style { subsections: false };

/// Legacy payment blocks print a second column of labels starting at about this x.
const SECOND_COLUMN_X: f64 = 340.0;

pub(super) fn read(doc: &Doc, warnings: &mut Vec<String>) -> Body {
    let (obligations, extra_sections) = match doc.kind.layout {
        Layout::Current => (current_obligations(doc, warnings), Vec::new()),
        Layout::Legacy => legacy_obligations(doc, warnings),
    };
    if obligations.is_empty() {
        warnings.push("obligations: the declaration has no obligation".to_owned());
    }
    Body::Declaration {
        obligations,
        extra_sections,
    }
}

/// Current layout: every page names the obligation it belongs to in a subtitle under the title,
/// so consecutive pages with the same subtitle form one obligation.
fn current_obligations(doc: &Doc, warnings: &mut Vec<String>) -> Vec<ObligationSection> {
    let mut obligations = Vec::new();
    let mut group: Vec<&Line> = Vec::new();
    let mut group_name: Option<String> = None;
    for (page, header) in &doc.headers {
        let name = subtitle(header);
        if group_name.as_ref() != Some(&name) && !group.is_empty() {
            obligations.push(obligation(
                group_name.take().unwrap_or_default(),
                &group,
                Layout::Current,
                warnings,
            ));
            group.clear();
        }
        group_name = Some(name);
        group.extend(doc.body_of_page(*page));
    }
    if !group.is_empty() {
        obligations.push(obligation(
            group_name.unwrap_or_default(),
            &group,
            Layout::Current,
            warnings,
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

/// Legacy layout: a new obligation starts at every `DETERMINACIÓN DEL IMPUESTO …` heading and at
/// a `DETALLE DEL PAGO` heading when the obligation already has its payment block (salary
/// withholdings have no determination).
fn legacy_obligations(
    doc: &Doc,
    warnings: &mut Vec<String>,
) -> (Vec<ObligationSection>, Vec<Section>) {
    let mut groups: Vec<Vec<&Line>> = Vec::new();
    let mut has_detail = false;
    for line in &doc.body {
        let folded = fold_str(&line.text());
        let is_heading = line.size >= 7.5;
        let starts_determination = is_heading && folded.starts_with("determinacion del impuesto");
        let starts_detail = is_heading && folded.starts_with("detalle del pago");
        if starts_determination || (starts_detail && has_detail) || groups.is_empty() {
            groups.push(Vec::new());
            has_detail = false;
        }
        has_detail |= starts_detail;
        groups.last_mut().expect("pushed").push(line);
    }
    let obligations = groups
        .iter()
        .map(|group| obligation(String::new(), group, Layout::Legacy, warnings))
        .collect();
    (obligations, Vec::new())
}

/// The lines after the first `DETALLE DEL PAGO` heading in two columns of labels (each with
/// its own values) split into the left column and then the right one, page by page.
fn split_two_columns(lines: &[&Line]) -> Option<Vec<Line>> {
    let detail = lines.iter().position(|line| {
        line.size >= 7.5 && fold_str(&line.text()).starts_with("detalle del pago")
    })?;
    let tail = &lines[detail + 1..];
    let two_columns = tail.iter().any(|line| {
        line.size < 7.5
            && super::form::cells(line, super::form::CELL_GAP)
                .iter()
                .any(|cell| {
                    (SECOND_COLUMN_X..SECOND_COLUMN_X + 16.0).contains(&cell.x0)
                        && !super::form::is_value(&cell.text)
                })
    });
    if !two_columns {
        return None;
    }
    let mut out: Vec<Line> = lines[..=detail]
        .iter()
        .map(|line| (*line).clone())
        .collect();
    // Headings and page breaks separate the stretches that are read left column first.
    let mut stretch: Vec<&Line> = Vec::new();
    let flush = |stretch: &mut Vec<&Line>, out: &mut Vec<Line>| {
        for right in [false, true] {
            for line in stretch.iter() {
                let glyphs: Vec<Glyph> = line
                    .glyphs
                    .iter()
                    .filter(|glyph| (glyph.x0 >= SECOND_COLUMN_X) == right)
                    .cloned()
                    .collect();
                if glyphs.iter().any(|glyph| glyph.c != ' ') {
                    out.push(Line {
                        glyphs: trim_spaces(glyphs),
                        ..(*line).clone()
                    });
                }
            }
        }
        stretch.clear();
    };
    for line in tail {
        let new_page = stretch.last().is_some_and(|last| last.page != line.page);
        if new_page || line.size >= 7.5 {
            flush(&mut stretch, &mut out);
        }
        if line.size >= 7.5 {
            out.push((*line).clone());
        } else {
            stretch.push(line);
        }
    }
    flush(&mut stretch, &mut out);
    Some(out)
}

fn trim_spaces(mut glyphs: Vec<Glyph>) -> Vec<Glyph> {
    while glyphs.last().is_some_and(|glyph| glyph.c == ' ') {
        glyphs.pop();
    }
    let leading = glyphs.iter().take_while(|glyph| glyph.c == ' ').count();
    glyphs.drain(..leading);
    glyphs
}

/// One obligation from its lines.
///
/// Current layouts print the obligation's name in the page subtitle and in the heading of the
/// payment block (`DETALLE DEL PAGO ISR …`); legacy layouts print `DETALLE DEL PAGO` and, in a
/// second heading, SAT's concept code and name (`R122 ISR …`).
fn obligation(
    subtitle: String,
    lines: &[&Line],
    layout: Layout,
    warnings: &mut Vec<String>,
) -> ObligationSection {
    let split = split_two_columns(lines);
    let owned: Vec<&Line> = match &split {
        Some(lines) => lines.iter().collect(),
        None => lines.to_vec(),
    };
    let mut sections = read_sections(&owned, &STYLE, warnings);
    if layout == Layout::Legacy {
        join_detail_headings(&mut sections);
    }

    let mut payment_detail: Option<PaymentDetail> = None;
    let mut rest = Vec::new();
    let mut first_heading = None;
    for section in sections {
        let folded = fold_str(&section.heading);
        match folded.strip_prefix("detalle del pago") {
            Some(tail) => {
                let skip = folded.chars().count() - tail.chars().count();
                let name: String = section.heading.chars().skip(skip).collect();
                let name = name.trim();
                let (code, name) = match split_code(name) {
                    Some((code, name)) => (Some(code), name),
                    None => (None, name.to_owned()),
                };
                let detail = payment_detail.get_or_insert_with(|| PaymentDetail {
                    code,
                    name: (!name.is_empty()).then_some(name),
                    fields: Vec::new(),
                });
                let left = take_fields(section, &mut detail.fields);
                if let Some(left) = left {
                    rest.push(left);
                }
            }
            None => {
                first_heading.get_or_insert_with(|| section.heading.clone());
                rest.push(section);
            }
        }
    }
    let mut sections = rest;

    let (code, name) = match (&payment_detail, layout) {
        (Some(detail), Layout::Legacy) => (
            detail.code.clone(),
            detail.name.clone().unwrap_or_else(|| subtitle.clone()),
        ),
        _ => (None, subtitle),
    };
    let name = if name.is_empty() {
        first_heading.unwrap_or_default()
    } else {
        name
    };

    let kind = kind_of(&name);
    if kind == Kind::Unknown {
        warnings.push(
            "obligations: an obligation has a name this parser does not know; only its payment block is typed"
                .to_owned(),
        );
    }
    let mut key_figures = assign_keys(&mut sections, &|label| determination_key(kind, label));
    if let Some(detail) = payment_detail.as_mut() {
        let mut from_detail = Vec::new();
        assign_fields(&mut detail.fields, &payment_key, &mut from_detail);
        key_figures.extend(from_detail);
        let has = |key: &str| {
            key_figures
                .iter()
                .any(|field| field.key.as_deref() == Some(key))
        };
        if !has("cantidad_a_pagar") && !has("a_favor") && !has("cantidad_a_favor") {
            warnings.push(
                "payment-detail: an obligation's payment block has neither `CANTIDAD A PAGAR` nor an amount in favor"
                    .to_owned(),
            );
        }
    } else {
        warnings.push("payment-detail: an obligation has no `DETALLE DEL PAGO` block".to_owned());
    }
    ObligationSection {
        code,
        name,
        sections,
        key_figures,
        payment_detail,
    }
}

/// Moves every field of a payment block (and of its nested parts) into `fields`. A part that also
/// holds tables stays as a section with the rest.
fn take_fields(mut section: Section, fields: &mut Vec<Field>) -> Option<Section> {
    fields.append(&mut section.fields);
    let nested = std::mem::take(&mut section.sections);
    section.sections = nested
        .into_iter()
        .filter_map(|nested| take_fields(nested, fields))
        .collect();
    (!section.is_empty()).then_some(section)
}

/// Legacy payment blocks print `DETALLE DEL PAGO` and the concept (`R122 ISR …`) as two
/// consecutive headings: they are one heading.
fn join_detail_headings(sections: &mut Vec<Section>) {
    let mut at = 0;
    while at + 1 < sections.len() {
        let bare = fold_str(&sections[at].heading) == "detalle del pago" && sections[at].is_empty();
        if bare && split_code(&sections[at + 1].heading).is_some() {
            let title = sections.remove(at).heading;
            let next = &mut sections[at];
            next.heading = format!("{title} {}", next.heading);
        }
        at += 1;
    }
}

/// `R122 ISR PERSONAS FÍSICAS` → (`R122`, `ISR PERSONAS FÍSICAS`).
fn split_code(heading: &str) -> Option<(String, String)> {
    let (code, rest) = heading.trim().split_once(' ')?;
    let digits = code.strip_prefix('R')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| (code.to_owned(), rest.trim().to_owned()))
}
