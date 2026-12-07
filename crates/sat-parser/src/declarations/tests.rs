//! End-to-end tests over synthetic positioned-line fixtures (`testdata/`). Every value is
//! invented; positions follow real SAT PDFs.

use super::*;
use crate::pdf::{lines_from_fixture, minimal_pdf_rows};
use chrono::NaiveDate;

const ACK_CURRENT: &str = include_str!("testdata/ack_current_payable.txt");
const ACK_NOTHING_PAYABLE: &str = include_str!("testdata/ack_current_nothing_payable.txt");
const ACK_LEGACY: &str = include_str!("testdata/ack_legacy_complementaria.txt");
const ACK_ANNUAL: &str = include_str!("testdata/ack_annual.txt");
const ACK_DIOT: &str = include_str!("testdata/ack_diot.txt");
const PAGO_CURRENT: &str = include_str!("testdata/pago_current.txt");
const PAGO_LEGACY: &str = include_str!("testdata/pago_legacy.txt");
const PAYMENT_FORM: &str = include_str!("testdata/payment_form.txt");
const DECLARATION_CURRENT: &str = include_str!("testdata/declaration_current.txt");
const DECLARATION_LEGACY: &str = include_str!("testdata/declaration_legacy.txt");

fn parse(fixture: &str) -> ParsedDeclaration {
    parse_lines(&lines_from_fixture(fixture)).unwrap()
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// The seal the fixtures print, in the order the parser must rebuild it.
fn fixture_seal() -> String {
    [
        "Zm9vYmFyYmF6cXV4MDEyMzQ1Njc4OWFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo=",
        "aW52ZW50ZWQtc2VhbC1saW5lLXR3by9wYWRkaW5nKzAxMjM0NTY3ODlBQkNERUZHSElKS0xNTk9QUVJTVFVWV1hZWmFiY2RlZmdoaWo=",
        "c2hvcnQtbGFzdC1saW5lLw==",
    ]
    .concat()
}

fn acknowledgement(parsed: &ParsedDeclaration) -> (&[PaymentConcept], Option<&CaptureLine>) {
    match &parsed.body {
        Body::Acknowledgement {
            concepts,
            capture_line,
            ..
        } => (concepts, capture_line.as_ref()),
        other => panic!("not an acknowledgement body: {other:?}"),
    }
}

#[test]
fn reads_a_current_complementaria_acknowledgement_with_a_capture_line() {
    let parsed = parse(ACK_CURRENT);
    assert_eq!(parsed.parser_version, PARSER_VERSION);
    assert_eq!(
        (parsed.family, parsed.layout, parsed.document),
        (
            Family::Provisional,
            Layout::Current,
            DocumentKind::Acknowledgement
        )
    );
    assert_eq!(parsed.pages, 3);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);

    let header = &parsed.header;
    assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(header.name.as_deref(), Some("JUAN PEREZ LOPEZ"));
    assert_eq!(header.declaration_type.as_deref(), Some("Complementaria"));
    assert_eq!(
        header.complementary_type.as_deref(),
        Some("Modificación de Obligaciones")
    );
    assert_eq!(header.periodicity.as_deref(), Some("Mensual"));
    assert_eq!(header.period.as_deref(), Some("Abril"));
    assert_eq!(header.fiscal_year, Some(2025));
    assert_eq!(header.filed_at.unwrap().to_string(), "2025-05-23 14:52:00");
    assert_eq!(header.medium.as_deref(), Some("Internet"));
    assert_eq!(header.due_on, Some(date(2025, 5, 20)));
    assert_eq!(header.form_version.as_deref(), Some("16"));
    assert_eq!(header.operation_number, "250999000111");
    assert_eq!(header.emitted_at, None);

    let (concepts, capture_line) = acknowledgement(&parsed);
    let indexes: Vec<u32> = concepts.iter().map(|c| c.index).collect();
    assert_eq!(
        indexes,
        [1, 2, 4],
        "indexes are the printed ones, not dense"
    );
    assert_eq!(
        concepts[0].name,
        "ISR personas físicas. Actividad empresarial y profesional"
    );
    assert_eq!(concepts[0].a_cargo, Some(100_000));
    assert_eq!(concepts[0].recargos, Some(2_000));
    assert_eq!(concepts[0].cantidad_a_pagar, Some(102_000));
    assert_eq!(concepts[1].subsidio_empleo, Some(-1_000));
    assert_eq!(concepts[2].cantidad_a_cargo, Some(203_000));

    let capture_line = capture_line.unwrap();
    assert_eq!(capture_line.value, "04253XYZ450046271220");
    assert_eq!(capture_line.total_to_pay, Some(309_000));
    assert_eq!(capture_line.valid_until, Some(date(2025, 6, 9)));
    match &parsed.body {
        Body::Acknowledgement { seal, .. } => assert_eq!(seal.as_deref(), Some(&*fixture_seal())),
        _ => unreachable!(),
    }
}

