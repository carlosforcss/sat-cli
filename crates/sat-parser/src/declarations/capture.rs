//! The `SECCIÓN LÍNEA DE CAPTURA` block and the `Sello digital`, shared by acuses, payments and
//! payment forms.
//!
//! The capture-line block is rebuilt from the lines after its heading across pages: SAT prints
//! its label on up to three lines, the value between them, and in current payments the value
//! on one page and `Vigente hasta` on the next.

use super::doc::Doc;
use super::form::{parse_date, parse_money};
use super::model::CaptureLine;
use crate::pdf::{fold_str, Line};

/// Seal text starts right of the `Sello digital :` label, which ends before this x.
const SEAL_MIN_X: f64 = 84.0;

/// Characters in a capture line.
const CAPTURE_LINE_LEN: usize = 20;

fn folded(line: &Line) -> String {
    fold_str(&line.text())
}

fn is_base64(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
}

/// A line of the digital seal: base64 words only, printed right of the label column, long
/// enough or with a base64 punctuation character, so a short alphanumeric value (a bank
/// operation number, a capture line) is not taken for one.
pub(super) fn is_seal_chunk(line: &Line) -> bool {
    let words = line.words();
    words.first().is_some_and(|word| word.x0 >= SEAL_MIN_X)
        && words.iter().all(|word| is_base64(&word.text))
        && words
            .iter()
            .any(|word| word.text.len() >= 40 || word.text.contains(['+', '/', '=']))
}

/// Whether the line is the `Sello digital :` label (possibly with seal text after it).
pub(super) fn is_seal_label(line: &Line) -> bool {
    folded(line).starts_with("sello digital")
}

/// The base64 digital seal of the document, as one string, or `None` when there is none.
///
/// The label sits in the middle of the seal's lines, so the seal is every seal line within a
/// few lines of the label on its page. Every page repeats the same seal; the first is read.
pub(super) fn read_seal(doc: &Doc) -> Option<String> {
    let label = doc.body.iter().find(|line| is_seal_label(line))?;
    let mut seal = String::new();
    for line in doc.body_of_page(label.page) {
        if (line.y - label.y).abs() > 40.0 {
            continue;
        }
        let words = line.words();
        let text_words: Vec<_> = if is_seal_label(line) {
            // The label can share a line with a chunk of the seal it sits in the middle of.
            words
                .iter()
                .filter(|word| word.x0 >= SEAL_MIN_X && is_base64(&word.text))
                .collect()
        } else if words.first().is_some_and(|word| word.x0 >= SEAL_MIN_X)
            && words.iter().all(|word| is_base64(&word.text))
        {
            words.iter().collect()
        } else {
            continue;
        };
        for word in text_words {
            seal.push_str(&word.text);
        }
    }
    (!seal.is_empty()).then_some(seal)
}

/// First run of words of `words` that spells a capture line: five groups of four characters or a
/// single word of twenty, uppercase letters and digits with at least one digit.
fn capture_value(words: &[String]) -> Option<String> {
    let valid = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    for (start, word) in words.iter().enumerate() {
        if word.len() == CAPTURE_LINE_LEN && valid(word) && word.chars().any(|c| c.is_ascii_digit())
        {
            return Some(word.clone());
        }
        let mut value = String::new();
        for word in &words[start..] {
            if word.len() != 4 || !valid(word) {
                break;
            }
            value.push_str(word);
            if value.len() == CAPTURE_LINE_LEN {
                if value.chars().any(|c| c.is_ascii_digit()) {
                    return Some(value);
                }
                break;
            }
        }
    }
    None
}

/// Lines after the `SECCIÓN LÍNEA DE CAPTURA` heading, up to the next section.
fn region<'a>(doc: &'a Doc) -> Option<Vec<&'a Line>> {
    let start = doc
        .body
        .iter()
        .position(|line| folded(line).contains("seccion linea de captura"))?;
    Some(
        doc.body[start + 1..]
            .iter()
            .copied()
            .take_while(|line| {
                let text = folded(line);
                !text.starts_with("informacion del pago recibido")
                    && !text.starts_with("si deseas efectuar el pago")
            })
            .filter(|line| !is_seal_chunk(line) && !is_seal_label(line))
            .collect(),
    )
}

/// Reads the capture-line block, if the document has one.
pub(super) fn read_capture_line(doc: &Doc, warnings: &mut Vec<String>) -> Option<CaptureLine> {
    let region = region(doc)?;
    let words: Vec<String> = region
        .iter()
        .flat_map(|line| line.words().into_iter().map(|word| word.text))
        .collect();
    let Some(value) = capture_value(&words) else {
        warnings.push("capture-line: the section has no 20-character line".to_owned());
        return None;
    };
    let total_to_pay = words
        .iter()
        .filter(|word| word.starts_with('$'))
        .find_map(|word| parse_money(word));
    let valid_until = words.windows(3).find_map(|window| {
        let is_label = fold_str(&window[0]) == "vigente" && fold_str(&window[1]) == "hasta:";
        is_label.then(|| parse_date(&window[2])).flatten()
    });
    if total_to_pay.is_none() {
        warnings.push("capture-line: the section has no total to pay".to_owned());
    }
    if valid_until.is_none() {
        warnings.push("capture-line: the section has no validity date".to_owned());
    }
    Some(CaptureLine {
        value,
        total_to_pay,
        valid_until,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn capture_values_are_five_groups_or_one_word() {
        assert_eq!(
            capture_value(&words("Línea de 0425 3OUG 4500 4627 1220 Importe total")).as_deref(),
            Some("04253OUG450046271220")
        );
        assert_eq!(
            capture_value(&words("Captura: 04250HCT985646209238 a pagar:")).as_deref(),
            Some("04250HCT985646209238")
        );
        assert_eq!(
            capture_value(&words("para tal efecto la línea de captura")),
            None
        );
        assert_eq!(capture_value(&words("0425 3OUG 4500")), None);
    }
}
