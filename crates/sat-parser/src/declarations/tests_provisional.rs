//! Provisional declaration bodies: obligations, sections, tables, histories, key figures and
//! payment details, current and legacy renderers.
//! End-to-end tests over synthetic positioned-line fixtures (`testdata/`). Every value is
//! invented; positions follow real SAT PDFs.

use super::*;
use crate::pdf::lines_from_fixture;
use chrono::NaiveDate;

const CURRENT: &str = include_str!("testdata/declaration_current.txt");
const IRREGULAR: &str = include_str!("testdata/declaration_current_irregular.txt");
const LEGACY: &str = include_str!("testdata/declaration_legacy.txt");
const LEGACY_TWO_COLUMN: &str = include_str!("testdata/declaration_legacy_two_column.txt");

fn parse(fixture: &str) -> ParsedDeclaration {
    parse_lines(&lines_from_fixture(fixture)).unwrap()
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn obligations(parsed: &ParsedDeclaration) -> &[ObligationSection] {
    match &parsed.body {
        Body::Declaration {
            obligations,
            extra_sections,
        } => {
            assert!(extra_sections.is_empty());
            obligations
        }
        other => panic!("not a declaration body: {other:?}"),
    }
}

fn section<'a>(sections: &'a [Section], heading: &str) -> &'a Section {
    sections
        .iter()
        .find(|section| section.heading == heading)
        .unwrap_or_else(|| panic!("no section {heading:?}"))
}

fn field<'a>(fields: &'a [Field], label: &str) -> &'a Field {
    fields
        .iter()
        .find(|field| field.label == label)
        .unwrap_or_else(|| panic!("no field {label:?}"))
}

/// `(key, centavos)` of every key figure, in order.
fn keys(obligation: &ObligationSection) -> Vec<(&str, Option<i64>)> {
    obligation
        .key_figures
        .iter()
        .map(|field| (field.key.as_deref().expect("keyed"), field.amount_cents))
        .collect()
}

fn amount(obligation: &ObligationSection, key: &str) -> Option<i64> {
    obligation
        .key_figures
        .iter()
        .find(|field| field.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no key figure {key:?}"))
        .amount_cents
}

fn money(label: &str, value: &str, cents: i64) -> Field {
    Field {
        label: label.to_owned(),
        value: value.to_owned(),
        amount_cents: Some(cents),
        key: None,
    }
}

fn history_row(
    month: &str,
    amount_cents: Option<i64>,
    status: &str,
    operation_number: Option<&str>,
    filed_on: Option<NaiveDate>,
    details: Vec<Field>,
) -> HistoryRow {
    HistoryRow {
        month: month.to_owned(),
        amount_cents,
        status: status.to_owned(),
        operation_number: operation_number.map(str::to_owned),
        filed_on,
        details,
    }
}

fn cells(row: &TableRow) -> Vec<&str> {
    row.cells.iter().map(String::as_str).collect()
}

// ---------------------------------------------------------------------------------------------
// Current layout
// ---------------------------------------------------------------------------------------------

#[test]
fn a_current_declaration_has_one_obligation_per_page_subtitle() {
    let parsed = parse(CURRENT);
    assert_eq!(parsed.parser_version, PARSER_VERSION);
    assert_eq!(
        (parsed.family, parsed.layout, parsed.document),
        (
            Family::Provisional,
            Layout::Current,
            DocumentKind::Declaration
        )
    );
    assert_eq!(parsed.pages, 8);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);

    let header = &parsed.header;
    assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(header.name.as_deref(), Some("JUAN PEREZ LOPEZ"));
    assert_eq!(header.declaration_type.as_deref(), Some("Normal"));
    assert_eq!(header.periodicity.as_deref(), Some("Mensual"));
    assert_eq!(header.period.as_deref(), Some("Mayo"));
    assert_eq!(header.fiscal_year, Some(2025));
    assert_eq!(header.filed_at.unwrap().to_string(), "2025-06-12 10:05:00");
    assert_eq!(header.due_on, Some(date(2025, 6, 17)));
    assert_eq!(header.form_version.as_deref(), Some("16"));
    assert_eq!(header.operation_number, "250999000301");

    let found = obligations(&parsed);
    let names: Vec<&str> = found.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "ISR personas físicas. Actividad empresarial y profesional",
            "ISR retenciones por salarios",
            "Impuesto al Valor Agregado. Personas físicas"
        ]
    );
    assert!(found.iter().all(|o| o.code.is_none()));
    assert!(found.iter().all(|o| o.payment_detail.is_some()));
    let headings: Vec<Vec<&str>> = found
        .iter()
        .map(|o| o.sections.iter().map(|s| s.heading.as_str()).collect())
        .collect();
    assert_eq!(
        headings,
        [
            vec!["INGRESOS", "DEDUCCIONES AUTORIZADAS", "DETERMINACIÓN"],
            vec!["DETERMINACIÓN DE ISR RETENCIONES POR SALARIOS"],
            vec!["IVA A CARGO", "IVA ACREDITABLE", "DETERMINACIÓN"],
        ],
        "repeated page headings are one section; DETALLE DEL PAGO is not a section"
    );
}

