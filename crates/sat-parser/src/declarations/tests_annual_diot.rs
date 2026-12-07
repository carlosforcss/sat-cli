//! Annual and DIOT declaration bodies.
//! End-to-end tests over synthetic positioned-line fixtures (`testdata/`). Every value is
//! invented; positions follow real SAT PDFs.

use super::*;
use crate::pdf::lines_from_fixture;
use chrono::NaiveDate;

const ANNUAL: &str = include_str!("testdata/declaration_annual.txt");
const ANNUAL_2025: &str = include_str!("testdata/declaration_annual_2025.txt");
const DIOT: &str = include_str!("testdata/declaration_diot.txt");
const DIOT_DENSE: &str = include_str!("testdata/declaration_diot_dense.txt");

const PERSONAL_DEDUCTIONS_WARNING: &str =
    "personal-deductions: a deductions table has a row that is not an RFC and an amount";

fn parse(fixture: &str) -> ParsedDeclaration {
    parse_lines(&lines_from_fixture(fixture)).unwrap()
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// The fixture without the rows from the first one containing `from` up to (not including) the
/// first following one containing `to`.
fn without_block(fixture: &str, from: &str, to: &str) -> String {
    let mut skipping = false;
    let mut kept = Vec::new();
    for row in fixture.lines() {
        if !skipping && row.contains(from) {
            skipping = true;
        }
        if skipping && row.contains(to) {
            skipping = false;
        }
        if !skipping {
            kept.push(row);
        }
    }
    assert!(!skipping, "`{to}` never closed the block");
    kept.join("\n")
}

fn without_rows_containing(fixture: &str, needle: &str) -> String {
    let kept: Vec<&str> = fixture
        .lines()
        .filter(|row| !row.contains(needle))
        .collect();
    assert!(
        kept.len() < fixture.lines().count(),
        "no row has `{needle}`"
    );
    kept.join("\n")
}

struct Annual<'a> {
    sections: &'a [Section],
    key_figures: &'a [Field],
    payment_detail: Option<&'a PaymentDetail>,
    personal_deductions: &'a [PersonalDeductions],
}

fn annual(parsed: &ParsedDeclaration) -> Annual<'_> {
    match &parsed.body {
        Body::Annual {
            sections,
            key_figures,
            payment_detail,
            personal_deductions,
        } => Annual {
            sections,
            key_figures,
            payment_detail: payment_detail.as_ref(),
            personal_deductions,
        },
        other => panic!("not an annual body: {other:?}"),
    }
}

struct Diot<'a> {
    totals: &'a [Section],
    additional: &'a [Section],
    informative: &'a [Section],
    key_figures: &'a [Field],
    operations: Option<u32>,
    applied_incentives: Option<bool>,
}

fn diot(parsed: &ParsedDeclaration) -> Diot<'_> {
    match &parsed.body {
        Body::Diot {
            totals,
            additional,
            informative,
            key_figures,
            operations,
            applied_incentives,
        } => Diot {
            totals,
            additional,
            informative,
            key_figures,
            operations: *operations,
            applied_incentives: *applied_incentives,
        },
        other => panic!("not a DIOT body: {other:?}"),
    }
}

fn headings(sections: &[Section]) -> Vec<&str> {
    sections
        .iter()
        .map(|section| section.heading.as_str())
        .collect()
}

fn section<'a>(sections: &'a [Section], heading: &str) -> &'a Section {
    sections
        .iter()
        .find(|section| section.heading == heading)
        .unwrap_or_else(|| panic!("no section `{heading}` in {:?}", headings(sections)))
}

fn field<'a>(section: &'a Section, label: &str) -> &'a Field {
    section
        .fields
        .iter()
        .find(|field| field.label == label)
        .unwrap_or_else(|| panic!("no field `{label}`"))
}

fn cells(row: &TableRow) -> Vec<&str> {
    row.cells.iter().map(String::as_str).collect()
}

fn labels(table: &Table) -> Vec<&str> {
    table.rows.iter().map(|row| row.cells[0].as_str()).collect()
}

/// `(key, centavos)` of every key figure, in print order.
fn keyed(fields: &[Field]) -> Vec<(&str, Option<i64>)> {
    fields
        .iter()
        .map(|field| {
            (
                field.key.as_deref().expect("a key figure has a key"),
                field.amount_cents,
            )
        })
        .collect()
}

fn amount_of(fields: &[Field], key: &str) -> Option<i64> {
    fields
        .iter()
        .find(|field| field.key.as_deref() == Some(key))
        .and_then(|field| field.amount_cents)
}

const ACTIVITY: &str = "ACTIVIDAD EMPRESARIAL Y SERVICIOS PROFESIONALES (HONORARIOS)";

// ---------------------------------------------------------------------------------------------
// Annual
// ---------------------------------------------------------------------------------------------

#[test]
fn reads_the_header_of_an_annual_declaration() {
    let parsed = parse(ANNUAL);
    assert_eq!(parsed.parser_version, PARSER_VERSION);
    assert_eq!(
        (parsed.family, parsed.layout, parsed.document),
        (Family::Annual, Layout::Current, DocumentKind::Declaration)
    );
    assert_eq!(parsed.pages, 9);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);

    let header = &parsed.header;
    assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(header.name.as_deref(), Some("JUAN PEREZ LOPEZ"));
    assert_eq!(header.declaration_type.as_deref(), Some("Normal"));
    assert_eq!(header.period.as_deref(), Some("Del Ejercicio"));
    assert_eq!(header.fiscal_year, Some(2024));
    assert_eq!(header.filed_at.unwrap().to_string(), "2025-05-08 10:48:00");
    assert_eq!(header.due_on, Some(date(2025, 4, 30)));
    assert_eq!(header.form_version.as_deref(), Some("5.9.10"));
    assert_eq!(header.operation_number, "250999000222");
    assert_eq!(header.periodicity, None);
}

#[test]
fn reads_the_header_whose_filing_label_wraps_around_the_operation_row() {
    let parsed = parse(ANNUAL_2025);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.pages, 2);
    let header = &parsed.header;
    assert_eq!(header.fiscal_year, Some(2025));
    assert_eq!(header.operation_number, "261999000333");
    assert_eq!(header.filed_at.unwrap().to_string(), "2026-04-28 10:08:00");
    assert_eq!(header.due_on, Some(date(2026, 4, 30)));
    assert_eq!(header.form_version.as_deref(), Some("5.10.15"));
    assert_eq!(header.period.as_deref(), Some("Del Ejercicio"));
}

