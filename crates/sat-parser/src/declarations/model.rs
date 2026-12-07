//! The output model of [`parse_declaration`](super::parse_declaration).
//!
//! Money is `i64` centavos. SAT prints whole pesos almost everywhere (`3,912`, `$12,284`,
//! `(230)` for a negative), so most amounts are multiples of 100; the annual deductions table is
//! the exception. Dates and times carry no time zone in the source and are kept as naive values
//! in Mexico local time. Everything the typed fields do not cover is kept verbatim as
//! [`Field`]s and [`Table`]s, so nothing the document states is lost.

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

/// One parsed SAT declaration PDF.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedDeclaration {
    /// [`PARSER_VERSION`](super::PARSER_VERSION) of the parser that produced this value.
    pub parser_version: u32,
    pub family: Family,
    pub layout: Layout,
    pub document: DocumentKind,
    pub header: Header,
    pub body: Body,
    /// Pages of the PDF that carry text.
    pub pages: u32,
    /// Things that were not as expected. Never contain text from the document.
    pub warnings: Vec<String>,
}

/// The SAT application family a document belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Provisional or definitive monthly declaration (ISR, IVA, retentions…).
    Provisional,
    /// Annual declaration of personas físicas.
    Annual,
    /// DIOT, the informative declaration of operations with third parties.
    Diot,
}

/// Which SAT renderer produced the PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// The older "Declaraciones" application (nine-digit operation numbers, uppercase forms).
    Legacy,
    /// The current application (twelve-digit operation numbers).
    Current,
}

/// What the PDF is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    /// The declaration as filed.
    Declaration,
    /// Acuse de recibo.
    Acknowledgement,
    /// Información registrada de pagos de contribuciones federales.
    Payment,
    /// Formato para pago de contribuciones federales (annual installments).
    PaymentForm,
}

/// Facts printed in the block repeated at the top of every page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub rfc: Option<String>,
    pub name: Option<String>,
    /// Legacy declarations only.
    pub curp: Option<String>,
    /// `Normal` or `Complementaria`, as printed.
    pub declaration_type: Option<String>,
    /// For a complementaria: `Modificación de Obligaciones`, `Obligación no presentada`…
    pub complementary_type: Option<String>,
    /// `Mensual`… Absent in legacy declarations.
    pub periodicity: Option<String>,
    /// As printed: the month name (`Abril`) or `Del Ejercicio` for annual declarations.
    pub period: Option<String>,
    pub fiscal_year: Option<u16>,
    /// Mexico local time.
    pub filed_at: Option<NaiveDateTime>,
    pub medium: Option<String>,
    pub due_on: Option<NaiveDate>,
    /// Version of the SAT form (`16`, `5.9.10`…).
    pub form_version: Option<String>,
    /// Kept as text: it has 9 (legacy) or 12 (current) digits and is an identifier, not a number.
    /// For a payment form it is the `Documento:` of the first installment row.
    pub operation_number: String,
    /// Payments and payment forms: when SAT issued the PDF, Mexico local time.
    pub emitted_at: Option<NaiveDateTime>,
}

/// A label and the value printed next to it, verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub label: String,
    /// The value as printed (`12,000`, `(230)`, `NO`); empty when the label has none.
    pub value: String,
    /// `value` as centavos, when it is an amount (money printed with or without decimals, `(n)`
    /// negative). Absent for counts, answers and text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_cents: Option<i64>,
    /// Stable identifier of a key figure (`ingresos_total`, `cantidad_a_pagar`…), absent on
    /// fields that are only read verbatim. See `docs/declarations.md` for the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Field {
    pub(crate) fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            amount_cents: None,
            key: None,
        }
    }
}

/// A table printed in the document with its named columns.
///
/// Headers wrap over several lines and are joined; every row has one cell per column (blank
/// cells are empty strings) and wrapped cells are joined (an operation number split across two
/// lines is rebuilt). A table that continues on the next page, where SAT prints its header
/// again, is one table. Tables without a recognizable header keep their rows with no `columns`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// The text printed above the header (`SUMA DE FACTURAS EMITIDAS DE TIPO INGRESO…`).
    pub caption: Option<String>,
    pub columns: Vec<String>,
    pub rows: Vec<TableRow>,
    /// The `Total` row, when the table has one.
    pub total: Option<TableRow>,
}

/// A row of a [`Table`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    pub cells: Vec<String>,
    /// Label/value rows printed under this row before the table's header is repeated (the
    /// per-month amounts of the 12-month history).
    pub details: Vec<Field>,
}