#[test]
fn fields_keep_wrapped_labels_answers_amounts_and_negatives() {
    let parsed = parse(CURRENT);
    let business = &obligations(&parsed)[0];

    let income = section(&business.sections, "INGRESOS");
    let labels: Vec<&str> = income.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "¿TUS INGRESOS FUERON OBTENIDOS EN COPROPIEDAD O SOCIEDAD CONYUGAL?",
            "INGRESOS COBRADOS DEL MES",
            "INGRESOS DEL MES",
            "INGRESOS DE MESES ANTERIORES",
            "TOTAL DE INGRESOS DEL PERIODO"
        ],
        "a wrapped label is one field; its value is on the first line"
    );
    let answer = &income.fields[0];
    assert_eq!((answer.value.as_str(), answer.amount_cents), ("NO", None));
    assert_eq!(income.fields[1].value, "220,000");
    assert_eq!(income.fields[1].amount_cents, Some(22_000_000));
    assert_eq!(income.fields[1].key, None);

    let deductions = section(&business.sections, "DEDUCCIONES AUTORIZADAS");
    let adjustment = field(&deductions.fields, "DIFERENCIA POR AJUSTE");
    assert_eq!(adjustment.value, "(1,200)");
    assert_eq!(adjustment.amount_cents, Some(-120_000));
    let stimulus = field(
        &deductions.fields,
        "¿TIENES FACILIDADES ADMINISTRATIVAS Y ESTÍMULOS POR APLICAR?",
    );
    assert_eq!(
        (stimulus.value.as_str(), stimulus.amount_cents),
        ("NO", None)
    );

    let salaries = &obligations(&parsed)[1];
    let determination = &salaries.sections[0];
    let blank = field(
        &determination.fields,
        "INFORMACIÓN DE COMPROBANTES DE PAGO DE NÓMINA",
    );
    assert_eq!((blank.value.as_str(), blank.amount_cents), ("", None));
    let workers = field(&determination.fields, "NÚMERO DE TRABAJADORES POR SUELDOS");
    assert_eq!(workers.value, "3");
    assert_eq!(workers.amount_cents, None, "a count is not money");
    let wrapped = field(
        &determination.fields,
        "ISR RETENIDO POR SUELDOS DE ACUERDO A LOS REGISTROS DEL CONTRIBUYENTE",
    );
    assert_eq!(wrapped.amount_cents, Some(450_000));
}

#[test]
fn invoice_count_tables_keep_caption_columns_blank_cells_and_total() {
    let parsed = parse(CURRENT);
    let income = section(&obligations(&parsed)[0].sections, "INGRESOS");
    let detail = section(&income.sections, "DETALLE DE INGRESOS COBRADOS DEL MES");
    assert_eq!(detail.tables.len(), 2);
    assert!(detail.histories.is_empty());

    let issued = &detail.tables[0];
    assert_eq!(
        issued.caption.as_deref(),
        Some("SUMA DE FACTURAS EMITIDAS DE TIPO INGRESO DEL MES (PUE).")
    );
    assert_eq!(
        issued.columns,
        [
            "MES",
            "NÚMERO DE FACTURAS CANCELADOS",
            "NÚMERO DE FACTURAS VIGENTES",
            "SUBTOTAL",
            "DESCUENTO",
            "SUBTOTAL - DESCUENTO"
        ],
        "a three-line header is joined column by column"
    );
    assert_eq!(issued.rows.len(), 1);
    assert_eq!(
        cells(&issued.rows[0]),
        ["MARZO", "0", "12", "120,000", "", ""],
        "cells without text are empty strings"
    );
    let total = issued.total.as_ref().expect("Total row");
    assert_eq!(
        cells(total),
        ["Total", "0", "12", "120,000", "0", "120,000"]
    );

    let collected = &detail.tables[1];
    assert_eq!(
        collected.caption.as_deref(),
        Some("SUMA DE FACTURAS EMITIDAS DE TIPO PAGO DONDE LA FECHA DE PAGO CORRESPONDE AL MES.")
    );
    assert_eq!(collected.columns.len(), 4);
    assert_eq!(cells(&collected.rows[0]), ["MARZO", "0", "10", "100,000"]);
    assert!(collected.total.is_none());

    // Indented fields under the tables are fields of the detail block, not details of a row.
    assert!(collected.rows[0].details.is_empty());
    let labels: Vec<&str> = detail.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "SUBTOTAL DE FACTURAS EMITIDAS DE TIPO INGRESO",
            "INGRESOS COBRADOS DEL MES"
        ]
    );
    assert_eq!(detail.fields[0].amount_cents, Some(12_000_000));
    assert!(
        income
            .fields
            .iter()
            .all(|f| f.label != "SUBTOTAL DE FACTURAS EMITIDAS DE TIPO INGRESO"),
        "the detail block is closed by the next field at the first label column"
    );
}