#[test]
fn page_headings_repeated_at_page_tops_do_not_split_the_annual_sections() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    assert_eq!(
        headings(body.sections),
        [
            "DATOS DE NÓMINA",
            "DETERMINACIÓN DE LA NÓMINA A DEDUCIR",
            "SUBSIDIO PARA EL EMPLEO",
            ACTIVITY,
            "DEDUCCIONES PERSONALES",
            "DETERMINACIÓN DEL IMPUESTO",
            "DATOS INFORMATIVOS",
        ],
        "the payment block is not a section"
    );
    assert_eq!(
        headings(&section(body.sections, ACTIVITY).sections),
        [
            "DATOS INICIALES",
            "INGRESOS",
            "DEDUCCIONES AUTORIZADAS",
            "ESTÍMULOS FISCALES",
            "RESULTADO FISCAL",
            "PAGOS PROVISIONALES",
            "RETENCIONES DE ISR",
            "ESTADO DE POSICIÓN FINANCIERA",
        ],
        "each page-top repeat of a level-2 heading continues the open block"
    );
    assert_eq!(
        headings(&section(body.sections, "DATOS DE NÓMINA").sections),
        ["DATOS DE COMPROBANTES DE PAGO DE NÓMINA"]
    );
    assert_eq!(
        headings(&section(body.sections, "DETERMINACIÓN DE LA NÓMINA A DEDUCIR").sections),
        [
            "Sueldos y salarios",
            "Total de nómina por sueldos y salarios"
        ]
    );
}

#[test]
fn reads_the_payroll_data_tables_with_a_label_column() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let data = section(body.sections, "DATOS DE NÓMINA");
    let tables = &data.sections[0].tables;
    assert_eq!(tables.len(), 2);

    assert_eq!(tables[0].columns, ["", "Importe", "Núm. de trabajadores"]);
    assert_eq!(
        cells(&tables[0].rows[0]),
        ["TOTAL DE NÓMINA", "240,000", "3"]
    );

    assert_eq!(
        tables[1].columns,
        [
            "",
            "Importe",
            "ISR retenido",
            "ISR enterado",
            "Diferencia",
            "Núm. de trabajadores"
        ]
    );
    assert_eq!(
        cells(&tables[1].rows[0]),
        [
            "SUELDOS Y SALARIOS",
            "240,000",
            "18,000",
            "18,230",
            "(230)",
            "3"
        ]
    );
    assert_eq!(
        cells(&tables[1].rows[1]),
        ["ASIMILADOS A SALARIOS", "0", "0", "", "0", "0"],
        "a row with fewer values keeps the blank column"
    );
}

#[test]
fn reads_the_payroll_fields_with_wrapped_labels() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let payroll = section(body.sections, "DETERMINACIÓN DE LA NÓMINA A DEDUCIR");
    let exempt = field(payroll, "NÓMINA POR SUELDOS Y SALARIOS, EXENTA");
    assert_eq!(exempt.value, "24,000");
    assert_eq!(exempt.amount_cents, Some(2_400_000));
    assert_eq!(exempt.key, None);
    let to_deduct = field(payroll, "SUELDOS, SALARIOS Y ASIMILADOS A DEDUCIR");
    assert_eq!(to_deduct.key.as_deref(), Some("nomina_a_deducir"));
    assert_eq!(to_deduct.amount_cents, Some(24_000_000));
    assert_eq!(
        field(payroll, "NÓMINA DEDUCIBLE").key.as_deref(),
        Some("nomina_deducible")
    );
}

#[test]
fn reads_the_monthly_payroll_table_across_a_page_break() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let payroll = section(body.sections, "DETERMINACIÓN DE LA NÓMINA A DEDUCIR");
    let block = section(&payroll.sections, "Total de nómina por sueldos y salarios");
    assert!(block.histories.is_empty(), "ten columns are not a history");
    assert_eq!(
        block.tables.len(),
        1,
        "the repeated headers continue one table"
    );
    let table = &block.tables[0];
    assert_eq!(table.caption, None);
    assert_eq!(
        table.columns,
        [
            "MES",
            "TOTAL DE NÓMINA",
            "NÓMINA EXENTA",
            "ISR RETENIDO",
            "ISR ENTERADO",
            "DIFERENCIA",
            "NÚMERO DE TRABAJADORES",
            "ESTATUS",
            "N° DE OPERACIÓN",
            "FECHA DE PRESENTACIÓN"
        ]
    );
    assert_eq!(
        labels(table),
        [
            "ENERO",
            "FEBRERO",
            "MARZO",
            "ABRIL",
            "MAYO",
            "JUNIO",
            "JULIO",
            "AGOSTO",
            "SEPTIEMBRE",
            "OCTUBRE",
            "NOVIEMBRE",
            "DICIEMBRE"
        ]
    );

    // A status wrapped over three lines and an operation number wrapped onto two.
    assert_eq!(
        cells(&table.rows[0]),
        [
            "ENERO",
            "20,000",
            "2,000",
            "1,500",
            "1,500",
            "0",
            "3",
            "PRESENTADA CON PAGO EN CERO",
            "240999000111",
            "20/02/2024"
        ]
    );
    // The row cut by the page break: `CERO` is printed after the repeated header.
    assert_eq!(
        cells(&table.rows[4]),
        [
            "MAYO",
            "20,000",
            "2,000",
            "1,500",
            "1,500",
            "0",
            "3",
            "PRESENTADA CON PAGO EN CERO",
            "240999000515",
            "20/06/2024"
        ]
    );
    assert!(table.rows[4].details.is_empty());
    assert_eq!(table.rows[11].cells[7], "PRESENTADA PAGADA");
    assert_eq!(table.rows[11].cells[8], "240999001222");
    assert_eq!(table.rows[11].cells[9], "20/01/2025");
}

