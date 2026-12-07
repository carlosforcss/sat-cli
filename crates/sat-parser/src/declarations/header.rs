//! The header block printed at the top of every page.
//!
//! Acuses, payments, payment forms and current declarations print `Label: value` pairs, up to two
//! per line, so a line is split at the labels it contains. Legacy declarations print
//! uppercase labels without colons in a fixed grid and are read by column.

use super::doc::Doc;
use super::form::{
    clusters, column_groups, folded_label, is_digits, parse_date, parse_datetime, CLUSTER_GAP,
};
use super::model::{DocumentKind, Family, Header, Layout};
use crate::pdf::{fold_glyphs, fold_str, Glyph, Line};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Rfc,
    Name,
    DeclarationType,
    ComplementaryType,
    Periodicity,
    Period,
    FiscalYear,
    FiledAt,
    Medium,
    DueOn,
    FormVersion,
    OperationNumber,
    EmittedAt,
    Adr,
    DocumentNumber,
}

/// `(key, folded label, may be printed without colon at the start of a line)`.
const LABELS: &[(Key, &str, bool)] = &[
    (Key::Rfc, "rfc", true),
    (Key::Name, "nombre", true),
    (Key::DeclarationType, "tipo de declaracion", false),
    (Key::ComplementaryType, "tipo de complementaria", false),
    (Key::Periodicity, "periodicidad", false),
    (Key::Periodicity, "tipo de periodicidad", false),
    (Key::Period, "periodo de la declaracion", false),
    (Key::FiscalYear, "ejercicio", false),
    (Key::FiledAt, "fecha y hora de presentacion", false),
    (Key::Medium, "medio de presentacion", false),
    (Key::Medium, "medio presentacion", false),
    (Key::DueOn, "vencimiento obligacion", false),
    (Key::DueOn, "fecha de vencimiento", false),
    (Key::FormVersion, "version", false),
    (Key::OperationNumber, "numero de operacion", false),
    (Key::OperationNumber, "numero operacion", false),
    (Key::EmittedAt, "fecha y hora de emision", false),
    (Key::Adr, "adr", false),
    (Key::DocumentNumber, "numero de documento", false),
];

/// A header label found in a line, with the text printed after it up to the next label.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Found {
    pub key: Key,
    pub value: String,
    /// Where the value starts, in points.
    pub x0: f64,
}

/// Index in `folded` where a trailing `Hoja N de M` / `Página N de M` footer starts.
fn footer_start(folded: &[char]) -> usize {
    let text: String = folded.iter().collect();
    for prefix in ["hoja ", "pagina "] {
        if let Some(at) = text.rfind(prefix) {
            let rest = &text[at + prefix.len()..];
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            let at_word = at == 0 || text.as_bytes()[at - 1] == b' ';
            if at_word
                && tokens.len() == 3
                && is_digits(tokens[0])
                && tokens[1] == "de"
                && is_digits(tokens[2])
            {
                return text[..at].chars().count();
            }
        }
    }
    folded.len()
}

/// The header labels in a line and their values, left to right.
pub(super) fn scan_labels(line: &Line) -> Vec<Found> {
    let folded = fold_glyphs(&line.glyphs);
    let limit = footer_start(&folded);
    let mut candidates: Vec<(usize, usize, Key)> = Vec::new();
    for (key, label, bare) in LABELS {
        let pattern: Vec<char> = label.chars().collect();
        let mut start = 0;
        while start + pattern.len() <= limit {
            if folded[start..start + pattern.len()] == pattern[..]
                && (start == 0 || folded[start - 1] == ' ')
            {
                let after = start + pattern.len();
                if folded.get(after) == Some(&':') && after < limit {
                    candidates.push((start, after + 1, *key));
                } else if *bare && start == 0 && folded.get(after) == Some(&' ') && after < limit {
                    candidates.push((start, after, *key));
                }
            }
            start += 1;
        }
    }
    // Longest labels win overlaps ("tipo de periodicidad:" over "periodicidad:").
    candidates.sort_by_key(|(start, end, _)| std::cmp::Reverse(end - start));
    let mut accepted: Vec<(usize, usize, Key)> = Vec::new();
    for candidate in candidates {
        if accepted
            .iter()
            .all(|(start, end, _)| candidate.1 <= *start || candidate.0 >= *end)
        {
            accepted.push(candidate);
        }
    }
    accepted.sort_by_key(|(start, _, _)| *start);
    let mut found = Vec::new();
    for (index, (_, end, key)) in accepted.iter().enumerate() {
        let stop = accepted.get(index + 1).map_or(limit, |next| next.0);
        let glyphs = &line.glyphs[*end..stop];
        let trimmed = trim_glyphs(glyphs);
        found.push(Found {
            key: *key,
            value: trimmed.iter().map(|g| g.c).collect(),
            x0: trimmed.first().map_or(f64::NAN, |g| g.x0),
        });
    }
    found
}