#[test]
fn a_history_cut_by_a_page_break_is_one_typed_history() {
    let parsed = parse(CURRENT);
    let income = section(&obligations(&parsed)[0].sections, "INGRESOS");
    let earlier = section(&income.sections, "DETALLE DE INGRESOS DE MESES ANTERIORES");
    assert!(earlier.tables.is_empty());
    assert_eq!(
        earlier.histories.len(),
        1,
        "the repeated header does not split it"
    );
    let history = &earlier.histories[0];
    assert_eq!(history.caption, None);
    assert_eq!(history.concept, "INGRESOS");
    assert_eq!(history.total_cents, Some(40_000_000));
    assert_eq!(
        history.rows,
        [
            history_row(
                "ENERO",
                Some(10_000_000),
                "PRESENTADA-PAGO EN CERO",
                Some("250999000201"),
                Some(date(2025, 2, 27)),
                vec![]
            ),
            history_row(
                "FEBRERO",
                Some(15_000_000),
                "PRESENTADA PAGADA",
                Some("250999000203"),
                Some(date(2025, 3, 24)),
                vec![]
            ),
            history_row("MARZO", None, "NO PRESENTADA", None, None, vec![]),
            history_row(
                "ABRIL",
                Some(15_000_000),
                "PRESENTADA-PAGADA",
                Some("250999000207"),
                Some(date(2025, 5, 19)),
                vec![]
            ),
        ],
        "a status wrapped onto two lines and an operation number split in two are rebuilt; a month \
         that was not filed keeps blank cells"
    );
    let after = section(&income.sections, "INGRESOS DE MESES ANTERIORES");
    assert_eq!(after.fields.len(), 1);
    assert_eq!(after.fields[0].amount_cents, Some(40_000_000));
}

#[test]
fn earlier_payments_repeat_the_header_before_each_month_and_keep_its_details() {
    let parsed = parse(CURRENT);
    let determination = section(&obligations(&parsed)[0].sections, "DETERMINACIÓN");
    assert_eq!(
        determination.sections.len(),
        2,
        "the history block and the detail block of the payments"
    );
    let block = section(
        &determination.sections,
        "PAGOS PROVISIONALES EFECTUADOS CON ANTERIORIDAD",
    );
    assert!(block.tables.is_empty());
    assert!(block.fields.is_empty());
    assert_eq!(
        block.histories.len(),
        1,
        "one history across five headers and two pages"
    );
    let history = &block.histories[0];
    assert_eq!(history.concept, "IMPUESTO A CARGO");
    assert_eq!(
        history.total_cents,
        Some(1_500_000),
        "the Total printed under a shifted header"
    );
    let months: Vec<&str> = history.rows.iter().map(|r| r.month.as_str()).collect();
    assert_eq!(months, ["ENERO", "FEBRERO", "MARZO", "ABRIL"]);

    let january = &history.rows[0];
    assert_eq!(january.amount_cents, Some(500_000));
    assert_eq!(january.status, "PRESENTADA-PAGADA");
    assert_eq!(january.operation_number.as_deref(), Some("250999000201"));
    assert_eq!(january.filed_on, Some(date(2025, 2, 27)));
    assert_eq!(
        january.details,
        [
            money("A CARGO", "5,000", 500_000),
            money("TOTAL DE CONTRIBUCIONES", "5,000", 500_000),
            money("TOTAL DE APLICACIONES", "0", 0),
            money(
                "¿USTED REALIZÓ EN LAS ÚLTIMAS 48 HORAS UN PAGO PARA ESTE CONCEPTO?",
                "0",
                0
            ),
            money("CANTIDAD A CARGO", "5,000", 500_000),
            money("CANTIDAD A PAGAR", "5,000", 500_000),
        ],
        "details survive a page break in the middle of a month"
    );

    let february = &history.rows[1];
    assert_eq!(february.status, "PRESENTADA-PAGO EN CERO");
    assert_eq!(february.amount_cents, Some(0));
    assert_eq!(
        february.details,
        [
            money("A CARGO", "0", 0),
            money("TOTAL DE CONTRIBUCIONES", "0", 0),
            money("CANTIDAD A CARGO", "0", 0),
            money("CANTIDAD A PAGAR", "0", 0),
        ]
    );

    let march = &history.rows[2];
    assert_eq!(march.amount_cents, None);
    assert_eq!(march.status, "NO PRESENTADA");
    assert_eq!(
        (march.operation_number.as_deref(), march.filed_on),
        (None, None)
    );
    assert!(march.details.is_empty());

    let april = &history.rows[3];
    assert_eq!(april.amount_cents, Some(1_000_000));
    assert_eq!(april.operation_number.as_deref(), Some("250999000207"));
    assert_eq!(april.details[1], money("RECARGOS", "200", 20_000));
    assert_eq!(april.details.len(), 4);

    let detail = section(
        &determination.sections,
        "DETALLE DE PAGOS PROVISIONALES EFECTUADOS CON ANTERIORIDAD",
    );
    assert_eq!(detail.fields.len(), 1);
    assert_eq!(detail.fields[0].amount_cents, Some(1_500_000));
    assert_eq!(detail.fields[0].key, None);
}

