//! Readers shared by every document type: values (money, dates), cells and column groups of
//! positioned lines, and generic label/value and table extraction.

use super::model::{Field, Table};
use crate::pdf::{fold_str, words_in, Line};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

/// Money printed by SAT as centavos: `3,912`, `$12,284`, `(230)`, `-5`, `1,234.56`.
pub(super) fn parse_money(text: &str) -> Option<i64> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '$')
        .collect();
    let (negative_parentheses, inner) = match cleaned
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(inner) => (true, inner),
        None => (false, cleaned.as_str()),
    };
    let (negative_sign, digits) = match inner.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let (whole, cents) = match digits.split_once('.') {
        Some((whole, cents)) => (whole, cents),
        None => (digits, ""),
    };
    if whole.is_empty()
        || !whole.chars().all(|c| c.is_ascii_digit() || c == ',')
        || !whole.starts_with(|c: char| c.is_ascii_digit())
        || cents.len() > 2
        || !cents.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let pesos: i64 = whole.replace(',', "").parse().ok()?;
    let cents: i64 = match cents.len() {
        0 => 0,
        1 => cents.parse::<i64>().ok()? * 10,
        _ => cents.parse().ok()?,
    };
    let total = pesos.checked_mul(100)?.checked_add(cents)?;
    Some(if negative_parentheses || negative_sign {
        -total
    } else {
        total
    })
}

/// `dd/mm/yyyy`.
pub(super) fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%d/%m/%Y").ok()
}

/// `dd/mm/yyyy HH:MM` or `dd/mm/yyyy - HH:MM` (seconds optional). Mexico local time.
pub(super) fn parse_datetime(text: &str) -> Option<NaiveDateTime> {
    let mut tokens = text.split_whitespace().filter(|token| *token != "-");
    let date = parse_date(tokens.next()?)?;
    let time = tokens.next()?;
    let time = NaiveTime::parse_from_str(time, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(time, "%H:%M:%S"))
        .ok()?;
    tokens.next().is_none().then(|| date.and_time(time))
}

/// Digits and nothing else.
pub(super) fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

/// The `N` and `M` of a `Hoja N de M` or `Página N de M` footer anywhere in the line.
pub(super) fn page_marker(line: &Line) -> Option<(u32, u32)> {
    let folded = fold_str(&line.text());
    ["hoja ", "pagina "].iter().find_map(|prefix| {
        let mut search = folded.as_str();
        while let Some(at) = search.find(prefix) {
            let rest = &search[at + prefix.len()..];
            let mut tokens = rest.split_whitespace();
            if let (Some(number), Some("de"), Some(total)) =
                (tokens.next(), tokens.next(), tokens.next())
            {
                if let (Ok(number), Ok(total)) = (number.parse(), total.parse()) {
                    return Some((number, total));
                }
            }
            search = rest;
        }
        None
    })
}

/// A run of words of a line separated from the next run by a visible gap.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cell {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
}

/// Words closer together than `gap` points share a cell.
pub(super) fn cells(line: &Line, gap: f64) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for word in words_in(&line.glyphs) {
        match cells.last_mut() {
            Some(cell) if word.x0 - cell.x1 <= gap => {
                cell.text.push(' ');
                cell.text.push_str(&word.text);
                cell.x1 = word.x1;
            }
            _ => cells.push(Cell {
                text: word.text,
                x0: word.x0,
                x1: word.x1,
            }),
        }
    }
    cells
}

/// Cells of a line are separated by gaps wider than this, in points.
pub(super) const CELL_GAP: f64 = 8.0;
/// Lines of one multi-line label or cell are at most this far apart, in points.
pub(super) const CLUSTER_GAP: f64 = 8.5;

