//! Structured reading of declaration bodies (provisional, annual, DIOT): headings, label/value
//! fields and named-column tables, whatever the application.
//!
//! The lines of the body are read in two passes:
//!
//! 1. **Classification.** Lines are grouped into clusters (the wrapped lines of one printed row)
//!    and each cluster is a *heading* (one cell in a font of 7 points or more), a *table header*
//!    (several label cells), a *table row* (only right after a header), a *field* (label and
//!    optional value) or *loose* cells that fit nothing.
//! 2. **Assembly.** Headings build a tree of [`Section`]s; a header opens a table whose rows are
//!    aligned to its columns; fields printed under a row before the header is repeated are that
//!    row's details; a table interrupted by a page break (SAT repeats the header) is joined; 12-month
//!    history tables become [`History`].
//!
//! Nothing printed is dropped: cells that fit nothing are kept as rows of a table without
//! columns, and a `structure` warning counts them.

use super::form::{clusters, column_groups, is_digits, is_value, parse_date, parse_money, Group};
use super::model::{Field, History, HistoryRow, Section, Table, TableRow};
use crate::pdf::{fold_str, Line};

/// What differs between the renderers.
pub(super) struct Style {
    /// Whether the 7 pt headings in capitals (other than `DETALLE…`/`DESGLOSE…`) are a level of
    /// their own between the page heading and the detail blocks (annual declarations).
    pub subsections: bool,
}

/// Lines of a wrapped row are at most this far apart in every renderer seen so far (6 to 7 pt
/// between wrapped lines). The DIOT renderer wraps at 10.2 pt, and its rows are 12.2 pt apart,
/// so the gap follows the dominant spacing of the lines when that is wider.
const MIN_CLUSTER_GAP: f64 = 8.5;

/// The distance between lines of one wrapped row: the most common spacing under 11.5 pt, plus a
/// point, when it is wider than [`MIN_CLUSTER_GAP`].
fn cluster_gap(lines: &[&Line]) -> f64 {
    let mut counts: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for pair in lines.windows(2) {
        let distance = pair[1].y - pair[0].y;
        if pair[0].page == pair[1].page && (4.0..11.5).contains(&distance) {
            *counts.entry((distance * 10.0).round() as i64).or_default() += 1;
        }
    }
    let dominant = counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map_or(0.0, |(tenths, _)| tenths as f64 / 10.0);
    (dominant + 1.0).max(MIN_CLUSTER_GAP)
}

/// Fonts of this size or more print headings; 8 pt is the page-wide level, 7 pt the smaller ones.
const HEADING_SIZE: f64 = 6.9;
const SECTION_SIZE: f64 = 7.5;
/// A cell this close to the first column of a table (in points) belongs to its rows.
const ROW_TOLERANCE: f64 = 2.5;
/// A cluster right of the first column by more than this, right after a header, finishes a cell
/// of the row cut by the page break.
const CONTINUATION_X: f64 = 20.0;
/// A cell is in the last column whose header starts at most this far to its right.
const COLUMN_SLACK: f64 = 3.0;

#[derive(Debug, Clone)]
struct Col {
    x0: f64,
    name: String,
}

#[derive(Debug)]
enum Event {
    Heading {
        level: u8,
        text: String,
    },
    Header {
        columns: Vec<Col>,
        caption: Option<String>,
        page_top: bool,
    },
    Row(Vec<Group>),
    Total(Vec<Group>),
    /// Text that finishes a cell of the last row of the table on the previous page (SAT cuts a
    /// wrapped status between pages and repeats the header in between).
    Continuation(Vec<Group>),
    Field {
        x0: f64,
        label: String,
        value: String,
    },
    Loose(Vec<Group>),
}

/// Reads the body lines into sections. `warnings` receives one `structure` entry when some cells
/// could not be classified.
pub(super) fn read_sections(
    lines: &[&Line],
    style: &Style,
    warnings: &mut Vec<String>,
) -> Vec<Section> {
    let (events, base_x) = classify(lines, style);
    let (sections, loose) = assemble(events, base_x);
    if loose > 0 {
        warnings.push(format!(
            "structure: {loose} row(s) of cells fit no field or table and are kept without column names"
        ));
    }
    sections
}

// ---------------------------------------------------------------------------------------------
// Pass 1: classification
// ---------------------------------------------------------------------------------------------

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

fn is_month(text: &str) -> bool {
    MONTHS.contains(&fold_str(text.trim()).as_str())
}

fn has_value(groups: &[Group]) -> bool {
    groups.iter().any(|group| is_value(&group.text))
}

struct Cluster {
    groups: Vec<Group>,
    size: f64,
    page: u32,
}

/// The state of the table rows are being read into.
struct Active {
    rows: usize,
    /// Where the first column of the header starts.
    header_x: f64,
    row_x: f64,
    closed: bool,
}