#[test]
fn the_business_obligation_has_typed_key_figures_and_payment_detail() {
    let parsed = parse(CURRENT);
    let business = &obligations(&parsed)[0];
    assert_eq!(
        keys(business),
        [
            ("ingresos_mes", Some(22_000_000)),
            ("ingresos_total", Some(62_000_000)),
            ("compras_y_gastos_periodo", Some(30_000_000)),
            ("deducciones_total", Some(30_000_000)),
            ("base_gravable", Some(32_000_000)),
            ("impuesto_causado", Some(4_000_000)),
            ("impuesto_periodo", Some(4_000_000)),
            ("pagos_anteriores", Some(1_500_000)),
            ("retenciones", Some(100_000)),
            ("impuesto_a_cargo", Some(2_400_000)),
            ("a_cargo", Some(2_400_000)),
            ("parte_actualizada", None),
            ("total_contribuciones", Some(2_400_000)),
            ("total_aplicaciones", Some(0)),
            ("cantidad_a_cargo", Some(2_400_000)),
            ("cantidad_a_pagar", Some(2_400_000)),
        ]
    );

    // The first field with a label gets the key: SAT prints some totals twice.
    let income = section(&business.sections, "INGRESOS");
    assert_eq!(
        field(&income.fields, "TOTAL DE INGRESOS DEL PERIODO")
            .key
            .as_deref(),
        Some("ingresos_total")
    );
    let determination = section(&business.sections, "DETERMINACIÓN");
    assert_eq!(
        field(&determination.fields, "TOTAL DE INGRESOS DEL PERIODO").key,
        None
    );
    assert_eq!(
        field(&determination.fields, "TOTAL DE DEDUCCIONES AUTORIZADAS").key,
        None
    );
    let deductions = section(&business.sections, "DEDUCCIONES AUTORIZADAS");
    assert_eq!(
        field(&deductions.fields, "TOTAL DE DEDUCCIONES AUTORIZADAS")
            .key
            .as_deref(),
        Some("deducciones_total")
    );
    assert_eq!(
        field(&determination.fields, "¿TIENES ESTÍMULOS POR APLICAR?").amount_cents,
        None
    );
    assert_eq!(
        field(&determination.fields, "BASE GRAVABLE").key.as_deref(),
        Some("base_gravable")
    );

    let payment = business.payment_detail.as_ref().unwrap();
    assert_eq!(payment.code, None);
    assert_eq!(
        payment.name.as_deref(),
        Some("ISR PERSONAS FÍSICAS. ACTIVIDAD EMPRESARIAL Y PROFESIONAL")
    );
    let fields: Vec<(&str, &str, Option<&str>)> = payment
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str(), f.key.as_deref()))
        .collect();
    assert_eq!(
        fields,
        [
            ("A CARGO", "24,000", Some("a_cargo")),
            ("PARTE ACTUALIZADA", "", Some("parte_actualizada")),
            (
                "TOTAL DE CONTRIBUCIONES",
                "24,000",
                Some("total_contribuciones")
            ),
            ("TOTAL DE APLICACIONES", "0", Some("total_aplicaciones")),
            ("CANTIDAD A CARGO", "24,000", Some("cantidad_a_cargo")),
            ("CANTIDAD A PAGAR", "24,000", Some("cantidad_a_pagar")),
        ],
        "a label without value is a field with an empty value"
    );
    assert_eq!(payment.fields[1].amount_cents, None);
}

#[test]
fn salary_withholdings_keep_the_subsidy_as_a_negative_amount() {
    let parsed = parse(CURRENT);
    let salaries = &obligations(&parsed)[1];
    assert_eq!(
        keys(salaries),
        [
            ("sueldos_pagados", Some(5_000_000)),
            ("sueldos_exentos", Some(0)),
            ("isr_retenido_sueldos", Some(450_000)),
            ("isr_retenido_registros", Some(450_000)),
            ("impuesto_a_cargo", Some(450_000)),
            ("a_cargo", Some(450_000)),
            ("subsidio_empleo", Some(-80_000)),
            ("total_contribuciones", Some(370_000)),
            ("total_aplicaciones", Some(0)),
            ("cantidad_a_cargo", Some(370_000)),
            ("cantidad_a_pagar", Some(370_000)),
        ]
    );
    let payment = salaries.payment_detail.as_ref().unwrap();
    assert_eq!(
        payment.name.as_deref(),
        Some("ISR RETENCIONES POR SALARIOS")
    );
    assert_eq!(payment.fields.len(), 6);
    assert_eq!(payment.fields[1].value, "(800)");
}