#[test]
fn the_monthly_payroll_rows_keep_the_details_printed_under_them() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let payroll = section(body.sections, "DETERMINACIÓN DE LA NÓMINA A DEDUCIR");
    let table = &section(&payroll.sections, "Total de nómina por sueldos y salarios").tables[0];

    let june = &table.rows[5];
    assert_eq!(
        cells(june),
        [
            "JUNIO",
            "20,000",
            "2,000",
            "1,520",
            "1,500",
            "20",
            "3",
            "PRESENTADA PAGADA",
            "240999000616",
            "20/07/2024"
        ]
    );
    let details: Vec<(&str, i64)> = june
        .details
        .iter()
        .map(|field| (field.label.as_str(), field.amount_cents.unwrap()))
        .collect();
    assert_eq!(
        details,
        [
            ("ISR A CARGO", 150_000),
            ("RECARGOS", 2_000),
            ("TOTAL DE CONTRIBUCIONES", 152_000)
        ]
    );
    // The header printed again before July does not start another table.
    assert_eq!(cells(&table.rows[6])[0..2], ["JULIO", "20,000"]);
    assert_eq!(table.rows[6].cells[7], "PRESENTADA CON PAGO EN CERO");
    assert!(table.rows[6].details.is_empty());

    let total = table.total.as_ref().expect("a Total row");
    assert_eq!(
        cells(total),
        ["Total", "240,000", "24,000", "18,020", "18,000", "20", "36", "", "", ""]
    );
    assert!(total.details.is_empty());

    // Fields printed after the Total row are not details of it.
    assert_eq!(
        field(
            section(&payroll.sections, "Total de nómina por sueldos y salarios"),
            "IMPORTE DE LA NÓMINA CONSIDERADA COMO POSIBLE DEDUCCIÓN, SOLO PERIODOS PAGADOS"
        )
        .amount_cents,
        Some(24_000_000)
    );
}

#[test]
fn reads_the_employment_subsidy_period_table() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let subsidy = section(body.sections, "SUBSIDIO PARA EL EMPLEO");
    assert_eq!(subsidy.fields.len(), 3);
    assert_eq!(subsidy.fields[0].label, "SUBSIDIO PAGADO EN NÓMINA");
    assert_eq!(subsidy.fields[0].value, "");
    assert_eq!(subsidy.fields[0].key, None);
    let available = field(subsidy, "TOTAL DE SUBSIDIO PARA EL EMPLEO DISPONIBLE");
    assert_eq!(available.amount_cents, Some(11_300));
    assert_eq!(available.key.as_deref(), Some("subsidio_disponible_total"));
    assert_eq!(
        field(subsidy, "SUBSIDIO DISPONIBLE PARA SU APLICACIÓN")
            .key
            .as_deref(),
        Some("subsidio_disponible")
    );

    let table = &subsidy.tables[0];
    assert_eq!(table.columns, ["PERIODO", "MONTO"]);
    assert_eq!(cells(&table.rows[0]), ["ENERO A JUNIO", "1,200"]);
    assert_eq!(cells(&table.rows[1]), ["JULIO A DICIEMBRE", "1,100"]);
    assert_eq!(cells(table.total.as_ref().unwrap()), ["Total", "2,300"]);
}

#[test]
fn reads_the_business_activity_blocks_with_their_fields() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let activity = section(body.sections, ACTIVITY);
    assert!(activity.fields.is_empty());
    let initial = section(&activity.sections, "DATOS INICIALES");
    assert_eq!(
        initial.fields[0].label,
        "¿LOS INGRESOS FUERON OBTENIDOS A TRAVÉS DE COPROPIEDAD O SOCIEDAD CONYUGAL?"
    );
    assert_eq!(initial.fields[0].value, "NO");
    assert_eq!(initial.fields[0].amount_cents, None);

    let income = section(&activity.sections, "INGRESOS");
    assert_eq!(
        income
            .fields
            .iter()
            .map(|f| (f.label.as_str(), f.amount_cents))
            .collect::<Vec<_>>(),
        [
            ("TOTAL DE INGRESOS", Some(125_000_000)),
            ("OTROS INGRESOS", None),
            ("INGRESOS ACUMULABLES", Some(125_000_000)),
        ]
    );
    let detail = section(&income.sections, "Detalle de ingresos");
    assert_eq!(detail.tables[0].columns, ["CONCEPTO", "MONTO DETALLADO"]);
    assert_eq!(
        cells(&detail.tables[0].rows[0]),
        [
            "INGRESOS TOTALES PROPIOS DE LA ACTIVIDAD NACIONALES",
            "1,250,000"
        ]
    );

    let deductions = section(&activity.sections, "DEDUCCIONES AUTORIZADAS");
    assert_eq!(
        field(deductions, "TOTAL DE DEDUCCIONES AUTORIZADAS").amount_cents,
        Some(100_000_000)
    );
    let breakdown = section(&deductions.sections, "Desglose de deducciones autorizadas.");
    assert_eq!(
        breakdown.tables[0].columns,
        ["TIPO DE DEDUCCIÓN", "CONCEPTO", "MONTO DETALLADO"]
    );
    assert_eq!(
        cells(&breakdown.tables[0].rows[1]),
        [
            "DEDUCCIÓN FISCAL DE INVERSIONES",
            "EQUIPO DE TRANSPORTE OTROS",
            "100,000"
        ]
    );

    let incentives = section(&activity.sections, "ESTÍMULOS FISCALES");
    assert_eq!(incentives.fields.len(), 2);
    assert_eq!(
        incentives.fields[0].label,
        "¿TIENES ESTÍMULOS FISCALES QUE NO HAYAS DEDUCIDO EN PAGOS PROVISIONALES?"
    );

    let result = section(&activity.sections, "RESULTADO FISCAL");
    assert_eq!(
        result
            .fields
            .iter()
            .map(|f| f.label.as_str())
            .collect::<Vec<_>>(),
        [
            "UTILIDAD FISCAL",
            "PTU PAGADA EN EL EJERCICIO",
            "PÉRDIDAS FISCALES DE EJERCICIOS ANTERIORES, APLICADAS EN EL EJERCICIO",
            "UTILIDAD GRAVABLE"
        ],
        "UTILIDAD GRAVABLE continues the block on the next page"
    );
    let ptu = section(&result.sections, "PTU pagada en el ejercicio");
    assert_eq!(ptu.fields.len(), 2);
    assert_eq!(
        ptu.fields[0].label,
        "PARTICIPACIÓN DE LOS TRABAJADORES EN LAS UTILIDADES. TOTAL"
    );

    let retentions = section(&activity.sections, "RETENCIONES DE ISR");
    assert_eq!(retentions.fields[0].amount_cents, Some(0));
}

