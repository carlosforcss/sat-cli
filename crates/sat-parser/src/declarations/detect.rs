//! What kind of SAT document a PDF is, from the title lines of its first page.

use super::model::{DocumentKind, Family, Layout};
use crate::pdf::{fold_str, Line};

/// Family, renderer and document type of a PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Kind {
    pub family: Family,
    pub layout: Layout,
    pub document: DocumentKind,
}

/// How many lines at the top of page 1 can belong to the title.
const TITLE_LINES: usize = 6;

/// The folded text of the title lines of page 1, joined with spaces. The title can wrap onto two
/// lines and a subtitle can follow, so the lines before the first label are read together.
fn title(page_one: &[&Line]) -> String {
    let mut title = String::new();
    for line in page_one.iter().take(TITLE_LINES) {
        let folded = fold_str(&line.text());
        if folded.starts_with("rfc") || folded.starts_with("adr:") || folded.contains(':') {
            break;
        }
        if folded.starts_with("datos de identificacion") {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(&folded);
    }
    title
}

/// Detects the kind of document, or `None` when the title is not one SAT is known to print.
pub(super) fn detect(lines: &[Line]) -> Option<Kind> {
    let first_page = lines.first()?.page;
    let page_one: Vec<&Line> = lines.iter().take_while(|l| l.page == first_page).collect();
    let title = title(&page_one);
    let folded_lines: Vec<String> = page_one.iter().map(|line| fold_str(&line.text())).collect();
    let any_line = |needle: &str| folded_lines.iter().any(|line| line.contains(needle));

    let family_of_title = |title: &str| {
        if title.contains("declaracion provisional") {
            Some(Family::Provisional)
        } else if title.contains("declaracion del ejercicio") {
            Some(Family::Annual)
        } else if title.contains("operaciones con terceros") || title.contains("(diot)") {
            Some(Family::Diot)
        } else {
            None
        }
    };

    let (document, family) = if title.contains("acuse de recibo") {
        (DocumentKind::Acknowledgement, family_of_title(&title)?)
    } else if title.contains("informacion registrada de pagos") {
        let family = if any_line("del ejercicio") {
            Family::Annual
        } else {
            Family::Provisional
        };
        (DocumentKind::Payment, family)
    } else if title.contains("formato para pago") {
        (DocumentKind::PaymentForm, Family::Annual)
    } else {
        (DocumentKind::Declaration, family_of_title(&title)?)
    };

    let legacy = match (document, family) {
        (DocumentKind::Declaration, Family::Provisional) => {
            folded_lines
                .iter()
                .any(|line| line.starts_with("datos de identificacion"))
                || any_line("declaraciones::pagina")
        }
        (DocumentKind::Acknowledgement | DocumentKind::Payment, Family::Provisional) => {
            any_line("tipo de periodicidad")
        }
        _ => false,
    };
    Some(Kind {
        family,
        layout: if legacy {
            Layout::Legacy
        } else {
            Layout::Current
        },
        document,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::lines_from_fixture;

    fn kind(fixture: &str) -> Option<Kind> {
        detect(&lines_from_fixture(fixture))
    }

    #[test]
    fn detects_a_current_provisional_acknowledgement() {
        let kind = kind(
            "1 33 8 | 262:ACUSE DE RECIBO\n\
             1 42 8 | 158:DECLARACIÓN PROVISIONAL O DEFINITIVA DE IMPUESTOS FEDERALES\n\
             1 78 8 | 36:RFC: | 181:XAXX010101000\n\
             1 136 8 | 36:Periodicidad: | 181:Mensual",
        )
        .unwrap();
        assert_eq!(kind.document, DocumentKind::Acknowledgement);
        assert_eq!(kind.family, Family::Provisional);
        assert_eq!(kind.layout, Layout::Current);
    }

    #[test]
    fn detects_a_legacy_payment_and_an_annual_payment() {
        let legacy = kind(
            "1 55 8 | 151:INFORMACIÓN REGISTRADA DE PAGOS DE CONTRIBUCIONES FEDERALES\n\
             1 172 8 | 36:Tipo de periodicidad: | 487:Mensual",
        )
        .unwrap();
        assert_eq!(legacy.document, DocumentKind::Payment);
        assert_eq!(legacy.layout, Layout::Legacy);
        let annual = kind(
            "1 36 8 | 156:INFORMACIÓN REGISTRADA DE PAGOS DE CONTRIBUCIONES FEDERALES\n\
             1 73 8 | 36:RFC: | 181:XAXX010101000\n\
             1 135 8 | 36:Período de la declaración: | 181:Del Ejercicio",
        )
        .unwrap();
        assert_eq!(annual.family, Family::Annual);
        assert_eq!(annual.layout, Layout::Current);
    }

    #[test]
    fn detects_a_title_wrapped_onto_two_lines() {
        let kind = kind(
            "1 25 9 | 146:DECLARACIÓN INFORMATIVA DE OPERACIONES\n\
             1 34 9 | 200:CON TERCEROS (DIOT)\n\
             1 79 6 | 45:RFC: | 177:XAXX010101000",
        )
        .unwrap();
        assert_eq!(kind.document, DocumentKind::Declaration);
        assert_eq!(kind.family, Family::Diot);
    }

    #[test]
    fn detects_legacy_and_annual_declarations_and_payment_forms() {
        let legacy = kind(
            "1 43 8 | 151:DECLARACIÓN PROVISIONAL O DEFINITIVA DE IMPUESTOS FEDERALES\n\
             1 81 8 | 247:DATOS DE IDENTIFICACIÓN",
        )
        .unwrap();
        assert_eq!(legacy.layout, Layout::Legacy);
        let annual = kind(
            "1 37 8 | 189:DECLARACIÓN DEL EJERCICIO DE IMPUESTOS FEDERALES\n\
             1 78 8 | 43:RFC: | 189:XAXX010101000",
        )
        .unwrap();
        assert_eq!(annual.family, Family::Annual);
        let form = kind(
            "1 37 7 | 198:FORMATO PARA PAGO DE CONTRIBUCIONES FEDERALES\n\
             1 91 8 | 36:ADR: | 109:Ciudad",
        )
        .unwrap();
        assert_eq!(form.document, DocumentKind::PaymentForm);
    }

    #[test]
    fn an_unknown_title_is_not_detected() {
        assert!(kind("1 33 8 | 262:CONSTANCIA DE SITUACIÓN FISCAL").is_none());
        assert!(kind("1 33 8 | 262:ACUSE DE RECIBO\n1 42 8 | 158:OTRA COSA").is_none());
    }
}