#[test]
fn an_acknowledgement_with_nothing_payable_has_no_capture_line() {
    let parsed = parse(ACK_NOTHING_PAYABLE);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.declaration_type.as_deref(), Some("Normal"));
    assert_eq!(parsed.header.complementary_type, None);
    assert_eq!(parsed.pages, 1);
    let (concepts, capture_line) = acknowledgement(&parsed);
    assert!(capture_line.is_none());
    assert_eq!(concepts.len(), 2);
    assert_eq!(concepts[0].a_cargo, Some(0));
    assert_eq!(concepts[1].a_cargo, None);
    assert_eq!(concepts[1].a_favor, Some(50_000));
    assert_eq!(concepts[1].cantidad_a_pagar, Some(0));
}

#[test]
fn reads_a_legacy_complementaria_acknowledgement() {
    let parsed = parse(ACK_LEGACY);
    assert_eq!(parsed.layout, Layout::Legacy);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let header = &parsed.header;
    assert_eq!(header.operation_number, "481000111");
    assert_eq!(header.periodicity.as_deref(), Some("Mensual"));
    assert_eq!(header.period.as_deref(), Some("Abril"));
    assert_eq!(header.fiscal_year, Some(2022));
    assert_eq!(header.filed_at.unwrap().to_string(), "2022-06-03 17:35:00");
    assert_eq!(header.form_version, None);
    assert_eq!(header.declaration_type.as_deref(), Some("Complementaria"));
    assert_eq!(
        header.complementary_type.as_deref(),
        Some("Modificación de Obligaciones"),
        "legacy acuses state the subtype only in the concept note"
    );

    let (concepts, capture_line) = acknowledgement(&parsed);
    assert_eq!(
        concepts[0].name,
        "ISR PERSONAS FÍSICAS, ACTIVIDAD EMPRESARIAL Y PROFESIONAL"
    );
    assert_eq!(
        concepts[0].note.as_deref(),
        Some("Complementaria de Modificación de Obligaciones")
    );
    assert_eq!(concepts[0].a_cargo, Some(100_000));
    assert_eq!(concepts[0].parte_actualizada, Some(0));
    assert_eq!(concepts[0].cantidad_a_pagar, Some(101_000));
    assert_eq!(concepts[1].name, "IMPUESTO AL VALOR AGREGADO");
    assert!(concepts[1].note.is_some());
    assert_eq!(concepts[1].a_favor, Some(70_000));
    assert_eq!(concepts[1].cantidad_a_pagar, None);
    let capture_line = capture_line.unwrap();
    assert_eq!(capture_line.value, "04222JNP650035224210");
    assert_eq!(capture_line.total_to_pay, Some(101_000));
    assert_eq!(capture_line.valid_until, Some(date(2022, 6, 20)));
}

