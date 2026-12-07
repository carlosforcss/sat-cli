//! Positioned text of a PDF: the glyphs `pdf-extract` reports, grouped into visual lines that keep
//! the horizontal extent of every character, so tables can be rebuilt by column.

use super::open::{with_document, PdfError};
use pdf_extract::{MediaBox, OutputDev, OutputError, Transform};

/// One character and its horizontal extent, in points from the left edge of the page.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Glyph {
    pub c: char,
    pub x0: f64,
    pub x1: f64,
}

/// Characters sharing a baseline, left to right, with exactly one space between words and none
/// at either end.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub page: u32,
    /// Baseline, in points from the top of the page.
    pub y: f64,
    /// Largest font size on the line, in points.
    pub size: f64,
    pub glyphs: Vec<Glyph>,
}

/// A run of non-space glyphs of a [`Line`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Word {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
}

impl Word {
    pub fn center(&self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }
}

impl Line {
    pub fn text(&self) -> String {
        self.glyphs.iter().map(|glyph| glyph.c).collect()
    }

    pub fn words(&self) -> Vec<Word> {
        words_in(&self.glyphs)
    }
}

/// Words of a slice of a line's glyphs.
pub(crate) fn words_in(glyphs: &[Glyph]) -> Vec<Word> {
    glyphs
        .split(|glyph| glyph.c == ' ')
        .filter_map(|run| {
            Some(Word {
                text: run.iter().map(|glyph| glyph.c).collect(),
                x0: run.first()?.x0,
                x1: run.last()?.x1,
            })
        })
        .collect()
}

/// Reads the text layer of a PDF as positioned lines, ordered by page and then top to bottom.
pub(crate) fn lines_from_pdf(pdf: &[u8]) -> Result<Vec<Line>, PdfError> {
    let glyphs = with_document(pdf, |document| {
        let mut collector = Collector::default();
        pdf_extract::output_doc(document, &mut collector)?;
        Ok(collector.glyphs)
    })?;
    Ok(group_lines(glyphs))
}

/// A glyph as drawn: `text` is what the font decodes it to (usually one character).
#[derive(Debug, Clone)]
struct RawGlyph {
    page: u32,
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
    text: String,
}

#[derive(Default)]
struct Collector {
    page: u32,
    page_height: f64,
    glyphs: Vec<RawGlyph>,
}