impl Active {
    fn accepts(&self, groups: &[Group]) -> bool {
        if self.rows == 0 {
            // The first row starts under the first column, or further left when it has a label
            // the header does not name.
            let x = groups[0].x0;
            return (x - self.header_x).abs() <= ROW_TOLERANCE || x < self.header_x - 12.0;
        }
        (has_value(groups) || is_month(&groups[0].text))
            && (groups[0].x0 - self.row_x).abs() <= ROW_TOLERANCE
    }
}

fn is_total(groups: &[Group]) -> bool {
    groups
        .first()
        .is_some_and(|group| fold_str(&group.text) == "total")
}

/// Several label cells and no value: the header of a table. With two cells it must not start
/// where fields print their label (the first column plus one, two or three indents of 10 pt).
fn is_header(groups: &[Group], base_x: f64) -> bool {
    if groups.len() < 2 || has_value(groups) {
        return false;
    }
    if groups.len() >= 3 {
        return true;
    }
    let x = groups[0].x0;
    x > base_x + 3.0
        && !(1..=3).any(|indent| (x - (base_x + 10.0 * f64::from(indent))).abs() <= 1.5)
}

/// The x where the labels of the fields start: the leftmost label with an amount (or, when
/// nothing has one, the leftmost label).
fn base_x(clusters: &[Cluster]) -> f64 {
    let leftmost = |keep: &dyn Fn(&Cluster) -> bool| {
        clusters
            .iter()
            .filter(|cluster| cluster.size < HEADING_SIZE && keep(cluster))
            .map(|cluster| cluster.groups[0].x0)
            .fold(f64::INFINITY, f64::min)
    };
    let with_amount = leftmost(&|cluster| {
        cluster.groups.len() == 2
            && !is_value(&cluster.groups[0].text)
            && parse_money(&cluster.groups[1].text).is_some()
    });
    if with_amount.is_finite() {
        with_amount
    } else {
        let any = leftmost(&|cluster| cluster.groups.len() <= 2);
        if any.is_finite() {
            any
        } else {
            0.0
        }
    }
}

fn classify(lines: &[&Line], style: &Style) -> (Vec<Event>, f64) {
    let clusters: Vec<Cluster> = clusters(lines, cluster_gap(lines))
        .into_iter()
        .map(|cluster| Cluster {
            groups: column_groups(&cluster, 6.0),
            size: cluster.iter().map(|line| line.size).fold(0.0, f64::max),
            page: cluster[0].page,
        })
        .filter(|cluster| !cluster.groups.is_empty())
        .collect();
    let base_x = base_x(&clusters);

    let mut events = Vec::new();
    let mut active: Option<Active> = None;
    let mut page = None;
    let mut content_on_page = false;
    let mut pending_caption: Option<(String, bool)> = None;
    // The last heading of each level: a heading SAT repeats at the top of the next page does
    // not end the table that continues there.
    let mut last_heading: [Option<String>; 4] = Default::default();
    for (index, cluster) in clusters.iter().enumerate() {
        if page != Some(cluster.page) {
            page = Some(cluster.page);
            content_on_page = false;
        }
        let groups = &cluster.groups;
        if groups.len() == 1 && cluster.size >= HEADING_SIZE {
            let text = groups[0].text.clone();
            let level = if cluster.size >= SECTION_SIZE {
                1
            } else if style.subsections && is_subsection_title(&text, &groups[0]) {
                2
            } else {
                3
            };
            let repeated = last_heading[usize::from(level)].as_deref() == Some(text.as_str());
            if !repeated {
                last_heading[usize::from(level)..].fill(None);
                last_heading[usize::from(level)] = Some(text.clone());
                active = None;
            }
            events.push(Event::Heading { level, text });
            continue;
        }
        if let Some(state) = active.as_mut().filter(|state| !state.closed) {
            if is_total(groups) {
                events.push(Event::Total(groups.clone()));
                active = None;
                content_on_page = true;
                continue;
            }
            if state.accepts(groups) {
                if state.rows == 0 {
                    state.row_x = groups[0].x0;
                }
                state.rows += 1;
                events.push(Event::Row(groups.clone()));
                content_on_page = true;
                continue;
            }
            if state.rows == 0
                && groups
                    .iter()
                    .all(|g| g.x0 > state.header_x + CONTINUATION_X)
            {
                events.push(Event::Continuation(groups.clone()));
                content_on_page = true;
                continue;
            }
            state.closed = true;
        }
        let page_top = !content_on_page;
        content_on_page = true;
        if is_header(groups, base_x) {
            let (caption, page_top) = match pending_caption.take() {
                Some((caption, top)) => (Some(caption), top),
                None => (None, page_top),
            };
            events.push(Event::Header {
                columns: groups
                    .iter()
                    .map(|group| Col {
                        x0: group.x0,
                        name: group.text.clone(),
                    })
                    .collect(),
                caption,
                page_top,
            });
            active = Some(Active {
                rows: 0,
                header_x: groups[0].x0,
                row_x: 0.0,
                closed: false,
            });
            continue;
        }
        match groups.as_slice() {
            [only] if !is_value(&only.text) => {
                let next_is_header = clusters[index + 1..]
                    .iter()
                    // Past the page heading SAT repeats at the top of the next page.
                    .find(|next| {
                        next.page == cluster.page
                            || next.groups.len() != 1
                            || next.size < HEADING_SIZE
                    })
                    .is_some_and(|next| {
                        next.size < HEADING_SIZE && is_header(&next.groups, base_x)
                    });
                if next_is_header {
                    pending_caption = Some((only.text.clone(), page_top));
                } else {
                    events.push(Event::Field {
                        x0: only.x0,
                        label: only.text.clone(),
                        value: String::new(),
                    });
                }
            }
            [label, value] if !is_value(&label.text) => events.push(Event::Field {
                x0: label.x0,
                label: label.text.clone(),
                value: value.text.clone(),
            }),
            _ => events.push(Event::Loose(groups.clone())),
        }
    }
    (events, base_x)
}