/// Consecutive lines of one page whose baselines are at most `gap` apart: the wrapped lines of
/// one printed row.
pub(super) fn clusters<'a>(lines: &[&'a Line], gap: f64) -> Vec<Vec<&'a Line>> {
    let mut clusters: Vec<Vec<&Line>> = Vec::new();
    for line in lines {
        match clusters.last_mut() {
            Some(cluster)
                if cluster.last().is_some_and(|previous| {
                    previous.page == line.page && line.y - previous.y <= gap
                }) =>
            {
                cluster.push(line)
            }
            _ => clusters.push(vec![line]),
        }
    }
    clusters
}

/// The text printed in one column of a cluster: the cells of its lines that start at the same x.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Group {
    pub x0: f64,
    pub text: String,
}

/// Cells of a cluster grouped by column (cells starting within `tolerance` points of the
/// column's first cell), left to right, each column's text in top-to-bottom order.
pub(super) fn column_groups(cluster: &[&Line], tolerance: f64) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for line in cluster {
        for cell in cells(line, CELL_GAP) {
            match groups
                .iter_mut()
                .find(|group| (group.x0 - cell.x0).abs() <= tolerance)
            {
                Some(group) => {
                    group.text.push(' ');
                    group.text.push_str(&cell.text);
                }
                None => groups.push(Group {
                    x0: cell.x0,
                    text: cell.text,
                }),
            }
        }
    }
    groups.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    groups
}

/// `text` folded, without a trailing colon and surrounding spaces.
pub(super) fn folded_label(text: &str) -> String {
    fold_str(text.trim().trim_end_matches(':').trim())
}

/// Whether the cluster is an amount cell: money, `NO`/`SI` answers and other short values that
/// sit in the value column of a form.
fn is_value(text: &str) -> bool {
    parse_money(text).is_some()
        || matches!(fold_str(text).as_str(), "si" | "no")
        || text.starts_with(|c: char| c.is_ascii_digit())
}

/// Generic, verbatim reading of a stretch of body lines into headings, label/value fields and
/// raw table rows.
///
/// A cluster (wrapped lines of one printed row) is
/// - a **heading** when it is a single uppercase cell that does not start at the label column,
/// - a **field** when it has two columns (label, value),
/// - a **table row** when it has three or more columns, or two columns that start with a value,
/// - ignored text otherwise.
pub(super) fn read_generic(lines: &[&Line]) -> Vec<Item> {
    let label_x = lines
        .iter()
        .filter_map(|line| line.glyphs.first().map(|glyph| glyph.x0))
        .fold(f64::INFINITY, f64::min);
    let mut items: Vec<Item> = Vec::new();
    let mut heading: Option<String> = None;
    let mut table: Option<Table> = None;
    let flush = |table: &mut Option<Table>, items: &mut Vec<Item>| {
        if let Some(table) = table.take() {
            items.push(Item::Table(table));
        }
    };
    for cluster in clusters(lines, CLUSTER_GAP) {
        let groups = column_groups(&cluster, 6.0);
        match groups.as_slice() {
            [] => {}
            [only] => {
                flush(&mut table, &mut items);
                if only.x0 > label_x + 30.0 && is_heading(&only.text) {
                    heading = Some(only.text.clone());
                    items.push(Item::Heading(only.text.clone()));
                }
            }
            [label, value] if !is_value(&label.text) => {
                flush(&mut table, &mut items);
                items.push(Item::Field(Field {
                    label: label.text.clone(),
                    value: value.text.clone(),
                    section: heading.clone(),
                }));
            }
            groups => {
                let row: Vec<String> = groups.iter().map(|group| group.text.clone()).collect();
                table
                    .get_or_insert_with(|| Table {
                        heading: heading.clone(),
                        rows: Vec::new(),
                    })
                    .rows
                    .push(row);
            }
        }
    }
    flush(&mut table, &mut items);
    items
}

fn is_heading(text: &str) -> bool {
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek().is_some() && letters.all(|c| !c.is_lowercase())
}

