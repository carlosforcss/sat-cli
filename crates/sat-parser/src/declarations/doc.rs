//! Splitting the lines of a document into the block repeated at the top of every page and the
//! rest.

use super::detect::Kind;
use super::form::{clusters, page_marker, CLUSTER_GAP};
use super::header::{scan_cluster, Key};
use super::model::{DocumentKind, Family, Layout};
use crate::pdf::{fold_str, Line};

/// The lines of a PDF, with the repeated header block of every page set apart.
pub(super) struct Doc<'a> {
    pub kind: Kind,
    /// Pages that carry text.
    pub pages: u32,
    /// Per page, in page order: the title and header-block lines of that page.
    pub headers: Vec<(u32, Vec<&'a Line>)>,
    /// Every other line, in reading order across pages.
    pub body: Vec<&'a Line>,
    /// Every line.
    pub all: &'a [Line],
}

impl<'a> Doc<'a> {
    pub fn new(lines: &'a [Line], kind: Kind) -> Self {
        let mut headers = Vec::new();
        let mut body = Vec::new();
        let mut pages = 0;
        let mut start = 0;
        while start < lines.len() {
            let page = lines[start].page;
            let end = start
                + lines[start..]
                    .iter()
                    .take_while(|line| line.page == page)
                    .count();
            let page_lines: Vec<&Line> = lines[start..end].iter().collect();
            let first_page = page == lines[0].page;
            let mut header_len = header_len(&page_lines, kind, first_page);
            // Pages without a labeled block (DIOT) repeat only the title, which can wrap onto
            // several lines.
            if !first_page && header_len == 0 {
                header_len = page_lines
                    .iter()
                    .zip(lines)
                    .take_while(|(line, first)| line.text() == first.text())
                    .count();
            }
            headers.push((page, page_lines[..header_len].to_vec()));
            body.extend(
                page_lines[header_len..]
                    .iter()
                    .copied()
                    .filter(|line| !is_footer(line)),
            );
            pages += 1;
            start = end;
        }
        Self {
            kind,
            pages,
            headers,
            body,
            all: lines,
        }
    }

    /// The body lines of one page.
    pub fn body_of_page(&self, page: u32) -> impl Iterator<Item = &'a Line> + '_ {
        self.body.iter().copied().filter(move |l| l.page == page)
    }
}

/// Lines at the top of a page, before the first label, that can be a title.
const TITLE_LINES: usize = 6;

/// How many leading lines of a page are title and header block.
fn header_len(page: &[&Line], kind: Kind, first_page: bool) -> usize {
    if kind.layout == Layout::Legacy
        && kind.document == DocumentKind::Declaration
        && kind.family == Family::Provisional
    {
        return legacy_declaration_header_len(page, first_page);
    }
    let mut seen_rfc = false;
    let mut anchors: Vec<f64> = Vec::new();
    let mut previous_y = 0.0;
    let mut end = 0;
    let mut consumed = 0;
    for cluster in clusters(page, CLUSTER_GAP) {
        let count = cluster.len();
        let found = scan_cluster(&cluster);
        if !found.is_empty() {
            seen_rfc |= found.iter().any(|f| f.key == Key::Rfc);
            anchors.extend(found.iter().map(|f| f.x0));
            previous_y = cluster[count - 1].y;
            consumed += count;
            end = consumed;
            continue;
        }
        if !seen_rfc {
            if cluster.iter().all(|line| is_footer(line)) {
                consumed += count;
                end = consumed;
                continue;
            }
            if consumed < TITLE_LINES {
                consumed += count;
                continue;
            }
            return end;
        }
        let first = cluster[0];
        let first_x = first.glyphs.first().map_or(f64::NAN, |g| g.x0);
        let continues = anchors.iter().any(|x| (first_x - x).abs() <= 3.0)
            && first.y - previous_y <= 2.0 * first.size.max(8.0);
        if !continues {
            return end;
        }
        previous_y = cluster[count - 1].y;
        consumed += count;
        end = consumed;
    }
    end
}

/// A line that is only a `Hoja N de M` or `Declaraciones::Página N de M` page marker.
fn is_footer(line: &Line) -> bool {
    let folded = fold_str(&line.text());
    page_marker(line).is_some()
        && ["hoja ", "pagina ", "declaraciones::pagina"]
            .iter()
            .any(|prefix| folded.starts_with(prefix))
}

/// Legacy declarations have no `RFC:` label: identification and general data run until the first
/// `DETERMINACIÓN` (or, without one, `DETALLE DEL PAGO`) heading, and later pages repeat only
/// the title.
fn legacy_declaration_header_len(page: &[&Line], first_page: bool) -> usize {
    let folded = |line: &Line| fold_str(&line.text());
    if first_page {
        page.iter()
            .position(|line| {
                let folded = folded(line);
                folded.starts_with("determinacion del") || folded.starts_with("detalle del pago")
            })
            .unwrap_or(page.len())
    } else {
        usize::from(
            page.first()
                .is_some_and(|line| folded(line).starts_with("declaracion provisional")),
        )
    }
}