#[test]
fn reads_a_current_payment_whose_capture_line_is_split_across_pages() {
    let parsed = parse(PAGO_CURRENT);
    assert_eq!(parsed.document, DocumentKind::Payment);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(
        parsed.header.emitted_at.unwrap().to_string(),
        "2026-12-02 23:13:00"
    );
    assert_eq!(parsed.header.operation_number, "250999000333");
    let Body::Payment {
        concepts,
        capture_line,
        bank_payment,
        seal,
    } = &parsed.body
    else {
        panic!("not a payment body");
    };
    assert_eq!(concepts.len(), 2);
    assert_eq!(concepts[1].index, 3);
    let capture_line = capture_line.as_ref().unwrap();
    assert_eq!(capture_line.value, "04254ABC110022334455");
    assert_eq!(capture_line.total_to_pay, Some(121_200), "from page 1");
    assert_eq!(
        capture_line.valid_until,
        Some(date(2025, 6, 9)),
        "from page 2"
    );
    assert_eq!(
        bank_payment.as_ref().unwrap(),
        &BankPayment {
            institution: Some("Banco Ejemplo, S.A.".to_owned()),
            paid_on: Some(date(2025, 5, 23)),
            line: Some("04254ABC110022334455".to_owned()),
            medium: Some("Internet".to_owned()),
            amount: Some(121_200),
            bank_operation_number: Some("58029".to_owned()),
            payment_key: Some("AB12CD34EF".to_owned()),
        }
    );
    assert_eq!(
        seal.as_deref(),
        Some(&*fixture_seal()),
        "seal shares a line with its label"
    );
}

#[test]
fn reads_a_legacy_payment() {
    let parsed = parse(PAGO_LEGACY);
    assert_eq!(parsed.layout, Layout::Legacy);
    assert_eq!(parsed.document, DocumentKind::Payment);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.operation_number, "547000222");
    assert_eq!(
        parsed.header.emitted_at.unwrap().to_string(),
        "2026-12-02 23:20:00"
    );
    assert_eq!(parsed.header.fiscal_year, Some(2022));
    assert_eq!(
        parsed.header.complementary_type.as_deref(),
        Some("Modificación de Obligaciones")
    );
    let Body::Payment {
        capture_line,
        bank_payment,
        ..
    } = &parsed.body
    else {
        panic!("not a payment body");
    };
    assert_eq!(capture_line.as_ref().unwrap().value, "04235TAH360040070226");
    let bank = bank_payment.as_ref().unwrap();
    assert_eq!(bank.paid_on, Some(date(2023, 9, 25)));
    assert_eq!(bank.line.as_deref(), Some("04235TAH360040070226"));
    assert_eq!(bank.amount, Some(101_000));
    assert_eq!(bank.bank_operation_number.as_deref(), Some("39753"));
    assert_eq!(bank.payment_key.as_deref(), Some("0D47D0F299"));
}

#[test]
fn reads_an_annual_acknowledgement() {
    let parsed = parse(ACK_ANNUAL);
    assert_eq!(parsed.family, Family::Annual);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.period.as_deref(), Some("Del Ejercicio"));
    assert_eq!(parsed.header.fiscal_year, Some(2024));
    assert_eq!(parsed.header.due_on, Some(date(2025, 4, 30)));
    assert_eq!(parsed.header.form_version.as_deref(), Some("5.9.10"));
    let Body::Acknowledgement {
        concepts,
        capture_line,
        income_types,
        ..
    } = &parsed.body
    else {
        panic!("not an acknowledgement body");
    };
    assert_eq!(concepts.len(), 1);
    assert_eq!(concepts[0].cantidad_a_pagar, Some(200_000));
    assert_eq!(
        concepts[0].extra,
        [
            Field::new("Importe de la primera parcialidad", "2,000"),
            Field::new("Importe sin la primera parcialidad", "4,000"),
        ]
    );
    assert_eq!(
        income_types,
        &[
            "Actividad empresarial y servicios profesionales (Honorarios)",
            "Sueldos y salarios"
        ]
    );
    let capture_line = capture_line.as_ref().unwrap();
    assert_eq!(capture_line.value, "04250HCT975645863252");
    assert_eq!(capture_line.total_to_pay, Some(200_000));
}

#[test]
fn reads_a_diot_acknowledgement_with_a_title_on_two_lines() {
    let parsed = parse(ACK_DIOT);
    assert_eq!(parsed.family, Family::Diot);
    assert_eq!(parsed.document, DocumentKind::Acknowledgement);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.operation_number, "250050999999");
    let Body::Acknowledgement {
        concepts, declared, ..
    } = &parsed.body
    else {
        panic!("not an acknowledgement body");
    };
    assert!(concepts.is_empty());
    assert_eq!(
        declared,
        &[
            Field::new("Total de operaciones que relaciona", "25"),
            Field::new("Actos o actividades pagados en la región fronteriza norte", ""),
            Field::new("Valor total de actos o actividades pagadas", "$1,000"),
            Field::new("Devoluciones, descuentos y bonificaciones", "$0"),
            Field::new(
                "Actos o actividades pagados en la importación por aduana de bienes tangibles a la tasa del 16% de IVA",
                ""
            ),
            Field::new("IVA pagado", "$160"),
        ]
    );
}