#[test]
fn reads_the_provisional_declarations_of_the_income_block_as_a_history() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let activity = section(body.sections, ACTIVITY);
    let income = section(&activity.sections, "INGRESOS");
    let detail = section(&income.sections, "Detalle de declaraciones provisionales.");
    assert!(detail.tables.is_empty(), "a history is not a generic table");
    assert_eq!(detail.histories.len(), 1);
    let history = &detail.histories[0];
    assert_eq!(
        history.concept,
        "INGRESO OBTENIDO POR ACTIVIDAD EMPRESARIAL Y SERVICIOS PROFESIONALES (HONORARIOS)"
    );
    assert_eq!(history.caption, None);
    assert_eq!(history.total_cents, Some(125_000_000));
    assert_eq!(history.rows.len(), 12);

    let january = &history.rows[0];
    assert_eq!(january.month, "ENERO");
    assert_eq!(january.amount_cents, Some(10_000_000));
    assert_eq!(january.status, "PRESENTADA CON PAGO EN CERO");
    assert_eq!(january.operation_number.as_deref(), Some("570999001"));
    assert_eq!(january.filed_on, Some(date(2024, 2, 20)));
    assert!(january.details.is_empty());

    let march = &history.rows[2];
    assert_eq!(march.month, "MARZO");
    assert_eq!(march.status, "PRESENTADA PAGADA");
    assert_eq!(march.operation_number.as_deref(), Some("570999003"));
    assert_eq!(march.filed_on, Some(date(2024, 4, 20)));

    let december = &history.rows[11];
    assert_eq!(december.month, "DICIEMBRE");
    assert_eq!(december.amount_cents, Some(11_000_000));
    assert_eq!(december.filed_on, Some(date(2025, 1, 20)));
    let months: Vec<&str> = history.rows.iter().map(|r| r.month.as_str()).collect();
    assert_eq!(months[..3], ["ENERO", "FEBRERO", "MARZO"]);

    // The fields printed under the history stay with the detail block.
    assert_eq!(
        detail.fields[0].label,
        "TOTAL DE INGRESOS QUE SON CONSIDERADOS PARA EFECTOS DE ACUMULACIÓN, SÓLO PERIODOS PAGADOS"
    );
}

#[test]
fn reads_the_provisional_payments_history_with_zero_months() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let activity = section(body.sections, ACTIVITY);
    let payments = section(&activity.sections, "PAGOS PROVISIONALES");
    assert_eq!(
        payments
            .fields
            .iter()
            .map(|f| (f.label.as_str(), f.key.as_deref()))
            .collect::<Vec<_>>(),
        [
            (
                "PAGOS PROVISIONALES EFECTUADOS EN EL EJERCICIO",
                Some("pagos_provisionales")
            ),
            (
                "PAGOS PROVISIONALES QUE SE CONSIDERAN COMO ACREDITABLES, SÓLO PERIODOS PAGADOS",
                None
            ),
        ]
    );
    let history = &section(
        &payments.sections,
        "Detalle de declaraciones provisionales.",
    )
    .histories[0];
    assert_eq!(history.concept, "MONTO DEL PAGO PROVISIONAL");
    assert_eq!(history.total_cents, Some(2_000_000));
    assert_eq!(history.rows[0].amount_cents, Some(0));
    assert_eq!(history.rows[5].amount_cents, Some(0));
    assert_eq!(history.rows[6].month, "JULIO");
    assert_eq!(history.rows[6].amount_cents, Some(200_000));
    assert_eq!(
        history.rows[6].operation_number.as_deref(),
        Some("571999007")
    );
    assert_eq!(history.rows[11].amount_cents, Some(400_000));
}

#[test]
fn the_financial_position_tables_are_separate_tables() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let activity = section(body.sections, ACTIVITY);
    let position = section(&activity.sections, "ESTADO DE POSICIÓN FINANCIERA");
    assert_eq!(
        position
            .fields
            .iter()
            .map(|f| (f.label.as_str(), f.amount_cents, f.key.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("ACTIVO", Some(400_000_000), Some("activo")),
            ("PASIVO", Some(30_000_000), Some("pasivo")),
            ("CAPITAL", Some(370_000_000), Some("capital")),
        ]
    );
    assert_eq!(
        position.tables.len(),
        3,
        "each field is followed by its own table"
    );
    for table in &position.tables {
        assert_eq!(table.columns, ["CONCEPTO", "MONTO DETALLADO"]);
        assert!(table.total.is_none());
    }
    assert_eq!(
        labels(&position.tables[0]),
        [
            "EFECTIVO EN CAJA Y DEPÓSITOS EN INSTITUCIONES DE CRÉDITO",
            "CUENTAS Y DOCUMENTOS POR COBRAR",
            "TERRENOS"
        ]
    );
    assert_eq!(labels(&position.tables[1]), ["CONTRIBUCIONES POR PAGAR"]);
    assert_eq!(
        cells(&position.tables[2].rows[1]),
        ["UTILIDADES ACUMULADAS", "2,700,000"]
    );
}

#[test]
fn moves_the_personal_deductions_table_into_typed_deductions() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(body.personal_deductions.len(), 1);
    let group = &body.personal_deductions[0];
    assert_eq!(
        group.category,
        "HONORARIOS MÉDICOS, DENTALES Y GASTOS HOSPITALARIOS"
    );
    assert_eq!(group.accepted, Some(true));
    assert_eq!(
        group.items,
        [
            PersonalDeduction {
                issuer_rfc: "AAAA010101AB1".to_owned(),
                amount_cents: 150_000,
            },
            PersonalDeduction {
                issuer_rfc: "BBBB020202CD2".to_owned(),
                amount_cents: 230_050,
            },
        ],
        "this table prints decimals"
    );

    // The table is not repeated in the sections; the answer to the question stays.
    let personal = section(body.sections, "DEDUCCIONES PERSONALES");
    let block = &personal.sections[0];
    assert!(personal.tables.is_empty() && block.tables.is_empty());
    assert_eq!(block.fields.len(), 1);
    assert_eq!(block.fields[0].value, "SÍ");
    assert!(block.fields[0].label.starts_with("¿ACEPTAS Y RECONOCES"));
}

#[test]
fn a_deductions_answer_of_no_is_not_accepted() {
    let fixture = ANNUAL.replace(" | 182:SÍ", " | 182:NO");
    let parsed = parse(&fixture);
    assert_eq!(annual(&parsed).personal_deductions[0].accepted, Some(false));
}