/// The header labels of a cluster of wrapped lines (see [`clusters`]).
///
/// A label can wrap onto the lines above and below the line that holds its value
/// (`Fecha y hora de` / `presentación:`), so the cells of a multi-line cluster are put back in
/// one line, column by column, before scanning.
pub(super) fn scan_cluster(cluster: &[&Line]) -> Vec<Found> {
    match cluster {
        [line] => scan_labels(line),
        _ => scan_labels(&merge_cluster(cluster)),
    }
}

/// One synthetic line with the text of each column of the cluster, left to right. Characters of
/// a column start at the column's x and advance by half the font size.
fn merge_cluster(cluster: &[&Line]) -> Line {
    let size = cluster.iter().map(|line| line.size).fold(0.0, f64::max);
    let mut glyphs: Vec<Glyph> = Vec::new();
    for group in column_groups(cluster, 6.0) {
        let mut x = group.x0;
        if let Some(last) = glyphs.last() {
            glyphs.push(Glyph {
                c: ' ',
                x0: last.x1,
                x1: x.max(last.x1),
            });
        }
        for c in group.text.chars() {
            glyphs.push(Glyph {
                c,
                x0: x,
                x1: x + size / 2.0,
            });
            x += size / 2.0;
        }
    }
    Line {
        page: cluster[0].page,
        y: cluster[0].y,
        size,
        glyphs,
    }
}

fn trim_glyphs(glyphs: &[Glyph]) -> &[Glyph] {
    let start = glyphs
        .iter()
        .position(|g| g.c != ' ')
        .unwrap_or(glyphs.len());
    let end = glyphs
        .iter()
        .rposition(|g| g.c != ' ')
        .map_or(start, |i| i + 1);
    &glyphs[start..end]
}

/// One value read from a header, with where it was printed (for wrapped continuations).
struct Entry {
    key: Key,
    value: String,
    x0: f64,
}

/// Reads the header of the document; `warnings` receives anything unexpected.
pub(super) fn read(doc: &Doc, warnings: &mut Vec<String>) -> Header {
    if doc.kind.layout == Layout::Legacy
        && doc.kind.document == DocumentKind::Declaration
        && doc.kind.family == Family::Provisional
    {
        return read_legacy_declaration(doc, warnings);
    }
    read_labeled(doc, warnings)
}

