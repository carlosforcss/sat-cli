//! The `Concepto de pago N` blocks of acuses and payment records.
//!
//! Each block is a header line (`Concepto de pago 1:`), the concept name printed to its right
//! (legacy layouts centre it vertically, so it can sit a few points above or below, and a
//! legacy complementaria adds a parenthesised note), and `label: amount` lines.

use super::capture::{is_seal_chunk, is_seal_label};
use super::doc::Doc;
use super::form::parse_money;
use super::model::{Field, PaymentConcept};
use crate::pdf::{fold_str, Line};

/// Name text starts right of the label column.
const NAME_MIN_X: f64 = 140.0;
/// A name piece belongs to the concept header at most this many points away.
const NAME_MAX_DISTANCE: f64 = 12.0;
/// Amount lines start in the label column.
const LABEL_MAX_X: f64 = 100.0;

fn folded(line: &Line) -> String {
    fold_str(&line.text())
}

/// The number and the rest of the line of a `Concepto de pago N:` header.
fn concept_header(line: &Line) -> Option<(u32, String)> {
    let text = line.text();
    let folded = fold_str(&text);
    let rest = folded.strip_prefix("concepto de pago ")?;
    let (number, _) = rest.split_once(':')?;
    let index = number.trim().parse().ok()?;
    let after: String = text
        .chars()
        .skip(folded.chars().position(|c| c == ':')? + 1)
        .collect::<String>()
        .trim()
        .to_owned();
    Some((index, after))
}

/// A `label: amount` line in the label column.
fn amount_line(line: &Line) -> Option<(String, i64)> {
    if line.glyphs.first()?.x0 >= LABEL_MAX_X {
        return None;
    }
    let text = line.text();
    let (label, value) = text.split_once(':')?;
    let label = label.trim();
    if label.is_empty() || label.split_whitespace().count() > 8 {
        return None;
    }
    Some((label.to_owned(), parse_money(value.trim())?))
}

/// Splits a trailing parenthesised `(Complementaria de …)` off a concept name.
fn split_note(text: &str) -> (String, Option<String>) {
    let folded = fold_str(text);
    match folded.find("(complementaria") {
        Some(byte_at) => {
            let at = folded[..byte_at].chars().count();
            let name: String = text.chars().take(at).collect();
            let note: String = text.chars().skip(at).collect();
            let note = note
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .trim();
            (name.trim().to_owned(), Some(note.to_owned()))
        }
        None => (text.trim().to_owned(), None),
    }
}

struct Block<'a> {
    index: u32,
    header: &'a Line,
    /// `(page, y, text)` of every line that names the concept.
    name_pieces: Vec<(u32, f64, String)>,
    amounts: Vec<(String, i64)>,
}

/// Reads every concept block, in print order.
pub(super) fn read_concepts(doc: &Doc, warnings: &mut Vec<String>) -> Vec<PaymentConcept> {
    let lines: Vec<&Line> = doc
        .body
        .iter()
        .copied()
        .skip_while(|line| {
            let text = folded(line);
            !(text.starts_with("impuestos que declara") || concept_header(line).is_some())
        })
        .take_while(|line| {
            let text = folded(line);
            !(text.contains("seccion linea de captura")
                || text.starts_with("ingresos que declara")
                || text.starts_with("informacion del pago recibido")
                || text.starts_with("si deseas efectuar el pago"))
        })
        .filter(|line| !is_seal_chunk(line) && !is_seal_label(line))
        .collect();

    let mut blocks: Vec<Block> = Vec::new();
    for line in &lines {
        if let Some((index, rest)) = concept_header(line) {
            let mut block = Block {
                index,
                header: line,
                name_pieces: Vec::new(),
                amounts: Vec::new(),
            };
            if !rest.is_empty() {
                block.name_pieces.push((line.page, line.y, rest));
            }
            blocks.push(block);
        }
    }
    if blocks.is_empty() {
        return Vec::new();
    }

    let mut current: Option<usize> = None;
    let mut orphan_amounts = false;
    for line in &lines {
        if concept_header(line).is_some() {
            current = blocks.iter().position(|b| std::ptr::eq(b.header, *line));
            continue;
        }
        if let Some(amount) = amount_line(line) {
            match current {
                Some(at) => blocks[at].amounts.push(amount),
                None => orphan_amounts = true,
            }
            continue;
        }
        let Some(first) = line.glyphs.first() else {
            continue;
        };
        if first.x0 < NAME_MIN_X {
            continue;
        }
        let nearest = blocks
            .iter_mut()
            .filter(|b| b.header.page == line.page)
            .map(|b| ((b.header.y - line.y).abs(), b))
            .filter(|(distance, _)| *distance <= NAME_MAX_DISTANCE)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, block)) = nearest {
            block.name_pieces.push((line.page, line.y, line.text()));
        }
    }
    if orphan_amounts {
        warnings.push("concepts: amount lines before the first concept were ignored".to_owned());
    }

    blocks
        .into_iter()
        .map(|mut block| {
            block
                .name_pieces
                .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let text = block
                .name_pieces
                .iter()
                .map(|(_, _, text)| text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let (name, note) = split_note(&text);
            concept_from(block.index, name, note, block.amounts)
        })
        .collect()
}