#[test]
fn a_deductions_table_with_a_row_that_is_not_an_rfc_and_an_amount_stays_a_table() {
    let fixture = ANNUAL.replace("BBBB020202CD2", "SIN RFC");
    let parsed = parse(&fixture);
    assert_eq!(parsed.warnings, [PERSONAL_DEDUCTIONS_WARNING]);
    let body = annual(&parsed);
    assert_eq!(body.personal_deductions[0].accepted, Some(true));
    assert!(
        body.personal_deductions[0].items.is_empty(),
        "nothing of a table that does not parse is half-moved"
    );
    let block = &section(body.sections, "DEDUCCIONES PERSONALES").sections[0];
    assert_eq!(block.tables.len(), 1);
    assert_eq!(
        block.tables[0].columns,
        ["RFC DEL EMISOR", "MONTO DEDUCIBLE"]
    );
    assert_eq!(
        cells(&block.tables[0].rows[0]),
        ["AAAA010101AB1", "1,500.00"]
    );
    assert_eq!(cells(&block.tables[0].rows[1]), ["SIN RFC", "2,300.50"]);
}

#[test]
fn reads_the_annual_key_figures() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    assert_eq!(
        keyed(body.key_figures),
        [
            ("nomina_deducible", Some(24_000_000)),
            ("nomina_a_deducir", Some(24_000_000)),
            ("subsidio_disponible_total", Some(11_300)),
            ("subsidio_disponible", Some(11_300)),
            ("ingresos_total", Some(125_000_000)),
            ("ingresos_acumulables", Some(125_000_000)),
            ("deducciones_autorizadas", Some(100_000_000)),
            ("utilidad_fiscal", Some(25_000_000)),
            ("ptu_pagada", Some(0)),
            ("perdidas_aplicadas", Some(0)),
            ("utilidad_gravable", Some(25_000_000)),
            ("pagos_provisionales", Some(2_000_000)),
            ("isr_retenido_personas_morales", Some(0)),
            ("activo", Some(400_000_000)),
            ("pasivo", Some(30_000_000)),
            ("capital", Some(370_000_000)),
            ("isr_ingresos_acumulables", Some(25_000_000)),
            ("isr_deducciones_personales", Some(380_100)),
            ("isr_base_gravable", Some(24_619_900)),
            ("isr_tarifa_anual", Some(4_100_000)),
            ("isr_pagos_provisionales", Some(2_000_000)),
            ("isr_retenido", Some(0)),
            ("impuesto_a_cargo_ejercicio", Some(2_100_000)),
            ("a_cargo", Some(2_100_000)),
            ("parte_actualizada", None),
            ("recargos", Some(30_000)),
            ("total_contribuciones", Some(2_130_000)),
            ("cantidad_a_cargo", Some(2_130_000)),
            ("cantidad_a_pagar", Some(2_130_000)),
        ]
    );
    // The same label under two headings is two figures.
    assert_eq!(
        amount_of(body.key_figures, "ingresos_acumulables"),
        Some(125_000_000)
    );
    assert_eq!(
        amount_of(body.key_figures, "isr_ingresos_acumulables"),
        Some(25_000_000)
    );
    assert_eq!(
        amount_of(body.key_figures, "impuesto_a_favor_ejercicio"),
        None
    );
    // A key is set on the verbatim field too.
    let tax = section(body.sections, "DETERMINACIÓN DEL IMPUESTO");
    assert_eq!(
        field(tax, "IMPUESTO A CARGO DEL EJERCICIO").key.as_deref(),
        Some("impuesto_a_cargo_ejercicio")
    );
    assert_eq!(field(tax, "BASE GRAVABLE").amount_cents, Some(24_619_900));
}

