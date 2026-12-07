//! Readers shared by every document type: values (money, dates), cells and column groups of
//! positioned lines, and generic label/value and table extraction.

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
                    previous.page == line.page && (-0.01..=gap).contains(&(line.y - previous.y))
                }) =>
            {
                cluster.push(line)
            }
            _ => clusters.push(vec![line]),
        }
    }
    clusters
}

/// The text printed in one column of a cluster: the cells of its lines that start at the same x
/// (or are centered on the same x, for headers whose wrapped lines are centered).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Group {
    pub x0: f64,
    pub x1: f64,
    pub text: String,
}

impl Group {
    fn center(&self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }
}

/// Cells of a cluster grouped by column (cells starting within `tolerance` points of the
/// column's first cell, or centered within `tolerance` of its center), left to right, each
/// column's text in top-to-bottom order.
pub(super) fn column_groups(cluster: &[&Line], tolerance: f64) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for line in cluster {
        for cell in cells(line, CELL_GAP) {
            let center = (cell.x0 + cell.x1) / 2.0;
            match groups.iter_mut().find(|group| {
                (group.x0 - cell.x0).abs() <= tolerance
                    || (group.center() - center).abs() <= tolerance
            }) {
                Some(group) => {
                    // An identifier wrapped onto the next line (operation numbers) is one token.
                    if !(is_digits(&group.text) && is_digits(&cell.text)) {
                        group.text.push(' ');
                    }
                    group.text.push_str(&cell.text);
                    group.x1 = group.x1.max(cell.x1);
                }
                None => groups.push(Group {
                    x0: cell.x0,
                    x1: cell.x1,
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

/// Whether a cell is an answer or amount of a form rather than a label: money, `NO`/`SI`, and
/// other short values that start with a digit (dates, operation numbers).
pub(super) fn is_value(text: &str) -> bool {
    parse_money(text).is_some()
        || matches!(fold_str(text).as_str(), "si" | "no")
        || text.starts_with(|c: char| c.is_ascii_digit())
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
}