/// The center of the printable width of a page, in points.
const PAGE_CENTER: f64 = 297.0;

/// A 7 pt heading that is a level of its own: in capitals, centered on the page like the 8 pt
/// ones (detail blocks are centered on their own, narrower, frame) and not a `DETALLE…` or
/// `DESGLOSE…` block.
fn is_subsection_title(text: &str, group: &Group) -> bool {
    let folded = fold_str(text);
    let is_upper = text.chars().any(char::is_alphabetic) && !text.chars().any(char::is_lowercase);
    let centered = ((group.x0 + group.x1) / 2.0 - PAGE_CENTER).abs() <= 25.0;
    is_upper && centered && !folded.starts_with("detalle") && !folded.starts_with("desglose")
}

// ---------------------------------------------------------------------------------------------
// Pass 2: assembly
// ---------------------------------------------------------------------------------------------

/// Whether a label states a count rather than money.
fn is_count_label(label: &str) -> bool {
    let folded = fold_str(label);
    folded.contains("numero de")
        || folded.contains("trabajadores")
        || folded.contains("total de operaciones")
}

/// A verbatim field with its amount parsed when the label is not a count.
pub(super) fn field(label: impl Into<String>, value: impl Into<String>) -> Field {
    let mut field = Field::new(label, value);
    if !is_count_label(&field.label) {
        field.amount_cents = parse_money(&field.value);
    }
    field
}

struct RowBuilder {
    cells: Vec<String>,
    details: Vec<Field>,
}

struct TableBuilder {
    caption: Option<String>,
    columns: Vec<Col>,
    rows: Vec<RowBuilder>,
    total: Option<RowBuilder>,
    /// Fields printed after the last row, before anything else: details of that row when the
    /// header is printed again, plain fields otherwise.
    trailing: Vec<Field>,
    /// Rows of a cluster that had no header.
    loose: bool,
    labeled: bool,
    row_x: Option<f64>,
}

impl TableBuilder {
    fn new(columns: Vec<Col>, caption: Option<String>) -> Self {
        Self {
            caption,
            columns,
            rows: Vec::new(),
            total: None,
            trailing: Vec::new(),
            loose: false,
            labeled: false,
            row_x: None,
        }
    }

    fn names(&self) -> Vec<&str> {
        self.columns.iter().map(|col| col.name.as_str()).collect()
    }

    /// Cells of a row, one per column. A row that has a cell for every column is read by
    /// position (SAT centers some headers over left-aligned cells). Otherwise cells go to the
    /// last column that starts at or before them, and a first cell far left of the first header
    /// is the row label (DIOT tables): it gets a column of its own, with an empty name.
    fn align(&mut self, groups: &[Group]) -> Vec<String> {
        if !self.labeled {
            self.labeled = true;
            self.row_x = groups.first().map(|group| group.x0);
            if let (Some(first), Some(col)) = (groups.first(), self.columns.first()) {
                if groups.len() != self.columns.len() && first.x0 < col.x0 - 12.0 {
                    self.columns.insert(
                        0,
                        Col {
                            x0: first.x0,
                            name: String::new(),
                        },
                    );
                }
            }
        }
        if groups.len() == self.columns.len() {
            return groups.iter().map(|group| group.text.clone()).collect();
        }
        align_by_x(&self.columns, groups)
    }

    fn push_row(&mut self, groups: &[Group]) {
        let cells = self.align(groups);
        self.rows.push(RowBuilder {
            cells,
            details: Vec::new(),
        });
    }

    /// The repeated header of a table that continues: later rows follow its columns.
    fn follow(&mut self, columns: &[Col]) {
        let offset = self.columns.len().saturating_sub(columns.len());
        for (col, new) in self.columns.iter_mut().skip(offset).zip(columns) {
            col.x0 = new.x0;
        }
    }

    /// Fields printed after the last row become that row's details.
    fn attach_trailing(&mut self) {
        if let Some(row) = self.rows.last_mut() {
            row.details.append(&mut self.trailing);
        }
    }
}

