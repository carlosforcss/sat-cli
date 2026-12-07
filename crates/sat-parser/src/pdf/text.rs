//! Accent- and case-insensitive text helpers for matching labels printed in SAT PDFs.

use super::layout::Glyph;

/// Lowercase without Spanish diacritics, one character per input character so indices match.
pub(crate) fn fold(c: char) -> char {
    match c {
        'á' | 'Á' | 'à' | 'À' | 'ä' | 'Ä' => 'a',
        'é' | 'É' | 'è' | 'È' | 'ë' | 'Ë' => 'e',
        'í' | 'Í' | 'ì' | 'Ì' | 'ï' | 'Ï' => 'i',
        'ó' | 'Ó' | 'ò' | 'Ò' | 'ö' | 'Ö' => 'o',
        'ú' | 'Ú' | 'ù' | 'Ù' | 'ü' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// [`fold`] applied to every character of `text`.
pub(crate) fn fold_str(text: &str) -> String {
    text.chars().map(fold).collect()
}

/// [`fold`] applied to the characters of a slice of glyphs.
pub(crate) fn fold_glyphs(glyphs: &[Glyph]) -> Vec<char> {
    glyphs.iter().map(|glyph| fold(glyph.c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_and_spanish_diacritics_one_character_each() {
        assert_eq!(fold_str("Declaración AÑO Ú"), "declaracion ano u");
        assert_eq!(fold_str("ÁÉÍÓÚ").chars().count(), 5);
    }
}