impl OutputDev for Collector {
    fn begin_page(
        &mut self,
        page_num: u32,
        media_box: &MediaBox,
        _art_box: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.page = page_num;
        self.page_height = media_box.ury - media_box.lly;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    /// Same geometry as `pdf_extract::PlainTextOutput`: the text rendering matrix gives the
    /// origin, and the font size scaled by the matrix gives the advance.
    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        let scaled_x = font_size * (trm.m11 + trm.m21);
        let scaled_y = font_size * (trm.m12 + trm.m22);
        let size = (scaled_x * scaled_y).abs().sqrt();
        let x0 = trm.m31;
        self.glyphs.push(RawGlyph {
            page: self.page,
            x0,
            x1: x0 + width * size,
            y: self.page_height - trm.m32,
            size,
            text: text.to_owned(),
        });
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// Glyphs whose baselines differ by less than this fraction of the font size share a line.
const SAME_LINE: f64 = 0.3;
/// A horizontal gap wider than this fraction of the font size separates words (as in
/// `pdf_extract::PlainTextOutput`).
const WORD_GAP: f64 = 0.1;

fn group_lines(mut glyphs: Vec<RawGlyph>) -> Vec<Line> {
    glyphs.sort_by(|a, b| {
        a.page
            .cmp(&b.page)
            .then(a.y.total_cmp(&b.y))
            .then(a.x0.total_cmp(&b.x0))
    });
    let mut groups: Vec<Vec<RawGlyph>> = Vec::new();
    for glyph in glyphs {
        match groups.last_mut() {
            Some(group)
                if group[0].page == glyph.page
                    && glyph.y - group[0].y <= SAME_LINE * group[0].size.max(glyph.size) =>
            {
                group.push(glyph);
            }
            _ => groups.push(vec![glyph]),
        }
    }
    groups.into_iter().filter_map(line_from_group).collect()
}

fn line_from_group(mut group: Vec<RawGlyph>) -> Option<Line> {
    group.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let size = group.iter().map(|glyph| glyph.size).fold(0.0, f64::max);
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut pending_space = false;
    for raw in &group {
        let characters: Vec<char> = raw.text.chars().flat_map(expand_ligature).collect();
        if characters.iter().all(|c| c.is_whitespace()) {
            pending_space = true;
            continue;
        }
        if let Some(last) = glyphs.last() {
            if pending_space || raw.x0 - last.x1 > WORD_GAP * raw.size {
                glyphs.push(Glyph {
                    c: ' ',
                    x0: last.x1,
                    x1: raw.x0.max(last.x1),
                });
            }
        }
        pending_space = false;
        // Ligatures decode to several characters; share the glyph's advance between them.
        let step = (raw.x1 - raw.x0) / characters.len() as f64;
        for (index, c) in characters.into_iter().enumerate() {
            let x0 = raw.x0 + step * index as f64;
            glyphs.push(Glyph {
                c: if c.is_whitespace() { ' ' } else { c },
                x0,
                x1: x0 + step,
            });
        }
    }
    (!glyphs.is_empty()).then(|| Line {
        page: group[0].page,
        y: group[0].y,
        size,
        glyphs,
    })
}

/// The letters a typographic ligature stands for (`ﬁ` is `fi`); other characters as they are.
///
/// SAT PDFs set words such as "Modificación" and "fiscal" with ligature glyphs, which fonts decode
/// to a single Unicode ligature character that would never match the plain spelling.
fn expand_ligature(c: char) -> impl Iterator<Item = char> {
    let letters = match c {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        _ => "",
    };
    let single = (letters.is_empty()).then_some(c);
    letters.chars().chain(single)
}

/// Builds lines from a compact positioned-text fixture, through the same grouping as real PDFs.
///
/// One line per row: `<page> <y> <size> | <x>:<text> | <x>:<text> ...`. Every character
/// (spaces included) is `size / 2` points wide. Blank rows and rows starting with `#` are
/// ignored.
#[cfg(test)]
pub(crate) fn lines_from_fixture(fixture: &str) -> Vec<Line> {
    let mut glyphs = Vec::new();
    for row in fixture.lines().map(str::trim) {
        if row.is_empty() || row.starts_with('#') {
            continue;
        }
        let mut parts = row.split(" | ");
        let position: Vec<f64> = parts
            .next()
            .unwrap()
            .split_whitespace()
            .map(|number| number.parse().unwrap())
            .collect();
        let (page, y, size) = (position[0] as u32, position[1], position[2]);
        for item in parts {
            let (x, text) = item.split_once(':').unwrap();
            let mut x: f64 = x.parse().unwrap();
            for c in text.chars() {
                glyphs.push(RawGlyph {
                    page,
                    x0: x,
                    x1: x + size / 2.0,
                    y,
                    size,
                    text: c.to_string(),
                });
                x += size / 2.0;
            }
        }
    }
    group_lines(glyphs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_glyphs_into_lines_and_words() {
        let lines = lines_from_fixture(
            "2 100.2 8 | 38:1 | 82:Cría de  ganado | 372:100\n2 100 8 | 449:01/10/2022\n1 50 10 | 40:Título",
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].page, 1);
        assert_eq!(lines[1].text(), "1 Cría de ganado 100 01/10/2022");
        let words = lines[1].words();
        assert_eq!(words.len(), 6);
        assert_eq!(words[1].text, "Cría");
        assert_eq!(words[1].x0, 82.0);
        assert_eq!(words[5].x0, 449.0);
    }

    #[test]
    fn expands_typographic_ligatures() {
        let lines = lines_from_fixture(
            "1 50 8 | 40:Modi\u{FB01}caci\u{FB02}\u{FB03}n \u{FB00} \u{FB01}scal",
        );
        assert_eq!(lines[0].text(), "Modificaciflffin ff fiscal");
    }

    #[test]
    fn non_pdf_bytes_are_an_error_not_a_panic() {
        assert!(matches!(
            lines_from_pdf(b"this is not a pdf"),
            Err(PdfError::Unreadable(_))
        ));
    }
}