fn concept_from(
    index: u32,
    name: String,
    note: Option<String>,
    amounts: Vec<(String, i64)>,
) -> PaymentConcept {
    let mut concept = PaymentConcept {
        index,
        name,
        note,
        a_cargo: None,
        parte_actualizada: None,
        recargos: None,
        subsidio_empleo: None,
        a_favor: None,
        cantidad_a_cargo: None,
        cantidad_a_pagar: None,
        extra: Vec::new(),
    };
    for (label, amount) in amounts {
        let slot = match fold_str(&label).as_str() {
            "a cargo" | "impuesto a cargo" => Some(&mut concept.a_cargo),
            "parte actualizada" => Some(&mut concept.parte_actualizada),
            "recargos" => Some(&mut concept.recargos),
            "subsidio para el empleo" => Some(&mut concept.subsidio_empleo),
            "a favor" | "impuesto a favor" => Some(&mut concept.a_favor),
            "cantidad a cargo" => Some(&mut concept.cantidad_a_cargo),
            "cantidad a pagar" => Some(&mut concept.cantidad_a_pagar),
            _ => None,
        };
        match slot {
            Some(slot) if slot.is_none() => *slot = Some(amount),
            _ => concept
                .extra
                .push(Field::new(label, format_centavos(amount))),
        }
    }
    concept
}

/// The amount as SAT prints it: whole pesos with thousands separators, `(n)` when negative.
fn format_centavos(centavos: i64) -> String {
    let pesos = centavos.abs() / 100;
    let cents = centavos.abs() % 100;
    let digits = pesos.to_string();
    let mut grouped = String::new();
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if cents != 0 {
        grouped.push_str(&format!(".{cents:02}"));
    }
    if centavos < 0 {
        format!("({grouped})")
    } else {
        grouped
    }
}

/// Sum of the payable amounts of the concepts, in centavos.
pub(super) fn payable_total(concepts: &[PaymentConcept]) -> i64 {
    concepts.iter().filter_map(|c| c.cantidad_a_pagar).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_amounts_like_sat_prints_them() {
        assert_eq!(format_centavos(391_200), "3,912");
        assert_eq!(format_centavos(-23_000), "(230)");
        assert_eq!(format_centavos(123_456), "1,234.56");
        assert_eq!(format_centavos(0), "0");
    }

    #[test]
    fn splits_the_complementaria_note_from_the_name() {
        let (name, note) = split_note(
            "IMPUESTO AL VALOR AGREGADO (Complementaria de Modificación de Obligaciones)",
        );
        assert_eq!(name, "IMPUESTO AL VALOR AGREGADO");
        assert_eq!(
            note.as_deref(),
            Some("Complementaria de Modificación de Obligaciones")
        );
        assert_eq!(
            split_note("ISR salarios"),
            ("ISR salarios".to_owned(), None)
        );
    }
}