/// A 12-month history table (`MES`, an amount, `ESTATUS`, `N° DE OPERACIÓN`, `FECHA`): what was
/// declared in earlier periods of the year and under which operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    pub caption: Option<String>,
    /// The header of the amount column (`INGRESOS`, `IMPUESTO A CARGO`, `MONTO`…).
    pub concept: String,
    pub rows: Vec<HistoryRow>,
    /// Centavos of the `Total` row, when it has one.
    pub total_cents: Option<i64>,
}

/// One month of a [`History`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRow {
    /// As printed (`ENERO`, `Enero`).
    pub month: String,
    /// Absent when the cell is blank (a period with no declaration).
    pub amount_cents: Option<i64>,
    /// As printed (`PRESENTADA-PAGADA`, `Presentada con pago en cero`, `NO PRESENTADA`).
    pub status: String,
    /// Operation number of the declaration of that month (9 or 12 digits); absent when it was
    /// not filed.
    pub operation_number: Option<String>,
    pub filed_on: Option<NaiveDate>,
    /// Label/value rows printed under this month (recargos, total de contribuciones…).
    pub details: Vec<Field>,
}

/// A titled part of a document: its heading, the label/value pairs and tables directly under it,
/// and the parts nested in it.
///
/// Level 1 is SAT's page-wide heading (`INGRESOS`, `DETERMINACIÓN`, `IVA ACREDITABLE`…, repeated
/// at the top of every page it spans: one section here). Deeper `sections` are the smaller
/// headings under it (`DETALLE DE INGRESOS COBRADOS DEL MES`, the annual `RESULTADO FISCAL`…).
/// Text printed before any heading is the section with an empty heading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub heading: String,
    pub fields: Vec<Field>,
    pub tables: Vec<Table>,
    pub histories: Vec<History>,
    pub sections: Vec<Section>,
}

impl Section {
    pub(crate) fn new(heading: impl Into<String>) -> Self {
        Self {
            heading: heading.into(),
            fields: Vec::new(),
            tables: Vec::new(),
            histories: Vec::new(),
            sections: Vec::new(),
        }
    }

    /// Whether nothing is printed in the section or in any section nested in it.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
            && self.tables.is_empty()
            && self.histories.is_empty()
            && self.sections.iter().all(Section::is_empty)
    }
}

/// `DETALLE DEL PAGO`: the amounts payable for one obligation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentDetail {
    /// SAT's concept code (`R122`, `R21`…), legacy declarations only.
    pub code: Option<String>,
    pub name: Option<String>,
    /// Every label/value row of the block, with `key` on `a_cargo`, `parte_actualizada`,
    /// `recargos`, `total_contribuciones`, `total_aplicaciones`, `cantidad_a_cargo`,
    /// `cantidad_a_pagar`, `a_favor`…
    pub fields: Vec<Field>,
}

/// What the document body contains, by kind of document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    Acknowledgement {
        concepts: Vec<PaymentConcept>,
        capture_line: Option<CaptureLine>,
        /// Base64 `Sello digital`.
        seal: Option<String>,
        /// Annual: the `INGRESOS QUE DECLARA` lines.
        income_types: Vec<String>,
        /// DIOT: the `Información que declara` rows, verbatim, in print order. A row that only
        /// introduces a group has an empty value.
        declared: Vec<Field>,
    },
    Payment {
        concepts: Vec<PaymentConcept>,
        capture_line: Option<CaptureLine>,
        bank_payment: Option<BankPayment>,
        seal: Option<String>,
    },
    PaymentForm {
        /// `ADR` (the SAT office), as printed.
        adr: Option<String>,
        /// `Número de Documento`.
        document_number: Option<String>,
        items: Vec<InstallmentItem>,
        total_updated: Option<i64>,
        total_to_pay: Option<i64>,
        /// `El (los) importe (s) se encuentra (n) actualizado(s) al`.
        updated_on: Option<NaiveDate>,
        capture_line: Option<CaptureLine>,
    },
    Declaration {
        obligations: Vec<ObligationSection>,
        /// Anything printed outside an obligation.
        extra_sections: Vec<Section>,
    },
    Annual {
        sections: Vec<Section>,
        /// The key figures of the declaration (`ingresos_acumulables`, `base_gravable`,
        /// `impuesto_a_cargo`…), read from `sections`.
        key_figures: Vec<Field>,
        /// `DETERMINACIÓN DEL PAGO ISR PERSONAS FÍSICAS`.
        payment_detail: Option<PaymentDetail>,
        /// The pre-loaded personal deductions (`DEDUCCIONES PERSONALES`), one group per kind of
        /// deduction. Their tables are not repeated in `sections`.
        personal_deductions: Vec<PersonalDeductions>,
    },
    Diot {
        /// `TOTALES`, `VALOR DE ACTOS O ACTIVIDADES`, `IVA ACREDITABLE`, `IVA NO ACREDITABLE`.
        totals: Vec<Section>,
        /// `DATOS ADICIONALES`.
        additional: Vec<Section>,
        /// `DATOS INFORMATIVOS` and anything else.
        informative: Vec<Section>,
        /// Key figures read from the sections (`valor_neto_actos_pagados`, `iva_pagado_acreditable`…).
        key_figures: Vec<Field>,
        /// `TOTAL DE OPERACIONES QUE RELACIONA`.
        operations: Option<u32>,
        /// The answer to `¿APLICASTE ESTÍMULOS FISCALES?`.
        applied_incentives: Option<bool>,
    },
}