#[test]
fn an_iva_in_favor_needs_no_amount_to_pay() {
    let parsed = parse(CURRENT);
    let iva = &obligations(&parsed)[2];
    assert_eq!(
        keys(iva),
        [
            ("actos_gravados_16", Some(10_000_000)),
            ("actos_exentos", Some(0)),
            ("iva_causado", Some(1_600_000)),
            ("iva_acreditable", Some(2_000_000)),
            ("iva_retenido", Some(0)),
            ("saldo_favor_acreditado", Some(0)),
            ("impuesto_a_favor", Some(400_000)),
            ("a_favor", Some(400_000)),
            ("total_contribuciones", Some(0)),
            ("total_aplicaciones", Some(0)),
            ("cantidad_a_cargo", Some(0)),
        ]
    );
    assert!(!iva
        .key_figures
        .iter()
        .any(|f| f.key.as_deref() == Some("cantidad_a_pagar")));
    assert!(
        !parsed
            .warnings
            .iter()
            .any(|w| w.starts_with("payment-detail")),
        "{:?}",
        parsed.warnings
    );
    let payment = iva.payment_detail.as_ref().unwrap();
    assert_eq!(
        payment.name.as_deref(),
        Some("IMPUESTO AL VALOR AGREGADO. PERSONAS FÍSICAS")
    );

    let determination = section(&iva.sections, "DETERMINACIÓN");
    let credit = section(
        &determination.sections,
        "DETALLE DEL ACREDITAMIENTO DEL SALDO A FAVOR DE PERIODOS ANTERIORES.",
    );
    let table = &credit.tables[0];
    assert_eq!(
        table.columns,
        ["PERIODICIDAD", "EJERCICIO", "PERIODO", "SALDO POR APLICAR"]
    );
    assert_eq!(cells(&table.rows[0]), ["1-MENSUAL", "2025", "ENERO", "390"]);
    assert!(table.caption.is_none() && table.total.is_none());
    assert_eq!(
        field(&determination.fields, "IMPUESTO A FAVOR")
            .key
            .as_deref(),
        Some("impuesto_a_favor"),
        "a field at the first label column is not part of the detail block above it"
    );
}

// ---------------------------------------------------------------------------------------------
// Legacy layout
// ---------------------------------------------------------------------------------------------

#[test]
fn a_legacy_declaration_is_split_by_determination_and_named_by_its_payment_block() {
    let parsed = parse(LEGACY);
    assert_eq!(
        (parsed.family, parsed.layout, parsed.document),
        (
            Family::Provisional,
            Layout::Legacy,
            DocumentKind::Declaration
        )
    );
    assert_eq!(parsed.pages, 2);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let header = &parsed.header;
    assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(header.curp.as_deref(), Some("XAXX010101HDFXXX00"));
    assert_eq!(header.operation_number, "612000111");
    assert_eq!(header.period.as_deref(), Some("Mayo"));
    assert_eq!(header.fiscal_year, Some(2023));
    assert_eq!(header.filed_at.unwrap().to_string(), "2023-06-09 11:20:00");

    let found = obligations(&parsed);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].code.as_deref(), Some("R122"));
    assert_eq!(
        found[0].name,
        "ISR PERSONAS FÍSICAS, ACTIVIDAD EMPRESARIAL Y PROFESIONAL"
    );
    assert_eq!(found[1].code.as_deref(), Some("R21"));
    assert_eq!(found[1].name, "IMPUESTO AL VALOR AGREGADO");
    for obligation in found {
        let payment = obligation.payment_detail.as_ref().unwrap();
        assert_eq!(payment.code, obligation.code);
        assert_eq!(payment.name.as_deref(), Some(obligation.name.as_str()));
        assert!(
            obligation
                .sections
                .iter()
                .all(|s| !s.heading.to_lowercase().starts_with("detalle del pago")),
            "the two payment headings are one and leave the sections"
        );
    }
    let headings: Vec<&str> = found[0]
        .sections
        .iter()
        .map(|s| s.heading.as_str())
        .collect();
    assert_eq!(
        headings,
        [
            "DETERMINACIÓN DEL IMPUESTO SOBRE LA RENTA",
            "ISR PERSONAS FÍSICAS, ACTIVIDAD EMPRESARIAL Y PROFESIONAL",
            "DECRETO RELOCALIZACIÓN"
        ]
    );
    let headings: Vec<&str> = found[1]
        .sections
        .iter()
        .map(|s| s.heading.as_str())
        .collect();
    assert_eq!(
        headings,
        [
            "DETERMINACIÓN DEL IMPUESTO AL VALOR AGREGADO",
            "DETERMINACIÓN DEL IVA"
        ]
    );
}

#[test]
fn legacy_values_on_the_middle_line_of_wrapped_labels_are_read() {
    let parsed = parse(LEGACY);
    let business = &obligations(&parsed)[0];
    let fields = &section(
        &business.sections,
        "ISR PERSONAS FÍSICAS, ACTIVIDAD EMPRESARIAL Y PROFESIONAL",
    )
    .fields;
    let answer = field(
        fields,
        "¿TUS INGRESOS FUERON OBTENIDOS EN COPROPIEDAD O SOCIEDAD CONYUGAL?",
    );
    assert_eq!((answer.value.as_str(), answer.amount_cents), ("NO", None));
    let earlier = field(fields, "INGRESOS DE PERIODOS ANTERIORES");
    assert_eq!(earlier.amount_cents, Some(10_000_000));
    assert_eq!(
        field(fields, "BASE GRAVABLE DEL PAGO PROVISIONAL").amount_cents,
        Some(8_120_000)
    );
    assert_eq!(
        field(fields, "ISR RETENIDO DE PERIODOS ANTERIORES").amount_cents,
        Some(0)
    );
    assert_eq!(fields.len(), 15);
}