fn read_labeled(doc: &Doc, warnings: &mut Vec<String>) -> Header {
    let mut first: Vec<Entry> = Vec::new();
    let mut operation_numbers: Vec<(u32, String)> = Vec::new();
    for (page, lines) in &doc.headers {
        let mut entries: Vec<Entry> = Vec::new();
        let mut seen_rfc = false;
        for cluster in clusters(lines, CLUSTER_GAP) {
            let found = scan_cluster(&cluster);
            if found.is_empty() {
                if !seen_rfc {
                    continue;
                }
                let text = cluster
                    .iter()
                    .map(|line| line.text())
                    .collect::<Vec<_>>()
                    .join(" ");
                let Some(x0) = cluster[0].glyphs.first().map(|g| g.x0) else {
                    continue;
                };
                if let Some(entry) = entries.iter_mut().rev().find(|e| (e.x0 - x0).abs() <= 3.0) {
                    let wrapped_number = is_digits(&text) && is_digits(&entry.value);
                    if wrapped_number {
                        entry.value.push_str(&text);
                    } else if entry.key != Key::OperationNumber {
                        entry.value.push(' ');
                        entry.value.push_str(&text);
                    }
                }
                continue;
            }
            for item in found {
                seen_rfc |= item.key == Key::Rfc;
                entries.push(Entry {
                    key: item.key,
                    value: item.value,
                    x0: item.x0,
                });
            }
        }
        if let Some(entry) = entries.iter().find(|e| e.key == Key::OperationNumber) {
            operation_numbers.push((*page, entry.value.clone()));
        }
        if first.is_empty() {
            first = entries;
        } else {
            // Later pages fill what the first page lacks (a header can lose a line to the
            // previous page's overflow).
            for entry in entries {
                if !first.iter().any(|e| e.key == entry.key) {
                    first.push(entry);
                }
            }
        }
    }
    if let Some((_, reference)) = operation_numbers.first() {
        for (page, number) in &operation_numbers[1..] {
            if number != reference {
                warnings.push(format!(
                    "operation-number: page {page} prints a different number than page 1"
                ));
            }
        }
    }
    header_from_entries(&first, warnings)
}