/// The pre-loaded personal deductions of one kind (`HONORARIOS MÉDICOS, DENTALES Y GASTOS
/// HOSPITALARIOS`, `PAGOS POR SERVICIOS EDUCATIVOS (COLEGIATURAS)`…) of an annual declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalDeductions {
    /// The heading of the block, as printed.
    pub category: String,
    /// The answer to `¿ACEPTAS Y RECONOCES LA INFORMACIÓN PRECARGADA…?`.
    pub accepted: Option<bool>,
    pub items: Vec<PersonalDeduction>,
}

/// One row of the `RFC DEL EMISOR` / `MONTO DEDUCIBLE` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalDeduction {
    /// RFC of the third party that issued the invoices.
    pub issuer_rfc: String,
    /// Centavos: this table prints decimals (`1,500.00`).
    pub amount_cents: i64,
}

/// One `Concepto de pago` of an acuse or payment record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentConcept {
    /// The number printed in `Concepto de pago N`. Not dense: zero-amount concepts are omitted.
    pub index: u32,
    pub name: String,
    /// Legacy complementarias: the parenthesised `Complementaria de …` text, without parentheses.
    pub note: Option<String>,
    pub a_cargo: Option<i64>,
    pub parte_actualizada: Option<i64>,
    pub recargos: Option<i64>,
    pub subsidio_empleo: Option<i64>,
    pub a_favor: Option<i64>,
    pub cantidad_a_cargo: Option<i64>,
    pub cantidad_a_pagar: Option<i64>,
    /// Any other `label: amount` line of the concept (first-installment amounts…), verbatim.
    pub extra: Vec<Field>,
}

/// The `SECCIÓN LÍNEA DE CAPTURA` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureLine {
    /// 20 characters, printed in groups of four and returned without spaces.
    pub value: String,
    pub total_to_pay: Option<i64>,
    pub valid_until: Option<NaiveDate>,
}

/// `INFORMACIÓN DEL PAGO RECIBIDO EN LA INSTITUCIÓN DE CRÉDITO AUTORIZADA`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankPayment {
    pub institution: Option<String>,
    pub paid_on: Option<NaiveDate>,
    pub line: Option<String>,
    pub medium: Option<String>,
    pub amount: Option<i64>,
    /// The bank's `No. de Operación`, not the declaration's.
    pub bank_operation_number: Option<String>,
    pub payment_key: Option<String>,
}

/// A row of a payment form: one installment of an annual declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallmentItem {
    /// `Documento:`: the operation number of the annual declaration.
    pub document: String,
    /// `Parcialidad: n/N`.
    pub installment: Option<u32>,
    pub installments: Option<u32>,
    pub updated_amount: Option<i64>,
    pub amount_to_pay: Option<i64>,
}

/// What a declaration states about one obligation (`ISR retenciones por salarios`, `IVA`…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObligationSection {
    /// SAT's concept code (`R122`, `R21`, `R12`), legacy declarations only.
    pub code: Option<String>,
    /// As printed: the subtitle of the pages (current) or the `R…` heading of the payment
    /// block (legacy).
    pub name: String,
    /// The body of the obligation by heading, `DETALLE DEL PAGO` excluded.
    pub sections: Vec<Section>,
    /// The unambiguous figures, copied from `sections` and `payment_detail` with `key` set and
    /// `amount_cents` parsed: `ingresos_total`, `deducciones_total`, `base_gravable`,
    /// `impuesto_causado`, `pagos_anteriores`, `retenciones`, `impuesto_a_cargo`,
    /// `impuesto_a_favor`, `iva_causado`, `iva_acreditable`, `cantidad_a_pagar`… (the list is in
    /// `docs/declarations.md`).
    pub key_figures: Vec<Field>,
    pub payment_detail: Option<PaymentDetail>,
}