#[test]
fn legacy_key_figures_follow_the_legacy_labels() {
    let parsed = parse(LEGACY);
    let found = obligations(&parsed);
    assert_eq!(
        keys(&found[0]),
        [
            ("ingresos_mes", Some(18_120_000)),
            ("ingresos_total", Some(28_120_000)),
            ("ingresos_acumulables", Some(28_120_000)),
            ("compras_y_gastos_periodo", Some(10_000_000)),
            ("compras_y_gastos_total", Some(20_000_000)),
            ("base_gravable", Some(8_120_000)),
            ("impuesto_causado", Some(800_000)),
            ("retenciones", Some(50_000)),
            ("impuesto_a_cargo", Some(750_000)),
            ("a_cargo", Some(750_000)),
            ("total_contribuciones", Some(750_000)),
            ("total_aplicaciones", Some(0)),
            ("cantidad_a_cargo", Some(750_000)),
            ("cantidad_a_pagar", Some(750_000)),
        ]
    );
    assert_eq!(
        keys(&found[1]),
        [
            ("actos_gravados_16", Some(18_000_000)),
            ("actos_exentos", Some(0)),
            ("iva_causado", Some(2_880_000)),
            ("iva_acreditable", Some(2_000_000)),
            ("iva_retenido", Some(0)),
            ("iva_a_cargo", Some(880_000)),
            ("saldo_favor_acreditado", Some(880_000)),
            ("impuesto_a_cargo", Some(0)),
            ("a_cargo", Some(0)),
            ("total_contribuciones", Some(0)),
            ("total_aplicaciones", Some(0)),
            ("cantidad_a_cargo", Some(0)),
            ("cantidad_a_pagar", Some(0)),
        ]
    );
    assert_eq!(amount(&found[1], "iva_causado"), Some(2_880_000));
}

#[test]
fn the_legacy_decreto_history_has_a_typed_total_and_a_blank_amount() {
    let parsed = parse(LEGACY);
    let decree = section(&obligations(&parsed)[0].sections, "DECRETO RELOCALIZACIÓN");
    assert!(decree.tables.is_empty());
    assert_eq!(decree.histories.len(), 1);
    let history = &decree.histories[0];
    assert_eq!(history.concept, "INVERSIONES");
    assert_eq!(
        history.total_cents,
        Some(100_000),
        "the total printed as label and value at the form's columns"
    );
    assert_eq!(
        history.rows,
        [
            history_row("Enero", None, "No presentada", None, None, vec![]),
            history_row(
                "Febrero",
                Some(100_000),
                "Presentada",
                Some("580000123"),
                Some(date(2023, 3, 20)),
                vec![]
            ),
        ]
    );
    let labels: Vec<&str> = decree.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "DEDUCCIÓN DE INVERSIONES DE MESES ANTERIORES, SOLO DECLARACIONES PAGADAS",
            "DEDUCCIÓN DE INVERSIONES DEL PERIODO"
        ],
        "fields after the Total row are not part of the table"
    );
}