/// Cells of a row, one per column: each in the last column that starts at most
/// [`COLUMN_SLACK`] points to its right, joined when several share a column.
fn align_by_x(columns: &[Col], groups: &[Group]) -> Vec<String> {
    let mut cells = vec![String::new(); columns.len()];
    for group in groups {
        let index = columns
            .iter()
            .rposition(|col| col.x0 <= group.x0 + COLUMN_SLACK)
            .unwrap_or(0);
        if !cells[index].is_empty() {
            cells[index].push(' ');
        }
        cells[index].push_str(&group.text);
    }
    cells
}

/// The last table of the open section, which may still take rows printed apart from it.
struct LastTable {
    columns: Vec<Col>,
    row_x: f64,
    /// Nesting depth of the section the table was pushed to, and its index there.
    depth: usize,
    index: usize,
}

struct Tree {
    /// Open sections, outermost first, with their level.
    stack: Vec<(u8, Section)>,
    done: Vec<Section>,
    table: Option<TableBuilder>,
    /// A header that repeats the open table's but is not known to continue it until its first
    /// row shows a new key (the month of the next row).
    candidate: Option<TableBuilder>,
    last: Option<LastTable>,
    /// Rows kept in tables without columns.
    loose_rows: usize,
}

impl Tree {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            done: Vec::new(),
            table: None,
            candidate: None,
            last: None,
            loose_rows: 0,
        }
    }

    fn section(&mut self) -> &mut Section {
        if self.stack.is_empty() {
            self.stack.push((1, Section::new("")));
        }
        &mut self.stack.last_mut().expect("non-empty").1
    }

    /// Closes the open sections deeper than `level`.
    fn pop_to(&mut self, level: u8) {
        while self.stack.last().is_some_and(|(open, _)| *open > level) {
            let (_, section) = self.stack.pop().expect("non-empty");
            match self.stack.last_mut() {
                Some((_, parent)) => parent.sections.push(section),
                None => self.done.push(section),
            }
        }
    }

    fn heading(&mut self, level: u8, text: String) {
        let repeated = match level {
            // SAT repeats the page-wide heading, and in annual declarations the level-2 one, at
            // the top of every page the part spans.
            1 => self.stack.first().is_some_and(|(_, s)| s.heading == text),
            2 => self
                .stack
                .iter()
                .any(|(open, s)| *open == 2 && s.heading == text),
            _ => self
                .stack
                .last()
                .is_some_and(|(open, s)| *open == 3 && s.heading == text),
        };
        if repeated {
            return;
        }
        self.close_table();
        self.last = None;
        if level == 1 {
            self.pop_to(0);
        } else {
            self.section();
            self.pop_to(level - 1);
        }
        self.stack.push((level, Section::new(text)));
    }

    /// A pending repeated header that no row confirmed is a table of its own.
    fn resolve_candidate(&mut self) {
        if let Some(candidate) = self.candidate.take() {
            self.close_table();
            self.table = Some(candidate);
        }
    }

    fn close_table(&mut self) {
        if let Some(candidate) = self.candidate.take() {
            // Only reached when the open table closes: the candidate has nothing to continue.
            self.close_table();
            self.table = Some(candidate);
        }
        let Some(mut builder) = self.table.take() else {
            return;
        };
        let trailing = std::mem::take(&mut builder.trailing);
        let columns: Vec<String> = builder.columns.iter().map(|col| col.name.clone()).collect();
        let to_row = |row: RowBuilder| TableRow {
            cells: row.cells,
            details: row.details,
        };
        let open_for_rows = !builder.loose && builder.total.is_none() && !builder.rows.is_empty();
        let mut last = open_for_rows.then(|| LastTable {
            columns: builder.columns.clone(),
            row_x: builder.row_x.unwrap_or(0.0),
            depth: 0,
            index: 0,
        });
        let table = Table {
            caption: builder.caption,
            columns: if builder.loose { Vec::new() } else { columns },
            rows: builder.rows.into_iter().map(to_row).collect(),
            total: builder.total.map(to_row),
        };
        let section = self.section();
        match history_of(&table) {
            Some(history) => {
                section.histories.push(history);
                self.last = None;
            }
            None => {
                if let Some(last) = last.as_mut() {
                    last.index = section.tables.len();
                }
                section.tables.push(table);
                if let Some(last) = last.as_mut() {
                    last.depth = self.stack.len();
                }
                self.last = last;
            }
        }
        self.section().fields.extend(trailing);
    }

    fn field(&mut self, x0: f64, base_x: f64, label: String, value: String) {
        self.resolve_candidate();
        let first_column = x0 <= base_x + 1.0;
        // A field at the first label column is neither a detail of a table row nor part of the
        // detail block above it.
        if first_column {
            self.close_table();
            if self.stack.last().is_some_and(|(open, _)| *open == 3) {
                self.pop_to(2);
            }
        }
        let field = field(label, value);
        match self.table.as_mut() {
            Some(table) if !table.rows.is_empty() && !table.loose => table.trailing.push(field),
            _ => {
                self.close_table();
                self.section().fields.push(field);
            }
        }
    }

    fn header(&mut self, columns: Vec<Col>, caption: Option<String>, page_top: bool) {
        self.resolve_candidate();
        let same_table = self.table.as_ref().is_some_and(|table| {
            !table.loose
                && table.total.is_none()
                && (!table.rows.is_empty() || page_top)
                && caption.is_none()
                && table.names() == columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>()
        });
        if same_table {
            let table = self.table.as_mut().expect("checked");
            if page_top || !table.trailing.is_empty() {
                table.attach_trailing();
                table.follow(&columns);
            } else {
                self.candidate = Some(TableBuilder::new(columns, None));
            }
            return;
        }
        self.close_table();
        self.table = Some(TableBuilder::new(columns, caption));
    }

    fn row(&mut self, groups: &[Group], total: bool) {
        if let Some(candidate) = self.candidate.take() {
            // The header repeated the open table's: its first row either has a key the open
            // table lacks (the next month: same table) or repeats one (a table of its own).
            let key = groups.first().map(|group| group.text.as_str());
            let table = self
                .table
                .as_mut()
                .expect("a candidate follows an open table");
            let continues = total
                || key.is_some_and(|key| {
                    !table
                        .rows
                        .iter()
                        .any(|row| row.cells.iter().any(|cell| cell == key))
                });
            if continues {
                table.follow(&candidate.columns);
            } else {
                self.close_table();
                self.table = Some(candidate);
            }
        }
        match self.table.as_mut() {
            Some(table) if !table.loose => {
                if total {
                    table.attach_trailing();
                    let cells = table.align(groups);
                    table.total = Some(RowBuilder {
                        cells,
                        details: Vec::new(),
                    });
                    self.close_table();
                } else {
                    table.push_row(groups);
                }
            }
            _ => self.loose(groups),
        }
    }

    fn continuation(&mut self, groups: &[Group]) {
        if let Some(candidate) = self.candidate.take() {
            if let Some(table) = self.table.as_mut() {
                table.follow(&candidate.columns);
            }
        }
        match self.table.as_mut() {
            Some(table) if !table.loose && !table.rows.is_empty() => {
                let extra = align_by_x(&table.columns, groups);
                let row = table.rows.last_mut().expect("non-empty");
                for (cell, more) in row.cells.iter_mut().zip(extra) {
                    if more.is_empty() {
                        continue;
                    }
                    let wrapped_number = is_digits(cell) && is_digits(&more);
                    if !cell.is_empty() && !wrapped_number {
                        cell.push(' ');
                    }
                    cell.push_str(&more);
                }
            }
            _ => self.loose(groups),
        }
    }

    fn loose(&mut self, groups: &[Group]) {
        self.resolve_candidate();
        if !self.table.as_ref().is_some_and(|table| table.loose) {
            self.close_table();
            // Cells with amounts under the first column of the section's last table, printed
            // after some fields, are one more row of it.
            if self.add_to_last_table(groups) {
                return;
            }
            let mut table = TableBuilder::new(Vec::new(), None);
            table.loose = true;
            self.table = Some(table);
        }
        self.loose_rows += 1;
        let table = self.table.as_mut().expect("opened");
        let cells = groups.iter().map(|group| group.text.clone()).collect();
        table.rows.push(RowBuilder {
            cells,
            details: Vec::new(),
        });
    }

    fn add_to_last_table(&mut self, groups: &[Group]) -> bool {
        let Some(last) = self.last.as_ref() else {
            return false;
        };
        if groups.len() < 2
            || groups.len() > last.columns.len()
            || !has_value(groups)
            || (groups[0].x0 - last.row_x).abs() > ROW_TOLERANCE
        {
            return false;
        }
        let cells = if groups.len() == last.columns.len() {
            groups.iter().map(|group| group.text.clone()).collect()
        } else {
            align_by_x(&last.columns, groups)
        };
        let (depth, index) = (last.depth, last.index);
        // The table's section may have been closed since (a field at the first label column
        // closes a detail block): it is then the last child of the section that is open.
        let open_depth = self.stack.len();
        let section = if open_depth >= depth {
            &mut self.stack[depth - 1].1
        } else {
            let Some((_, open)) = self.stack.last_mut() else {
                return false;
            };
            let mut section = open;
            for _ in 0..depth - open_depth {
                let Some(child) = section.sections.last_mut() else {
                    return false;
                };
                section = child;
            }
            section
        };
        let Some(table) = section.tables.get_mut(index) else {
            return false;
        };
        table.rows.push(TableRow {
            cells,
            details: Vec::new(),
        });
        true
    }

    fn finish(mut self) -> (Vec<Section>, usize) {
        self.resolve_candidate();
        self.close_table();
        self.pop_to(0);
        (self.done, self.loose_rows)
    }
}

