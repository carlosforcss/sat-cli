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
    pub value: String,
    /// The heading of the part of the document the field is printed under, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl Field {
    pub(crate) fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            section: None,
        }
    }
}

/// A table printed in the document, as the text of every cell of every row, left to right.
/// Cells that are blank in the PDF are absent, so rows can have different lengths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub heading: Option<String>,
    pub rows: Vec<Vec<String>>,
}

/// A titled part of a document: its heading, the label/value pairs and the tables under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub heading: String,
    pub fields: Vec<Field>,
    pub tables: Vec<Table>,
}

/// `DETALLE DEL PAGO`: the amounts payable for one obligation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentDetail {
    /// SAT's concept code (`R122`, `R21`…), legacy declarations only.
    pub code: Option<String>,
    pub name: Option<String>,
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
        extra_sections: Vec<Section>,
    },
    Annual {
        sections: Vec<Section>,
        payment_detail: Option<PaymentDetail>,
    },
    Diot {
        totals: Vec<Section>,
        additional: Vec<Section>,
        informative: Vec<Section>,
    },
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
    pub code: Option<String>,
    pub name: String,
    pub fields: Vec<Field>,
    pub tables: Vec<Table>,
    pub payment_detail: Option<PaymentDetail>,
}