/// What [`read_generic`] found, in print order.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Item {
    Heading(String),
    Field(Field),
    Table(Table),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::lines_from_fixture;

    #[test]
    fn money_is_read_as_centavos() {
        assert_eq!(parse_money("3,912"), Some(391_200));
        assert_eq!(parse_money("$12,284"), Some(1_228_400));
        assert_eq!(parse_money("(230)"), Some(-23_000));
        assert_eq!(parse_money("-5"), Some(-500));
        assert_eq!(parse_money("1,234.5"), Some(123_450));
        assert_eq!(parse_money("$ 0"), Some(0));
        assert_eq!(parse_money("vacio"), None);
        assert_eq!(parse_money("12.345"), None);
        assert_eq!(parse_money(""), None);
        assert_eq!(parse_money("$"), None);
    }

    #[test]
    fn dates_have_no_time_zone() {
        assert_eq!(
            parse_datetime("23/05/2025 14:52").unwrap().to_string(),
            "2025-05-23 14:52:00"
        );
        assert_eq!(
            parse_datetime("02/12/2026 - 23:13").unwrap().to_string(),
            "2026-12-02 23:13:00"
        );
        assert_eq!(parse_datetime("23/05/2025"), None);
        assert_eq!(parse_date("31/02/2025"), None);
    }

    #[test]
    fn reads_page_footers() {
        let lines = lines_from_fixture("1 10 8 | 36:RFC: | 181:XAXX010101000 | 527:Hoja 2 de 3");
        assert_eq!(page_marker(&lines[0]), Some((2, 3)));
        let lines = lines_from_fixture("1 10 8 | 505:Declaraciones::Página 1 de 2");
        assert_eq!(page_marker(&lines[0]), Some((1, 2)));
    }

    #[test]
    fn groups_wrapped_cells_by_column() {
        let lines = lines_from_fixture(
            "1 100 8 | 52:FECHA Y HORA DE | 339:NÚMERO DE\n\
             1 104 8 | 172:30/01/2025 22:43 | 459:123456789\n\
             1 108 8 | 52:PRESENTACIÓN | 339:OPERACIÓN",
        );
        let refs: Vec<&Line> = lines.iter().collect();
        let clusters = clusters(&refs, CLUSTER_GAP);
        assert_eq!(clusters.len(), 1);
        let groups = column_groups(&clusters[0], 6.0);
        let texts: Vec<&str> = groups.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "FECHA Y HORA DE PRESENTACIÓN",
                "30/01/2025 22:43",
                "NÚMERO DE OPERACIÓN",
                "123456789"
            ]
        );
    }

    #[test]
    fn generic_reading_splits_headings_fields_and_tables() {
        let lines = lines_from_fixture(
            "1 100 8 | 196:DETERMINACIÓN DEL IMPUESTO\n\
             1 120 8 | 44:INGRESOS DEL PERIODO | 339:1,000\n\
             1 134 8 | 44:ISR RETENIDO DE | 339:5\n\
             1 141 8 | 44:ACUERDO A LOS REGISTROS\n\
             1 160 8 | 44:Enero | 229:0 | 244:Presentada | 360:571199543\n\
             1 175 8 | 44:Febrero | 229:0 | 244:Presentada | 360:575158964",
        );
        let refs: Vec<&Line> = lines.iter().collect();
        let items = read_generic(&refs);
        assert_eq!(
            items[0],
            Item::Heading("DETERMINACIÓN DEL IMPUESTO".to_owned())
        );
        let fields: Vec<&Field> = items
            .iter()
            .filter_map(|item| match item {
                Item::Field(field) => Some(field),
                _ => None,
            })
            .collect();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[1].label, "ISR RETENIDO DE ACUERDO A LOS REGISTROS");
        assert_eq!(
            fields[0].section.as_deref(),
            Some("DETERMINACIÓN DEL IMPUESTO")
        );
        let tables: Vec<&Table> = items
            .iter()
            .filter_map(|item| match item {
                Item::Table(table) => Some(table),
                _ => None,
            })
            .collect();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows.len(), 2);
        assert_eq!(tables[0].rows[0][2], "Presentada");
    }
}