#[test]
fn a_legacy_salary_declaration_reads_both_columns_of_the_payment_block() {
    let parsed = parse(LEGACY_TWO_COLUMN);
    assert_eq!(parsed.layout, Layout::Legacy);
    assert_eq!(parsed.pages, 1);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.header.operation_number, "613000222");
    assert_eq!(parsed.header.period.as_deref(), Some("Junio"));

    let found = obligations(&parsed);
    assert_eq!(
        found.len(),
        1,
        "no determination heading, still one obligation"
    );
    let salaries = &found[0];
    assert_eq!(salaries.code.as_deref(), Some("R12"));
    assert_eq!(salaries.name, "ISR RETENCIONES POR SALARIOS");
    assert!(salaries.sections.is_empty());

    let payment = salaries.payment_detail.as_ref().unwrap();
    assert_eq!(payment.code.as_deref(), Some("R12"));
    let labels: Vec<&str> = payment.fields.iter().map(|f| f.label.as_str()).collect();
    let position = |label: &str| {
        labels
            .iter()
            .position(|l| *l == label)
            .unwrap_or_else(|| panic!("no field {label:?} in {labels:?}"))
    };
    // The left column first, then the right one.
    assert!(position("TOTAL DE CONTRIBUCIONES") < position("OTROS ESTÍMULOS"));
    assert!(position("OTROS ESTÍMULOS") < position("TOTAL DE APLICACIONES"));
    assert!(position("TOTAL DE APLICACIONES") < position("CANTIDAD A CARGO"));
    assert_eq!(position("A CARGO"), 0);
    assert_eq!(labels.last(), Some(&"CANTIDAD A PAGAR"));

    assert_eq!(field(&payment.fields, "A CARGO").value, "4,500");
    assert_eq!(
        field(&payment.fields, "TOTAL DE CONTRIBUCIONES").amount_cents,
        Some(450_000)
    );
    assert_eq!(
        field(&payment.fields, "SUBSIDIO PARA EL EMPLEO").amount_cents,
        Some(80_000)
    );
    assert_eq!(
        field(&payment.fields, "TOTAL DE APLICACIONES").amount_cents,
        Some(80_000)
    );
    assert_eq!(
        field(&payment.fields, "CANTIDAD A CARGO").amount_cents,
        Some(370_000)
    );
    let installment = field(&payment.fields, "¿APLICA PRIMERA PARCIALIDAD?");
    assert_eq!(
        (installment.value.as_str(), installment.amount_cents),
        ("NO", None)
    );
    let to_pay = payment.fields.last().unwrap();
    assert_eq!(to_pay.value, "3,700");
    assert_eq!(to_pay.key.as_deref(), Some("cantidad_a_pagar"));
    for blank in [
        "PARTE ACTUALIZADA",
        "RECARGOS",
        "MULTA POR CORRECCIÓN",
        "CRÉDITO AL SALARIO",
        "IMPUESTO A LOS DEPÓSITOS EN EFECTIVO ACREDITABLE",
        "COMPENSACIONES",
        "DIÉSEL MARINO",
        "FECHA DEL PAGO REALIZADO CON ANTERIORIDAD",
        "MONTO PAGADO CON ANTERIORIDAD",
        "IMPORTE PAGADO EN LAS ÚLTIMAS 48 HORAS",
        "IMPORTE DE LA 1RA. PARCIALIDAD",
        "IMPORTE SIN LA 1RA. PARCIALIDAD",
        "CANTIDAD A FAVOR",
    ] {
        assert_eq!(field(&payment.fields, blank).value, "", "{blank}");
    }

    assert_eq!(
        keys(salaries),
        [
            ("a_cargo", Some(450_000)),
            ("parte_actualizada", None),
            ("recargos", None),
            ("total_contribuciones", Some(450_000)),
            ("subsidio_empleo", Some(80_000)),
            ("total_aplicaciones", Some(80_000)),
            ("cantidad_a_cargo", Some(370_000)),
            ("cantidad_a_favor", None),
            ("cantidad_a_pagar", Some(370_000)),
        ]
    );
}

#[test]
fn the_last_label_of_the_left_column_does_not_take_the_first_right_label_as_value() {
    let parsed = parse(LEGACY_TWO_COLUMN);
    let payment = obligations(&parsed)[0].payment_detail.as_ref().unwrap();
    let last_left = field(&payment.fields, "OTROS ESTÍMULOS");
    assert_eq!(last_left.value, "", "its row has no value");
    let first_right = field(&payment.fields, "ACREDITAMIENTO SORTEOS");
    assert_eq!(first_right.value, "");
    let is_amount_or_answer = |f: &Field| {
        f.value.is_empty() || f.amount_cents.is_some() || matches!(f.value.as_str(), "NO" | "SÍ")
    };
    assert!(
        payment.fields.iter().all(is_amount_or_answer),
        "only amounts and answers are values: {:?}",
        payment.fields
    );
}

// ---------------------------------------------------------------------------------------------
// Warnings
// ---------------------------------------------------------------------------------------------

#[test]
fn irregular_obligations_produce_one_warning_each_and_keep_the_document() {
    let parsed = parse(IRREGULAR);
    assert_eq!(parsed.pages, 4);
    let found = obligations(&parsed);
    let names: Vec<&str> = found.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "ISR retenciones por salarios",
            "Impuesto al Valor Agregado. Personas físicas",
            "Impuesto Especial sobre Producción y Servicios",
            "ISR retenciones por salarios"
        ],
        "the same subtitle on pages that are not consecutive is not one obligation"
    );

    let category = |category: &str| {
        parsed
            .warnings
            .iter()
            .filter(|w| w.split(':').next() == Some(category))
            .count()
    };
    assert_eq!(parsed.warnings.len(), 4, "{:?}", parsed.warnings);
    assert_eq!(category("structure"), 1);
    assert_eq!(category("obligations"), 1);
    assert_eq!(category("payment-detail"), 2);
    assert_eq!(category("header"), 0);
    assert_eq!(category("page-count"), 0);
}

#[test]
fn cells_that_fit_nothing_become_a_table_without_columns() {
    let parsed = parse(IRREGULAR);
    let salaries = &obligations(&parsed)[0];
    let determination = &salaries.sections[0];
    assert_eq!(determination.fields.len(), 1);
    assert_eq!(determination.tables.len(), 1);
    let table = &determination.tables[0];
    assert!(table.columns.is_empty());
    assert!(table.caption.is_none() && table.total.is_none());
    assert_eq!(table.rows.len(), 1);
    assert_eq!(cells(&table.rows[0]), ["1,000", "2,000", "3,000"]);
    assert!(parsed.warnings.iter().any(|w| w.starts_with("structure:")));
    // The payment block of that obligation is still typed.
    assert_eq!(amount(salaries, "cantidad_a_pagar"), Some(45_000));
}