#[test]
fn reads_an_annual_payment_form_without_an_operation_number_of_its_own() {
    let parsed = parse(PAYMENT_FORM);
    assert_eq!(parsed.document, DocumentKind::PaymentForm);
    assert_eq!(parsed.family, Family::Annual);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.operation_number, "250999000444");
    assert_eq!(parsed.header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(parsed.header.name.as_deref(), Some("JUAN PEREZ LOPEZ"));
    assert_eq!(
        parsed.header.emitted_at.unwrap().to_string(),
        "2025-04-29 09:42:00"
    );
    let Body::PaymentForm {
        adr,
        document_number,
        items,
        total_updated,
        total_to_pay,
        updated_on,
        capture_line,
    } = &parsed.body
    else {
        panic!("not a payment form body");
    };
    assert_eq!(adr.as_deref(), Some("Ciudad Ejemplo \"1\""));
    assert_eq!(document_number.as_deref(), Some("562500000000001"));
    assert_eq!(
        items,
        &[InstallmentItem {
            document: "250999000444".to_owned(),
            installment: Some(2),
            installments: Some(3),
            updated_amount: Some(420_400),
            amount_to_pay: Some(210_200),
        }]
    );
    assert_eq!(
        (*total_updated, *total_to_pay),
        (Some(420_400), Some(210_200))
    );
    assert_eq!(*updated_on, Some(date(2025, 6, 2)));
    let capture_line = capture_line.as_ref().unwrap();
    assert_eq!(capture_line.value, "04250HCT985646209238");
    assert_eq!(capture_line.total_to_pay, Some(210_200));
    assert_eq!(capture_line.valid_until, Some(date(2025, 6, 2)));
}

#[test]
fn reads_a_current_declaration_generically() {
    let parsed = parse(DECLARATION_CURRENT);
    assert_eq!(parsed.document, DocumentKind::Declaration);
    assert_eq!(parsed.layout, Layout::Current);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.operation_number, "240811000555");
    assert_eq!(parsed.header.period.as_deref(), Some("Mayo"));
    assert_eq!(parsed.header.fiscal_year, Some(2024));
    let Body::Declaration {
        obligations,
        extra_sections,
    } = &parsed.body
    else {
        panic!("not a declaration body");
    };
    assert!(extra_sections.is_empty());
    assert_eq!(obligations.len(), 1);
    let obligation = &obligations[0];
    assert_eq!(obligation.name, "ISR retenciones por salarios");
    assert!(obligation
        .fields
        .iter()
        .any(|field| field.label == "PAGOS DE SUELDOS" && field.value == "12,000"));
    assert!(obligation
        .fields
        .iter()
        .any(|field| field.label == "NÚMERO DE TRABAJADORES POR SUELDOS" && field.value == "3"));
    let detail = obligation.payment_detail.as_ref().unwrap();
    assert_eq!(detail.name.as_deref(), Some("ISR RETENCIONES POR SALARIOS"));
    assert_eq!(
        detail
            .fields
            .iter()
            .map(|f| f.label.as_str())
            .collect::<Vec<_>>(),
        ["A CARGO", "CANTIDAD A PAGAR"]
    );
}