#[test]
fn reads_the_annual_payment_block_as_a_payment_detail() {
    let parsed = parse(ANNUAL);
    let body = annual(&parsed);
    let detail = body.payment_detail.expect("a payment block");
    assert_eq!(detail.code, None);
    assert_eq!(detail.name.as_deref(), Some("ISR PERSONAS FÍSICAS"));
    let fields: Vec<(&str, &str, Option<i64>, Option<&str>)> = detail
        .fields
        .iter()
        .map(|f| {
            (
                f.label.as_str(),
                f.value.as_str(),
                f.amount_cents,
                f.key.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        fields,
        [
            ("A CARGO", "21,000", Some(2_100_000), Some("a_cargo")),
            ("PARTE ACTUALIZADA", "", None, Some("parte_actualizada")),
            ("RECARGOS", "300", Some(30_000), Some("recargos")),
            (
                "TOTAL DE CONTRIBUCIONES",
                "21,300",
                Some(2_130_000),
                Some("total_contribuciones")
            ),
            (
                "¿DESEA APLICAR ALGUNA COMPENSACIÓN O ESTÍMULO FISCAL?",
                "NO",
                None,
                None
            ),
            (
                "¿REALIZÓ EN LAS ÚLTIMAS 48 HORAS UN PAGO PARA ESTE CONCEPTO?",
                "NO",
                None,
                None
            ),
            (
                "CANTIDAD A CARGO",
                "21,300",
                Some(2_130_000),
                Some("cantidad_a_cargo")
            ),
            (
                "CANTIDAD A PAGAR",
                "21,300",
                Some(2_130_000),
                Some("cantidad_a_pagar")
            ),
        ]
    );
    // The question under DATOS INFORMATIVOS on the page before stays in its section.
    let informative = section(body.sections, "DATOS INFORMATIVOS");
    assert_eq!(informative.fields.len(), 4);
    assert_eq!(
        informative.fields[3].label,
        "¿TIENE ESQUEMAS FISCALES REPORTABLES QUE INFORMAR?"
    );
}

#[test]
fn a_declaration_without_a_payment_block_has_no_payment_detail_and_no_warning() {
    let parsed = parse(ANNUAL_2025);
    let body = annual(&parsed);
    assert!(body.payment_detail.is_none());
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(
        keyed(body.key_figures),
        [
            ("ingresos_total", Some(30_000_000)),
            ("ingresos_acumulables", Some(30_000_000)),
            ("deducciones_autorizadas", Some(31_000_000)),
            ("perdida_fiscal", Some(1_000_000)),
            ("utilidad_gravable", Some(0)),
            ("pagos_provisionales", Some(250_000)),
            ("isr_ingresos_acumulables", Some(0)),
            ("isr_deducciones_personales", Some(0)),
            ("isr_base_gravable", Some(0)),
            ("isr_tarifa_anual", Some(0)),
            ("isr_pagos_provisionales", Some(250_000)),
            ("isr_retenido", Some(0)),
            ("impuesto_a_favor_ejercicio", Some(250_000)),
        ]
    );
    assert_eq!(
        amount_of(body.key_figures, "impuesto_a_cargo_ejercicio"),
        None
    );
    assert!(body.personal_deductions.is_empty());
    let table = &section(body.sections, "DATOS DE NÓMINA").sections[0].tables[0];
    assert_eq!(cells(&table.rows[0]), ["TOTAL DE NÓMINA", "0", "0"]);

    // The same holds for a full declaration whose payment block is removed.
    let without_payment = without_block(ANNUAL, "DETERMINACIÓN DEL PAGO", "Hoja 9 de 9");
    let parsed = parse(&without_payment);
    let body = annual(&parsed);
    assert!(body.payment_detail.is_none());
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(amount_of(body.key_figures, "cantidad_a_pagar"), None);
    assert_eq!(amount_of(body.key_figures, "a_cargo"), None);
    assert_eq!(
        amount_of(body.key_figures, "impuesto_a_cargo_ejercicio"),
        Some(2_100_000)
    );
}

#[test]
fn cells_that_fit_nothing_become_a_table_without_columns_and_a_structure_warning() {
    let extra = "\n2 600 6 | 44:1,000 | 200:2,000 | 300:3,000";
    for (fixture, last_heading) in [
        (format!("{ANNUAL_2025}{extra}"), "DATOS INFORMATIVOS"),
        (
            format!("{DIOT_DENSE}{}", extra.replace("2 600", "2 560")),
            "DATOS INFORMATIVOS",
        ),
    ] {
        let parsed = parse(&fixture);
        assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
        assert!(parsed.warnings[0].starts_with("structure:"));
        let sections = match &parsed.body {
            Body::Annual { sections, .. } => sections.clone(),
            Body::Diot { informative, .. } => informative.clone(),
            other => panic!("{other:?}"),
        };
        let last = sections.last().unwrap();
        assert_eq!(last.heading, last_heading);
        assert_eq!(last.tables.len(), 1);
        assert!(last.tables[0].columns.is_empty());
        assert_eq!(cells(&last.tables[0].rows[0]), ["1,000", "2,000", "3,000"]);
        for value in ["1,000", "2,000", "3,000"] {
            assert!(
                !parsed.warnings[0].contains(value),
                "{}",
                parsed.warnings[0]
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// DIOT
// ---------------------------------------------------------------------------------------------

const RENDERERS: [(&str, &str); 2] = [("10.2 pt", DIOT), ("6.5 pt", DIOT_DENSE)];

#[test]
fn reads_the_header_of_a_diot_in_both_renderers() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        assert!(
            parsed.warnings.is_empty(),
            "{renderer}: {:?}",
            parsed.warnings
        );
        assert_eq!(
            (parsed.family, parsed.layout, parsed.document),
            (Family::Diot, Layout::Current, DocumentKind::Declaration),
            "{renderer}"
        );
        let header = &parsed.header;
        assert_eq!(header.rfc.as_deref(), Some("XAXX010101000"), "{renderer}");
        assert_eq!(header.name.as_deref(), Some("JUAN PEREZ LOPEZ"));
        assert_eq!(header.declaration_type.as_deref(), Some("Normal"));
        assert_eq!(header.periodicity.as_deref(), Some("Mensual"));
        assert_eq!(header.period.as_deref(), Some("Junio"));
        assert_eq!(header.fiscal_year, Some(2026));
        assert_eq!(header.filed_at.unwrap().to_string(), "2026-07-30 09:10:00");
        assert_eq!(header.medium.as_deref(), Some("Internet"));
        assert_eq!(header.form_version.as_deref(), Some("2"));
        assert_eq!(header.operation_number, "260999000444");
        assert_eq!(header.due_on, None);
    }
    assert_eq!(parse(DIOT).pages, 3);
    assert_eq!(parse(DIOT_DENSE).pages, 2);
}

#[test]
fn classifies_the_diot_sections_and_reads_the_operations_and_the_answer() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        let body = diot(&parsed);
        assert_eq!(
            headings(body.totals),
            [
                "TOTALES",
                "VALOR DE ACTOS O ACTIVIDADES",
                "IVA ACREDITABLE",
                "IVA NO ACREDITABLE"
            ],
            "{renderer}: headings repeated at page tops are one section"
        );
        assert_eq!(headings(body.additional), ["DATOS ADICIONALES"]);
        assert_eq!(headings(body.informative), ["DATOS INFORMATIVOS"]);
        assert_eq!(body.operations, Some(12), "{renderer}");
        let operations = field(&body.totals[0], "TOTAL DE OPERACIONES QUE RELACIONA");
        assert_eq!(operations.value, "12");
        assert_eq!(operations.amount_cents, None, "a count is not money");
        assert_eq!(body.applied_incentives, Some(false), "{renderer}");
        let question = field(&body.informative[0], "¿APLICASTE ESTÍMULOS FISCALES?");
        assert_eq!(question.value, "NO");
        assert_eq!(question.amount_cents, None);
    }
}

#[test]
fn reads_the_value_table_with_a_wrapped_header_and_wrapped_row_labels() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        let body = diot(&parsed);
        let value = section(body.totals, "VALOR DE ACTOS O ACTIVIDADES");
        assert_eq!(value.tables.len(), 1, "{renderer}");
        let table = &value.tables[0];
        assert_eq!(
            table.columns,
            [
                "",
                "VALOR TOTAL DE ACTOS O ACTIVIDADES PAGADAS",
                "DEVOLUCIONES, DESCUENTOS Y BONIFICACIONES",
                "VALOR NETO DE ACTOS O ACTIVIDADES",
                "IVA PAGADO"
            ],
            "{renderer}"
        );
        assert!(table.total.is_none());
        assert_eq!(
            labels(table),
            [
                "ACTOS O ACTIVIDADES PAGADOS EN LA REGIÓN FRONTERIZA NORTE",
                "ACTOS O ACTIVIDADES PAGADOS EN LA REGIÓN FRONTERIZA SUR",
                "TOTAL DE ACTOS O ACTIVIDADES PAGADOS EN LA REGIÓN FRONTERIZA",
                "ACTOS O ACTIVIDADES TOTALES PAGADOS A LA TASA DEL 16% DE IVA",
                "TOTAL DEL IMPUESTO AL VALOR AGREGADO SIN INCLUIR IMPORTACIONES",
                "ACTOS O ACTIVIDADES PAGADOS EN LA IMPORTACIÓN POR ADUANA DE BIENES TANGIBLES A LA TASA DEL 16% DE IVA",
                "ACTOS O ACTIVIDADES PAGADOS EN LA IMPORTACIÓN DE BIENES INTANGIBLES Y SERVICIOS A LA TASA DEL 16% DE IVA",
                "SUMA DEL IMPUESTO AL VALOR AGREGADO INCLUYENDO IMPORTACIONES",
            ],
            "{renderer}: labels of 3 to 6 lines are joined"
        );
        assert_eq!(cells(&table.rows[0])[1..], ["0", "0", "0", "0"]);
        assert_eq!(
            cells(&table.rows[3])[1..],
            ["120,000", "1,000", "119,000", "19,040"],
            "{renderer}"
        );
        assert_eq!(
            cells(&table.rows[4])[1..],
            ["", "", "", "19,040"],
            "{renderer}: a row with one value keeps the blank columns"
        );
        assert_eq!(cells(&table.rows[7])[1..], ["", "", "", "19,040"]);
    }
}