#[test]
fn an_unknown_obligation_keeps_its_name_and_only_types_the_payment_block() {
    let parsed = parse(IRREGULAR);
    let unknown = &obligations(&parsed)[2];
    assert_eq!(unknown.sections.len(), 1);
    assert_eq!(unknown.sections[0].heading, "DETERMINACIÓN");
    assert_eq!(unknown.sections[0].fields[0].label, "IMPUESTO A CARGO");
    assert_eq!(
        unknown.sections[0].fields[0].key, None,
        "the determination is not typed"
    );
    assert_eq!(
        keys(unknown),
        [
            ("a_cargo", Some(20_000)),
            ("cantidad_a_pagar", Some(20_000))
        ]
    );
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.starts_with("obligations:") && !w.contains("Impuesto Especial")));
}

#[test]
fn an_obligation_without_a_payment_block_or_amount_to_pay_is_warned() {
    let parsed = parse(IRREGULAR);
    let found = obligations(&parsed);
    assert!(found[1].payment_detail.is_none());
    assert_eq!(amount(&found[1], "iva_causado"), Some(100_000));
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.starts_with("payment-detail:") && w.contains("no `DETALLE DEL PAGO` block")));

    let incomplete = found[3].payment_detail.as_ref().unwrap();
    assert_eq!(incomplete.fields.len(), 1);
    assert_eq!(keys(&found[3]), [("a_cargo", Some(10_000))]);
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.starts_with("payment-detail:") && w.contains("neither")));
}

#[test]
fn warnings_never_quote_the_document() {
    let parsed = parse(IRREGULAR);
    assert!(!parsed.warnings.is_empty());
    for warning in &parsed.warnings {
        for printed in [
            "XAXX010101000",
            "JUAN",
            "PEREZ",
            "250999",
            "Impuesto Especial",
            "IMPUESTO ESPECIAL",
            "Producción",
            "retenciones",
            "RETENCIONES",
            "Valor Agregado",
            "1,000",
            "2,000",
            "3,000",
        ] {
            assert!(!warning.contains(printed), "{warning:?} quotes {printed:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Serialization
// ---------------------------------------------------------------------------------------------

#[test]
fn a_parsed_declaration_serializes_and_round_trips() {
    for fixture in [CURRENT, LEGACY, LEGACY_TWO_COLUMN, IRREGULAR] {
        let parsed = parse(fixture);
        let value = serde_json::to_value(&parsed).unwrap();
        let back: ParsedDeclaration = serde_json::from_value(value).unwrap();
        assert_eq!(back, parsed);
    }

    let parsed = parse(CURRENT);
    let value = serde_json::to_value(&parsed).unwrap();
    assert_eq!(value["family"], "provisional");
    assert_eq!(value["layout"], "current");
    assert_eq!(value["document"], "declaration");
    assert_eq!(value["body"]["kind"], "declaration");
    assert_eq!(value["body"]["obligations"].as_array().unwrap().len(), 3);
    assert_eq!(
        value["body"]["obligations"][0]["code"],
        serde_json::Value::Null
    );
    assert_eq!(
        value["body"]["obligations"][0]["name"],
        "ISR personas físicas. Actividad empresarial y profesional"
    );
    let first = &value["body"]["obligations"][0]["key_figures"][0];
    assert_eq!(first["key"], "ingresos_mes");
    assert_eq!(first["amount_cents"], 22_000_000);
    assert_eq!(
        value["body"]["obligations"][0]["payment_detail"]["fields"][1]["label"],
        "PARTE ACTUALIZADA"
    );
    assert!(
        value["body"]["obligations"][0]["payment_detail"]["fields"][1]
            .get("amount_cents")
            .is_none(),
        "absent amounts are not serialized"
    );

    let history = "/body/obligations/0/sections/0/sections/1/histories/0";
    assert_eq!(
        value.pointer(&format!("{history}/concept")).unwrap(),
        "INGRESOS"
    );
    assert_eq!(
        value
            .pointer(&format!("{history}/rows/0/operation_number"))
            .unwrap(),
        "250999000201"
    );
    assert_eq!(
        value
            .pointer(&format!("{history}/rows/0/filed_on"))
            .unwrap(),
        "2025-02-27"
    );
    assert_eq!(
        value
            .pointer(&format!("{history}/rows/2/amount_cents"))
            .unwrap(),
        &serde_json::Value::Null
    );
    assert_eq!(
        value
            .pointer(&format!("{history}/rows/2/operation_number"))
            .unwrap(),
        &serde_json::Value::Null
    );
    assert_eq!(
        value.pointer(&format!("{history}/total_cents")).unwrap(),
        40_000_000
    );
}

// ---------------------------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------------------------

#[test]
fn a_document_missing_any_one_line_never_panics() {
    for fixture in [CURRENT, IRREGULAR, LEGACY, LEGACY_TWO_COLUMN] {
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