#[test]
fn reads_a_legacy_declaration_header_from_its_grid() {
    let parsed = parse(DECLARATION_LEGACY);
    assert_eq!(parsed.layout, Layout::Legacy);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let header = &parsed.header;
    assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(header.curp.as_deref(), Some("XAXX010101HDFXXX00"));
    assert_eq!(header.name.as_deref(), Some("PEREZ LOPEZ JUAN"));
    assert_eq!(header.declaration_type.as_deref(), Some("Complementaria"));
    assert_eq!(
        header.complementary_type.as_deref(),
        Some("Obligación no presentada")
    );
    assert_eq!(header.period.as_deref(), Some("Diciembre"));
    assert_eq!(header.fiscal_year, Some(2024));
    assert_eq!(header.filed_at.unwrap().to_string(), "2025-01-30 22:43:00");
    assert_eq!(header.operation_number, "619000111");
    let Body::Declaration { obligations, .. } = &parsed.body else {
        panic!("not a declaration body");
    };
    assert_eq!(
        obligations[0].name,
        "DETERMINACIÓN DEL IMPUESTO SOBRE LA RENTA"
    );
    assert!(obligations[0]
        .fields
        .contains(&Field::new("INGRESOS DEL PERIODO", "724,821")));
}

/// Moves the operation number of every page header onto two lines.
fn with_wrapped_operation_number(fixture: &str) -> String {
    let mut out = String::new();
    for row in fixture.lines() {
        if let Some((head, _)) = row.split_once("448:250999000111") {
            out.push_str(&format!("{head}448:2509990\n"));
            let mut position = head.split(" | ").next().unwrap().split_whitespace();
            let page = position.next().unwrap();
            let y: f64 = position.next().unwrap().parse().unwrap();
            out.push_str(&format!("{page} {} 8 | 448:00111\n", y + 10.0));
        } else {
            out.push_str(row);
            out.push('\n');
        }
    }
    out
}

#[test]
fn rebuilds_an_operation_number_wrapped_onto_two_lines() {
    let parsed = parse(&with_wrapped_operation_number(ACK_CURRENT));
    assert_eq!(parsed.header.operation_number, "250999000111");
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
}