fn header_from_entries(entries: &[Entry], warnings: &mut Vec<String>) -> Header {
    let get = |key: Key| {
        entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let mut header = Header {
        rfc: get(Key::Rfc).map(|v| v.split_whitespace().next().unwrap_or("").to_owned()),
        name: get(Key::Name),
        declaration_type: get(Key::DeclarationType),
        complementary_type: get(Key::ComplementaryType),
        periodicity: get(Key::Periodicity),
        period: get(Key::Period),
        medium: get(Key::Medium),
        form_version: get(Key::FormVersion),
        operation_number: get(Key::OperationNumber)
            .map(|v| v.split_whitespace().collect::<String>())
            .unwrap_or_default(),
        ..Header::default()
    };
    header.fiscal_year = get(Key::FiscalYear).and_then(|v| v.parse().ok());
    if get(Key::FiscalYear).is_some() && header.fiscal_year.is_none() {
        warnings.push("header: the fiscal year is not a number".to_owned());
    }
    header.filed_at = date_time(get(Key::FiledAt), "filing date and time", warnings);
    header.emitted_at = date_time(get(Key::EmittedAt), "emission date and time", warnings);
    header.due_on = get(Key::DueOn).and_then(|v| {
        let date = parse_date(&v);
        if date.is_none() {
            warnings.push("header: the due date is not a dd/mm/yyyy date".to_owned());
        }
        date
    });
    header
}

fn date_time(
    value: Option<String>,
    what: &str,
    warnings: &mut Vec<String>,
) -> Option<chrono::NaiveDateTime> {
    let value = value?;
    let parsed = parse_datetime(&value);
    if parsed.is_none() {
        warnings.push(format!(
            "header: the {what} is not a dd/mm/yyyy HH:MM value"
        ));
    }
    parsed
}

/// Legacy declarations: uppercase labels in a grid, a value column right of each label column.
fn read_legacy_declaration(doc: &Doc, warnings: &mut Vec<String>) -> Header {
    let mut values: Vec<(String, String)> = Vec::new();
    let lines: Vec<&Line> = doc
        .headers
        .iter()
        .find(|(page, _)| *page == doc.all[0].page)
        .map(|(_, lines)| lines.clone())
        .unwrap_or_default();
    const LABELS: [&str; 10] = [
        "rfc",
        "curp",
        "apellido paterno",
        "apellido materno",
        "nombre(s)",
        "tipo de declaracion",
        "ejercicio",
        "periodo",
        "fecha y hora de presentacion",
        "numero de operacion",
    ];
    for cluster in clusters(&lines, CLUSTER_GAP) {
        let groups = column_groups(&cluster, 6.0);
        let mut index = 0;
        while index < groups.len() {
            let label = folded_label(&groups[index].text);
            if LABELS.contains(&label.as_str()) {
                if let Some(value) = groups.get(index + 1) {
                    if !LABELS.contains(&folded_label(&value.text).as_str()) {
                        values.push((label, value.text.clone()));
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
            .map(|(_, v)| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let name = [
        get("apellido paterno"),
        get("apellido materno"),
        get("nombre(s)"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let (declaration_type, complementary_type) = match get("tipo de declaracion") {
        Some(text) => split_complementary(&text),
        None => (None, None),
    };
    let mut header = Header {
        rfc: get("rfc"),
        name: (!name.is_empty()).then_some(name),
        curp: get("curp"),
        declaration_type,
        complementary_type,
        period: get("periodo"),
        operation_number: get("numero de operacion")
            .map(|v| v.split_whitespace().collect::<String>())
            .unwrap_or_default(),
        ..Header::default()
    };
    header.fiscal_year = get("ejercicio").and_then(|v| v.parse().ok());
    header.filed_at = date_time(
        get("fecha y hora de presentacion"),
        "filing date and time",
        warnings,
    );
    header
}

/// `Complementaria de Modificación de Obligaciones` → (`Complementaria`, `Modificación de
/// Obligaciones`); anything else is only a declaration type.
pub(super) fn split_complementary(text: &str) -> (Option<String>, Option<String>) {
    let text = text.trim();
    let folded = fold_str(text);
    match folded.strip_prefix("complementaria de ") {
        Some(_) => {
            let skip = "complementaria de ".chars().count();
            let subtype: String = text.chars().skip(skip).collect();
            (Some("Complementaria".to_owned()), Some(subtype))
        }
        None => (Some(text.to_owned()), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::lines_from_fixture;

    fn scan(fixture: &str) -> Vec<(Key, String)> {
        let lines = lines_from_fixture(fixture);
        let refs: Vec<&Line> = lines.iter().collect();
        clusters(&refs, CLUSTER_GAP)
            .iter()
            .flat_map(|cluster| scan_cluster(cluster))
            .map(|found| (found.key, found.value))
            .collect()
    }

    #[test]
    fn splits_a_line_at_its_labels_and_drops_the_page_footer() {
        let found = scan(
            "1 78 8 | 36:RFC: | 181:XAXX010101000 | 530:Hoja 1 de 3\n\
             1 121 8 | 36:Tipo de declaración: | 181:Complementaria | 327:Tipo de Complementaria: | 448:Modificación de Obligaciones\n\
             1 136 8 | 36:Tipo de periodicidad: | 181:Mensual",
        );
        assert_eq!(
            found,
            [
                (Key::Rfc, "XAXX010101000".to_owned()),
                (Key::DeclarationType, "Complementaria".to_owned()),
                (
                    Key::ComplementaryType,
                    "Modificación de Obligaciones".to_owned()
                ),
                (Key::Periodicity, "Mensual".to_owned()),
            ],
            "the longer `tipo de periodicidad` wins over `periodicidad`"
        );
    }

    #[test]
    fn reads_labels_without_a_colon_at_the_start_of_a_line() {
        let found = scan("1 90 8 | 43:Nombre | 189:JUAN PEREZ LOPEZ");
        assert_eq!(found, [(Key::Name, "JUAN PEREZ LOPEZ".to_owned())]);
        assert!(scan("1 90 8 | 43:Texto con nombre dentro").is_empty());
    }

    #[test]
    fn puts_a_label_wrapped_around_its_value_back_together() {
        let found = scan(
            "1 160 8 | 332:Fecha y hora de\n\
             1 165 8 | 43:Número de operación: | 175:261590127664 | 437:28/04/2026 10:08\n\
             1 170 8 | 332:presentación:",
        );
        assert_eq!(
            found,
            [
                (Key::OperationNumber, "261590127664".to_owned()),
                (Key::FiledAt, "28/04/2026 10:08".to_owned()),
            ]
        );
    }

    #[test]
    fn splits_a_complementaria_declaration_type() {
        assert_eq!(
            split_complementary("Complementaria de Obligación no presentada"),
            (
                Some("Complementaria".to_owned()),
                Some("Obligación no presentada".to_owned())
            )
        );
        assert_eq!(
            split_complementary("Normal"),
            (Some("Normal".to_owned()), None)
        );
    }
}