fn assemble(events: Vec<Event>, base_x: f64) -> (Vec<Section>, usize) {
    let mut tree = Tree::new();
    for event in events {
        match event {
            Event::Heading { level, text } => tree.heading(level, text),
            Event::Header {
                columns,
                caption,
                page_top,
            } => tree.header(columns, caption, page_top),
            Event::Row(groups) => tree.row(&groups, false),
            Event::Total(groups) => tree.row(&groups, true),
            Event::Continuation(groups) => tree.continuation(&groups),
            Event::Field { x0, label, value } => tree.field(x0, base_x, label, value),
            Event::Loose(groups) => tree.loose(&groups),
        }
    }
    tree.finish()
}

// ---------------------------------------------------------------------------------------------
// History tables
// ---------------------------------------------------------------------------------------------

/// The 12-month history: `MES`, one amount column, `ESTATUS`, `N° DE OPERACIÓN`, `FECHA`. Any
/// cell that does not parse keeps the table generic instead.
fn history_of(table: &Table) -> Option<History> {
    let folded: Vec<String> = table.columns.iter().map(|name| fold_str(name)).collect();
    let find = |word: &str| folded.iter().position(|name| name.contains(word));
    let month = folded.iter().position(|name| name == "mes")?;
    let status = find("estatus")?;
    let operation = find("operacion")?;
    let filed = find("fecha")?;
    let mut others = (0..folded.len()).filter(|i| ![month, status, operation, filed].contains(i));
    let amount = others.next()?;
    if others.next().is_some() || month != 0 {
        return None;
    }
    fn cell(row: &TableRow, index: usize) -> &str {
        row.cells.get(index).map_or("", String::as_str)
    }
    let rows = table
        .rows
        .iter()
        .map(|row| {
            let amount_text = cell(row, amount);
            let operation_text = cell(row, operation);
            let filed_text = cell(row, filed);
            Some(HistoryRow {
                month: is_month(cell(row, month)).then(|| cell(row, month).to_owned())?,
                amount_cents: match amount_text {
                    "" => None,
                    text => Some(parse_money(text)?),
                },
                status: cell(row, status).to_owned(),
                operation_number: match operation_text {
                    "" => None,
                    text => Some(is_digits(text).then(|| text.to_owned())?),
                },
                filed_on: match filed_text {
                    "" => None,
                    text => Some(parse_date(text)?),
                },
                details: row.details.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    // The legacy renderer prints the total as label and value at the form's columns, not the
    // table's: then the only amount of the row is the total.
    let total_cents = match &table.total {
        None => None,
        Some(total) => match cell(total, amount) {
            "" => None,
            text => match parse_money(text) {
                Some(cents) => Some(cents),
                None => {
                    let mut amounts = total.cells.iter().filter_map(|cell| parse_money(cell));
                    let only = amounts.next()?;
                    amounts.next().is_none().then_some(only)
                }
            },
        },
    };
    Some(History {
        caption: table.caption.clone(),
        concept: table.columns[amount].clone(),
        rows,
        total_cents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::lines_from_fixture;

    const STYLE: Style = Style { subsections: false };

    fn read(fixture: &str) -> (Vec<Section>, Vec<String>) {
        let lines = lines_from_fixture(fixture);
        let refs: Vec<&Line> = lines.iter().collect();
        let mut warnings = Vec::new();
        let sections = read_sections(&refs, &STYLE, &mut warnings);
        (sections, warnings)
    }

    #[test]
    fn splits_headings_fields_and_amounts() {
        let (sections, warnings) = read(
            "1 100 8 | 196:DETERMINACIÓN\n\
             1 120 6 | 44:INGRESOS DEL PERIODO | 339:1,000\n\
             1 134 6 | 44:ISR RETENIDO DE | 339:(5)\n\
             1 141 6 | 44:ACUERDO A LOS REGISTROS\n\
             1 160 6 | 44:NÚMERO DE TRABAJADORES | 339:3\n\
             1 180 6 | 44:¿TIENES ESTÍMULOS? | 182:NO",
        );
        assert!(warnings.is_empty());
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].heading, "DETERMINACIÓN");
        let fields = &sections[0].fields;
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[0].amount_cents, Some(100_000));
        assert_eq!(fields[1].label, "ISR RETENIDO DE ACUERDO A LOS REGISTROS");
        assert_eq!(fields[1].amount_cents, Some(-500));
        assert_eq!(fields[2].amount_cents, None, "a count is not money");
        assert_eq!(fields[3].value, "NO");
        assert_eq!(fields[3].amount_cents, None);
    }

    #[test]
    fn a_label_without_a_value_is_a_field_with_an_empty_value() {
        let (sections, _) = read(
            "1 100 8 | 196:DETALLE\n\
             1 120 6 | 44:PARTE ACTUALIZADA\n\
             1 144 6 | 44:RECARGOS | 339:66",
        );
        assert_eq!(sections[0].fields[0].value, "");
        assert_eq!(sections[0].fields[1].amount_cents, Some(6_600));
    }

    #[test]
    fn rebuilds_a_history_with_wrapped_cells_and_per_month_details() {
        let (sections, warnings) = read(
            "1 100 8 | 272:DETERMINACIÓN\n\
             1 120 7 | 104:PAGOS ANTERIORES\n\
             1 140 6 | 50:MES | 155:IMPUESTO A CARGO | 260:ESTATUS | 366:N° DE OPERACIÓN DE | 471:FECHA DE PRESENTACIÓN DE\n\
             1 147 6 | 366:DECLARACIÓN | 471:LA DECLARACIÓN\n\
             1 164 6 | 51:ENERO | 243:0 | 261:PRESENTADA-PAGO EN CERO | 366:250860447414 | 471:27/02/2025\n\
             1 186 6 | 54:A CARGO | 359:0\n\
             1 210 6 | 50:MES | 155:IMPUESTO A CARGO | 260:ESTATUS | 366:N° DE OPERACIÓN DE | 471:FECHA DE PRESENTACIÓN DE\n\
             1 217 6 | 366:DECLARACIÓN | 471:LA DECLARACIÓN\n\
             1 234 6 | 51:FEBRERO | 231:2,834 | 261:PRESENTADA | 366:2509990001 | 471:24/03/2025\n\
             1 241 6 | 261:PAGADA | 366:11\n\
             1 258 6 | 54:RECARGOS | 356:42\n\
             2 213 8 | 272:DETERMINACIÓN\n\
             2 228 6 | 89:MES | 171:IMPUESTO A CARGO | 292:ESTATUS | 379:N° DE OPERACIÓN DE | 472:FECHA DE PRESENTACIÓN DE\n\
             2 235 6 | 389:DECLARACIÓN | 490:LA DECLARACIÓN\n\
             2 252 6 | 89:Total | 193:2,834\n\
             2 280 6 | 44:TOTAL DE ISR RETENIDO | 339:0",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            sections.len(),
            1,
            "the repeated page heading is one section"
        );
        let section = &sections[0];
        assert_eq!(section.fields.len(), 1);
        let group = &section.sections[0];
        assert_eq!(group.heading, "PAGOS ANTERIORES");
        assert!(group.tables.is_empty());
        assert_eq!(
            group.histories.len(),
            1,
            "one table across the repeated headers"
        );
        let history = &group.histories[0];
        assert_eq!(history.concept, "IMPUESTO A CARGO");
        assert_eq!(history.total_cents, Some(283_400));
        assert_eq!(history.rows.len(), 2);
        assert_eq!(history.rows[0].month, "ENERO");
        assert_eq!(history.rows[0].amount_cents, Some(0));
        assert_eq!(history.rows[0].status, "PRESENTADA-PAGO EN CERO");
        assert_eq!(history.rows[0].details[0].label, "A CARGO");
        assert_eq!(history.rows[1].status, "PRESENTADA PAGADA");
        assert_eq!(
            history.rows[1].operation_number.as_deref(),
            Some("250999000111"),
            "a number wrapped onto two lines is one token"
        );
        assert_eq!(history.rows[1].details[0].amount_cents, Some(4_200));
    }

    #[test]
    fn names_the_columns_of_a_count_table_and_keeps_its_caption_and_total() {
        let (sections, warnings) = read(
            "1 100 8 | 279:IVA A CARGO\n\
             1 120 6 | 54:SUMA DE FACTURAS EMITIDAS DE TIPO INGRESO DEL MES\n\
             1 140 6 | 50:MES | 116:NÚMERO DE | 182:NÚMERO DE | 247:SUBTOTAL | 444:IMPUESTOS\n\
             1 147 6 | 116:FACTURAS | 182:FACTURAS | 444:TRASLADADOS\n\
             1 153 6 | 116:CANCELADAS | 182:VIGENTES | 444:BASE IVA 16%\n\
             1 170 6 | 51:OCTUBRE | 164:1 | 229:2 | 277:1,000\n\
             1 188 6 | 69:Total | 140:1 | 206:2 | 262:1,000 | 470:0\n\
             1 220 6 | 54:BASE IVA 16% | 359:0",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let table = &sections[0].tables[0];
        assert_eq!(
            table.caption.as_deref(),
            Some("SUMA DE FACTURAS EMITIDAS DE TIPO INGRESO DEL MES")
        );
        assert_eq!(
            table.columns,
            [
                "MES",
                "NÚMERO DE FACTURAS CANCELADAS",
                "NÚMERO DE FACTURAS VIGENTES",
                "SUBTOTAL",
                "IMPUESTOS TRASLADADOS BASE IVA 16%"
            ]
        );
        assert_eq!(table.rows[0].cells, ["OCTUBRE", "1", "2", "1,000", ""]);
        assert_eq!(
            table.total.as_ref().unwrap().cells,
            ["Total", "1", "2", "1,000", "0"]
        );
        assert_eq!(
            sections[0].fields.len(),
            1,
            "a field after the total is not a detail of it"
        );
    }

    #[test]
    fn row_labels_without_a_header_cell_get_an_unnamed_column() {
        let lines = lines_from_fixture(
            "1 100 8 | 241:VALOR DE ACTOS\n\
             1 120 6 | 151:VALOR TOTAL | 255:DEVOLUCIONES | 359:VALOR NETO\n\
             1 130 6 | 151:PAGADAS | 255:DESCUENTOS\n\
             1 150 6 | 46:ACTOS O ACTIVIDADES | 246:0 | 350:0 | 455:7\n\
             1 160 6 | 46:PAGADOS EN LA REGIÓN\n\
             1 180 6 | 46:TOTAL DEL IMPUESTO | 455:49,123",
        );
        let refs: Vec<&Line> = lines.iter().collect();
        let style = Style { subsections: false };
        let mut warnings = Vec::new();
        let sections = read_sections(&refs, &style, &mut warnings);
        let table = &sections[0].tables[0];
        assert_eq!(table.columns[0], "");
        assert_eq!(table.rows.len(), 2);
        assert_eq!(
            table.rows[0].cells[0],
            "ACTOS O ACTIVIDADES PAGADOS EN LA REGIÓN"
        );
        assert_eq!(
            table.rows[1].cells,
            ["TOTAL DEL IMPUESTO", "", "", "49,123"]
        );
    }

    #[test]
    fn cells_that_fit_nothing_are_kept_and_warned() {
        let (sections, warnings) = read(
            "1 100 8 | 196:DETERMINACIÓN\n\
             1 120 6 | 44:1,000 | 200:2,000 | 300:3,000",
        );
        assert_eq!(sections[0].tables[0].columns.len(), 0);
        assert_eq!(sections[0].tables[0].rows[0].cells.len(), 3);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("structure:"));
    }

    #[test]
    fn a_table_that_does_not_parse_as_history_stays_generic() {
        let (sections, _) = read(
            "1 100 8 | 196:DETERMINACIÓN\n\
             1 140 6 | 50:MES | 155:IMPORTE | 260:ESTATUS | 366:N° DE OPERACIÓN | 471:FECHA\n\
             1 164 6 | 51:ENERO | 243:abc | 261:PRESENTADA | 366:250860447414 | 471:27/02/2025",
        );
        assert!(sections[0].histories.is_empty());
        assert_eq!(sections[0].tables[0].rows.len(), 1);
    }

    #[test]
    fn annual_subsections_nest_between_the_page_heading_and_the_detail_blocks() {
        let lines = lines_from_fixture(
            "1 100 8 | 161:ACTIVIDAD EMPRESARIAL\n\
             1 120 7 | 254:DEDUCCIONES AUTORIZADAS\n\
             1 140 7 | 104:Desglose de deducciones\n\
             1 160 6 | 54:TOTAL | 359:5\n\
             1 180 6 | 44:OTRAS DEDUCCIONES | 359:7\n\
             2 100 8 | 161:ACTIVIDAD EMPRESARIAL\n\
             2 120 7 | 254:DEDUCCIONES AUTORIZADAS\n\
             2 140 6 | 44:TOTAL DE DEDUCCIONES | 359:9",
        );
        let refs: Vec<&Line> = lines.iter().collect();
        let style = Style { subsections: true };
        let mut warnings = Vec::new();
        let sections = read_sections(&refs, &style, &mut warnings);
        assert_eq!(sections.len(), 1);
        let sub = &sections[0].sections;
        assert_eq!(
            sub.len(),
            1,
            "the repeated level-2 heading is not a new part"
        );
        assert_eq!(sub[0].heading, "DEDUCCIONES AUTORIZADAS");
        assert_eq!(sub[0].sections[0].heading, "Desglose de deducciones");
        assert_eq!(sub[0].sections[0].fields.len(), 1);
        assert_eq!(
            sub[0]
                .fields
                .iter()
                .map(|f| f.label.as_str())
                .collect::<Vec<_>>(),
            ["OTRAS DEDUCCIONES", "TOTAL DE DEDUCCIONES"],
            "a field at the first label column closes the detail block"
        );
    }

    #[test]
    fn a_row_printed_after_some_fields_joins_the_table_above() {
        let (sections, warnings) = read(
            "1 100 8 | 218:DETERMINACIÓN\n\
             1 120 7 | 114:NÓMINA NO DEDUCIBLE\n\
             1 140 6 | 228:Exenta | 357:Gravada | 493:Total\n\
             1 160 6 | 44:VIÁTICOS | 295:0 | 427:0 | 558:0\n\
             1 180 6 | 44:OTROS | 295:1 | 427:2 | 558:3\n\
             1 190 6 | 44:TOTAL | 339:7\n\
             1 200 6 | 44:SELECCIONA | 182:SELECCIONA\n\
             1 224 6 | 44:NÓMINA POR SUELDOS Y SALARIOS NO | 295:4 | 427:5 | 558:6\n\
             1 231 6 | 44:DEDUCIBLE",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let table = &sections[0].sections[0].tables[0];
        assert_eq!(table.rows.len(), 3);
        assert_eq!(
            table.rows[2].cells,
            ["NÓMINA POR SUELDOS Y SALARIOS NO DEDUCIBLE", "4", "5", "6"]
        );
    }
}