#[test]
fn warns_when_the_page_count_differs_from_the_footer() {
    let first_page: String = ACK_CURRENT
        .lines()
        .filter(|row| row.starts_with("1 ") || row.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = parse(&first_page);
    assert_eq!(parsed.pages, 1);
    assert!(parsed
        .warnings
        .iter()
        .any(|warning| warning.starts_with("page-count:")));
}

#[test]
fn warns_when_the_operation_number_differs_between_pages() {
    let fixture = ACK_CURRENT.replacen("250999000111", "250999000112", 1);
    let parsed = parse(&fixture);
    assert_eq!(parsed.header.operation_number, "250999000112");
    assert!(parsed
        .warnings
        .iter()
        .any(|warning| warning.starts_with("operation-number:")));
}

#[test]
fn warns_when_the_concepts_do_not_add_up_to_the_capture_line_total() {
    let parsed = parse(&ACK_CURRENT.replace("$3,090", "$3,000"));
    assert!(parsed
        .warnings
        .iter()
        .any(|warning| warning.starts_with("concept-total:")));
}

#[test]
fn warnings_never_quote_the_document() {
    let fixture = ACK_CURRENT
        .replace("$3,090", "$3,000")
        .replacen("250999000111", "250999000112", 1)
        .replace("23/05/2025 14:52", "99/99/2025 14:52");
    let parsed = parse(&fixture);
    assert!(parsed.warnings.len() >= 3);
    for warning in &parsed.warnings {
        for value in ["XAXX", "JUAN", "2509990", "3,000", "99/99", "0425"] {
            assert!(!warning.contains(value), "{warning}");
        }
    }
}

#[test]
fn a_missing_operation_number_is_an_error() {
    let fixture: String = ACK_CURRENT
        .lines()
        .filter(|row| !row.contains("Número de operación"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        parse_lines(&lines_from_fixture(&fixture)),
        Err(DeclarationError::MissingOperationNumber)
    ));
}

#[test]
fn an_unrecognized_document_is_an_error() {
    let lines = lines_from_fixture(
        "1 33 8 | 262:CONSTANCIA DE SITUACIÓN FISCAL\n1 90 8 | 36:RFC: | 181:XAXX010101000",
    );
    assert!(matches!(
        parse_lines(&lines),
        Err(DeclarationError::UnknownType)
    ));
    assert!(matches!(parse_lines(&[]), Err(DeclarationError::EmptyPdf)));
}

/// A one-page PDF with the title and a header with a missing operation number or a full one.
fn diot_pdf(with_operation_number: bool) -> Vec<u8> {
    let mut rows = vec![
        (185.0, "ACUSE DE RECIBO"),
        (
            172.0,
            "DECLARACION INFORMATIVA DE OPERACIONES CON TERCEROS (DIOT)",
        ),
        (150.0, "RFC: XAXX010101000"),
        (138.0, "Nombre: JUAN PEREZ LOPEZ"),
        (126.0, "Tipo de declaracion: Normal"),
        (114.0, "Periodo de la declaracion: Febrero"),
        (102.0, "Fecha y hora de presentacion: 31/03/2025 13:50"),
    ];
    if with_operation_number {
        rows.push((90.0, "Numero de operacion: 250050999999"));
    }
    minimal_pdf_rows(&rows)
}

#[test]
fn parses_a_pdf_followed_by_an_html_page() {
    let mut pdf = diot_pdf(true);
    pdf.extend(b"\r\n<!DOCTYPE html><html><body>%PDF-1.4 not a document</body></html>");
    let parsed = parse_declaration(&pdf).unwrap();
    assert_eq!(parsed.family, Family::Diot);
    assert_eq!(parsed.document, DocumentKind::Acknowledgement);
    assert_eq!(parsed.header.operation_number, "250050999999");
    assert_eq!(parsed.header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(parsed.header.period.as_deref(), Some("Febrero"));
    assert_eq!(
        parsed.header.filed_at.unwrap().to_string(),
        "2025-03-31 13:50:00"
    );
    assert_eq!(parsed.pages, 1);
}

#[test]
fn a_real_pdf_without_an_operation_number_is_an_error() {
    assert!(matches!(
        parse_declaration(&diot_pdf(false)),
        Err(DeclarationError::MissingOperationNumber)
    ));
}

#[test]
fn bytes_that_are_not_a_pdf_are_an_error_not_a_panic() {
    for bytes in [
        &b""[..],
        b"this is not a pdf",
        b"%PDF-1.4\ntruncated",
        b"<!DOCTYPE html><html></html>",
    ] {
        assert!(matches!(
            parse_declaration(bytes),
            Err(DeclarationError::Pdf(_))
        ));
    }
}

#[test]
fn a_readable_pdf_of_another_kind_is_an_unknown_type() {
    let pdf = minimal_pdf_rows(&[(100.0, "Hello world")]);
    assert!(matches!(
        parse_declaration(&pdf),
        Err(DeclarationError::UnknownType)
    ));
}

#[test]
fn the_output_serializes_with_stable_tags() {
    let json = serde_json::to_value(parse(PAYMENT_FORM)).unwrap();
    assert_eq!(json["parser_version"], 1);
    assert_eq!(json["family"], "annual");
    assert_eq!(json["layout"], "current");
    assert_eq!(json["document"], "payment_form");
    assert_eq!(json["body"]["kind"], "payment_form");
    assert_eq!(json["header"]["filed_at"], serde_json::Value::Null);
    assert_eq!(json["header"]["emitted_at"], "2025-04-29T09:42:00");
    assert_eq!(json["body"]["items"][0]["amount_to_pay"], 210_200);
    let again: ParsedDeclaration = serde_json::from_value(json).unwrap();
    assert_eq!(again, parse(PAYMENT_FORM));
}

#[test]
fn a_document_missing_any_one_line_never_panics() {
    for fixture in [
        ACK_CURRENT,
        ACK_NOTHING_PAYABLE,
        ACK_LEGACY,
        ACK_ANNUAL,
        ACK_DIOT,
        PAGO_CURRENT,
        PAGO_LEGACY,
        PAYMENT_FORM,
        DECLARATION_CURRENT,
        DECLARATION_LEGACY,
    ] {
        let rows: Vec<&str> = fixture
            .lines()
            .filter(|row| !row.starts_with('#') && !row.trim().is_empty())
            .collect();
        for skipped in 0..rows.len() {
            let partial: Vec<&str> = rows
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != skipped)
                .map(|(_, row)| *row)
                .collect();
            let lines = lines_from_fixture(&partial.join("\n"));
            let _ = parse_lines(&lines);
        }
    }
}