#[test]
fn the_iva_acreditable_rows_follow_a_header_printed_on_the_previous_page() {
    // 10.2 pt renderer: the header is the last thing on page 1 and the rows start on page 2,
    // after the repeated two-line title and the repeated heading.
    let on_page_one = |needle: &str| {
        DIOT.lines()
            .any(|row| row.starts_with("1 ") && row.contains(needle))
    };
    assert!(on_page_one("EXCLUSIVAMENTE DE"));
    assert!(!on_page_one("46:MONTO DEL IVA PAGADO"));
    assert!(DIOT
        .lines()
        .any(|row| row.starts_with("2 ") && row.contains("OPERACIONES CON TERCEROS (DIOT)")));

    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        assert!(
            !parsed.warnings.iter().any(|w| w.starts_with("structure:")),
            "{renderer}: {:?}",
            parsed.warnings
        );
        let body = diot(&parsed);
        let iva = section(body.totals, "IVA ACREDITABLE");
        assert_eq!(iva.tables.len(), 1, "{renderer}");
        let table = &iva.tables[0];
        assert_eq!(
            table.columns,
            [
                "",
                "EXCLUSIVAMENTE DE ACTIVIDADES GRAVADAS",
                "ASOCIADO A ACTIVIDADES POR LAS CUALES SE APLICÓ UNA PROPORCIÓN",
                "IVA ACREDITABLE"
            ]
        );
        assert_eq!(table.rows.len(), 8, "{renderer}");
        assert_eq!(
            cells(&table.rows[0]),
            [
                "MONTO DEL IVA PAGADO ACREDITABLE EN LA REGIÓN FRONTERIZA NORTE",
                "0",
                "0",
                "0"
            ]
        );
        assert_eq!(
            cells(&table.rows[3]),
            [
                "MONTO DEL IVA PAGADO (ACREDITABLE A LA TASA DEL 16%)",
                "19,040",
                "0",
                "19,040"
            ]
        );
        assert_eq!(
            cells(&table.rows[7]),
            [
                "SUMA DEL IVA PAGADO (IVA ACREDITABLE INCLUYENDO IMPORTACIONES)",
                "19,040",
                "0",
                "19,040"
            ]
        );
    }
}

#[test]
fn reads_the_iva_no_acreditable_table() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        let body = diot(&parsed);
        let table = &section(body.totals, "IVA NO ACREDITABLE").tables[0];
        assert_eq!(
            table.columns,
            [
                "",
                "ASOCIADO A ACTIVIDADES POR LAS CUALES SE APLICÓ UNA PROPORCIÓN",
                "ASOCIADO A QUE NO CUMPLE CON REQUISITOS",
                "ASOCIADO A ACTIVIDADES EXENTAS",
                "ASOCIADO A ACTIVIDADES NO OBJETO",
                "TOTAL"
            ],
            "{renderer}"
        );
        assert_eq!(table.rows.len(), 6, "{renderer}");
        assert!(
            table.total.is_none(),
            "the row labels do not start a Total row"
        );
        assert_eq!(
            cells(&table.rows[0]),
            [
                "MONTO DEL IVA PAGADO NO ACREDITABLE EN LA REGIÓN FRONTERIZA NORTE",
                "0",
                "0",
                "0",
                "0",
                "0"
            ]
        );
        assert_eq!(
            cells(&table.rows[5]),
            [
                "SUMA DEL IVA PAGADO (NO ACREDITABLE INCLUYENDO IMPORTACIONES)",
                "0",
                "0",
                "0",
                "250",
                "250"
            ]
        );
    }
}

#[test]
fn reads_the_additional_data_with_labels_wrapped_over_up_to_three_lines() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        let body = diot(&parsed);
        let additional = &body.additional[0];
        assert!(additional.tables.is_empty(), "{renderer}");
        let fields: Vec<(&str, i64, &str)> = additional
            .fields
            .iter()
            .map(|f| {
                (
                    f.label.as_str(),
                    f.amount_cents.unwrap(),
                    f.key.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            fields,
            [
                ("IVA RETENIDO POR EL CONTRIBUYENTE:", 20_000, "iva_retenido"),
                (
                    "VALOR DE LOS ACTOS O ACTIVIDADES PAGADOS EN LA IMPORTACIÓN DE BIENES Y SERVICIOS POR LOS QUE NO SE PAGARÁ EL IVA (EXENTOS):",
                    0,
                    "actos_exentos_importacion"
                ),
                (
                    "VALOR DE LOS ACTOS O ACTIVIDADES PAGADOS POR LOS QUE NO SE PAGARÁ EL IVA (EXENTOS):",
                    100_000,
                    "actos_exentos"
                ),
                (
                    "VALOR DE LOS DEMÁS ACTOS O ACTIVIDADES PAGADOS A LA TASA DEL 0% DE IVA:",
                    150_000,
                    "actos_tasa_0"
                ),
                (
                    "ACTOS O ACTIVIDADES NO OBJETO DEL IVA REALIZADOS EN TERRITORIO NACIONAL:",
                    3_500_000,
                    "actos_no_objeto_nacional"
                ),
                (
                    "ACTOS O ACTIVIDADES NO OBJETO DEL IVA POR NO CONTAR CON ESTABLECIMIENTO EN TERRITORIO NACIONAL:",
                    0,
                    "actos_no_objeto_sin_establecimiento"
                ),
            ],
            "{renderer}"
        );
    }
}

#[test]
fn reads_the_diot_key_figures_in_both_renderers() {
    let expected = [
        ("actos_16_valor_total", Some(12_000_000)),
        ("actos_16_devoluciones", Some(100_000)),
        ("actos_16_valor_neto", Some(11_900_000)),
        ("actos_16_iva_pagado", Some(1_904_000)),
        ("iva_pagado_sin_importaciones", Some(1_904_000)),
        ("iva_pagado_total", Some(1_904_000)),
        ("iva_acreditable_total", Some(1_904_000)),
        ("iva_no_acreditable_total", Some(25_000)),
        ("iva_retenido", Some(20_000)),
        ("actos_exentos_importacion", Some(0)),
        ("actos_exentos", Some(100_000)),
        ("actos_tasa_0", Some(150_000)),
        ("actos_no_objeto_nacional", Some(3_500_000)),
        ("actos_no_objeto_sin_establecimiento", Some(0)),
    ];
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(fixture);
        let body = diot(&parsed);
        assert_eq!(keyed(body.key_figures), expected, "{renderer}");
        // Figures read from tables are labeled `row / column` and keep the printed text.
        let neto = body
            .key_figures
            .iter()
            .find(|f| f.key.as_deref() == Some("actos_16_valor_neto"))
            .unwrap();
        assert_eq!(
            neto.label,
            "ACTOS O ACTIVIDADES TOTALES PAGADOS A LA TASA DEL 16% DE IVA / VALOR NETO DE ACTOS O ACTIVIDADES"
        );
        assert_eq!(neto.value, "119,000");
    }
}

#[test]
fn both_diot_renderers_give_the_same_typed_result_for_equal_content() {
    let wide = parse(DIOT);
    let dense = parse(DIOT_DENSE);
    assert_eq!(wide.header, dense.header);
    assert_eq!(wide.body, dense.body);
    assert_ne!(wide.pages, dense.pages, "the pagination differs");
}

#[test]
fn reads_a_positive_answer_to_the_incentives_question() {
    for (renderer, fixture) in RENDERERS {
        let answered = fixture.replace(" | 219:NO", " | 219:SÍ");
        assert_ne!(answered, fixture);
        let parsed = parse(&answered);
        assert!(
            parsed.warnings.is_empty(),
            "{renderer}: {:?}",
            parsed.warnings
        );
        let body = diot(&parsed);
        assert_eq!(body.applied_incentives, Some(true), "{renderer}");
        assert_eq!(body.informative[0].fields[0].value, "SÍ");
    }
}

#[test]
fn warns_without_quoting_when_the_operations_total_is_missing() {
    for (renderer, fixture) in RENDERERS {
        let parsed = parse(&without_rows_containing(
            fixture,
            "TOTAL DE OPERACIONES QUE RELACIONA",
        ));
        let body = diot(&parsed);
        assert_eq!(body.operations, None, "{renderer}");
        assert_eq!(
            parsed.warnings.len(),
            1,
            "{renderer}: {:?}",
            parsed.warnings
        );
        assert!(parsed.warnings[0].starts_with("totals:"));
        // The figures of the other sections are still read.
        assert_eq!(
            amount_of(body.key_figures, "iva_pagado_total"),
            Some(1_904_000)
        );
    }
}

#[test]
fn warnings_never_quote_the_document() {
    // A table that does not parse, a row that fits nothing and a missing filing date.
    let annual = ANNUAL
        .replace("BBBB020202CD2", "SIN RFC")
        .replace("08/05/2025 10:48", "99/99/2025 10:48");
    let annual = format!("{annual}\n9 600 6 | 44:1,111 | 200:2,222 | 300:3,333");
    let parsed = parse(&annual);
    let categories: Vec<&str> = parsed
        .warnings
        .iter()
        .map(|w| w.split(':').next().unwrap())
        .collect();
    for category in ["personal-deductions", "structure", "header"] {
        assert!(categories.contains(&category), "{categories:?}");
    }
    let diot = without_rows_containing(DIOT_DENSE, "TOTAL DE OPERACIONES QUE RELACIONA");
    let parsed_diot = parse(&diot);
    for warning in parsed.warnings.iter().chain(&parsed_diot.warnings) {
        for value in [
            "XAXX",
            "JUAN",
            "SIN RFC",
            "AAAA",
            "BBBB",
            "1,111",
            "2,222",
            "3,333",
            "2,300",
            "2509990",
            "2609990",
            "08/05/2025",
        ] {
            assert!(!warning.contains(value), "{warning}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Round trip and robustness
// ---------------------------------------------------------------------------------------------

#[test]
fn serde_round_trips_an_annual_and_a_diot_declaration() {
    for fixture in [ANNUAL, ANNUAL_2025, DIOT, DIOT_DENSE] {
        let parsed = parse(fixture);
        let json = serde_json::to_value(&parsed).unwrap();
        let again: ParsedDeclaration = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(again, parsed);
        assert_eq!(serde_json::to_value(&again).unwrap(), json);
    }
    let json = serde_json::to_value(parse(ANNUAL)).unwrap();
    assert_eq!(json["body"]["kind"], "annual");
    assert_eq!(json["body"]["personal_deductions"][0]["accepted"], true);
    assert_eq!(
        json["body"]["personal_deductions"][0]["items"][1]["amount_cents"],
        230_050
    );
    let json = serde_json::to_value(parse(DIOT)).unwrap();
    assert_eq!(json["body"]["kind"], "diot");
    assert_eq!(json["body"]["operations"], 12);
    assert_eq!(json["body"]["applied_incentives"], false);
}

#[test]
fn a_document_missing_any_one_line_never_panics() {
    for fixture in [ANNUAL, ANNUAL_2025, DIOT, DIOT_DENSE] {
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
