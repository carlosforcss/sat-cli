use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Invoice {
    pub uuid: String,
    pub fiscal_id: String,
    pub issuer_tax_id: String,
    pub issuer_name: String,
    pub receiver_tax_id: String,
    pub receiver_name: String,
    pub issued_at: String,
    pub certified_at: String,
    pub total: String,
    pub invoice_type: String,
    pub invoice_status: String,
}

#[derive(Debug, Clone)]
pub enum InvoiceEvent {
    XmlDownloaded { invoice: Invoice, content: Vec<u8> },
    PdfDownloaded { invoice: Invoice, content: Vec<u8> },
    XmlDownloadFailed { invoice: Invoice, error: String },
    PdfDownloadFailed { invoice: Invoice, error: String },
    Skipped { invoice: Invoice },
}

#[async_trait]
pub trait InvoiceEventHandler: Send + Sync {
    async fn should_download(&self, _invoice: &Invoice) -> bool {
        true
    }
    async fn on_invoice_event(&self, event: InvoiceEvent);
}

pub type SharedInvoiceEventHandler = Arc<dyn InvoiceEventHandler>;

#[derive(Debug, Clone)]
pub enum CsfEvent {
    PdfDownloaded { content: Vec<u8> },
}

#[async_trait]
pub trait CsfEventHandler: Send + Sync {
    async fn on_csf_event(&self, event: CsfEvent);
}

pub type SharedCsfEventHandler = Arc<dyn CsfEventHandler>;

/// Kind of declaration, following the tabs of SAT's "Declaraciones" menu.
///
/// A kind can span several SAT applications (`DeclarationSource`); the crawler picks
/// them from the kind and the fiscal years.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeclarationKind {
    /// "Provisionales y definitivas": ISR/IVA/IEPS payments and withholdings, including
    /// RESICO, actividad empresarial y profesional, arrendamiento, and retenciones por
    /// salarios. Queries `Provisional` and `LegacyProvisional`.
    Provisional,
    /// "Declaraciones de plataformas tecnológicas": ISR/IVA payments and withholdings for
    /// income through digital platforms (fiscal years 2020+).
    DigitalPlatforms,
    /// "Anual": annual return of personas físicas, including RESICO, RIF, and REFIPRES.
    Annual,
    /// "Informativas" filed in the current platform: DIOT (2025+) and the concepts the
    /// application lists (operaciones relevantes, REFIPRES, DIEMSE, …).
    Informative,
}

impl DeclarationKind {
    pub const ALL: [Self; 4] = [
        Self::Provisional,
        Self::DigitalPlatforms,
        Self::Annual,
        Self::Informative,
    ];
}

/// SAT application a declaration was found in.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeclarationSource {
    /// Monthly/definitive declarations on the current platform (`pstcdypisr`, fiscal years 2022+).
    Provisional,
    /// Monthly/definitive declarations on the legacy DyP platform (`ptscdecprov`, fiscal years up to 2024).
    LegacyProvisional,
    /// Digital-platform payments and withholdings (`ptscpteweb/PlaTec`).
    DigitalPlatforms,
    /// Annual declarations for personas físicas (`anualpf`).
    Annual,
    /// Informative declarations such as DIOT (`pstcdi`, fiscal years 2025+).
    Informative,
}

/// Tax obligation a declaration covers, as SAT's "Consulta por obligación" names it,
/// e.g. `0161` "ISR personas físicas. Actividad empresarial y profesional". Identifies
/// the regime (RESICO, actividad empresarial, …) of a provisional declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Obligation {
    pub code: String,
    pub name: String,
}

/// Document SAT generates for a filed declaration.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeclarationDocument {
    /// The full declaration form ("Consulta de la declaración").
    Declaration,
    /// Acuse de recibo, including the línea de captura.
    Acknowledgement,
    /// "Declaraciones pagadas": the declaration with the bank payment section.
    /// Only declarations with a registered payment have one.
    Payment,
}

impl DeclarationDocument {
    pub const ALL: [Self; 3] = [Self::Declaration, Self::Acknowledgement, Self::Payment];
}

/// One downloadable declaration document as listed by SAT.
///
/// `(source, document, operation_number, part)` identifies a file; SAT's own
/// download file names are not unique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Declaration {
    pub kind: DeclarationKind,
    pub source: DeclarationSource,
    pub document: DeclarationDocument,
    /// SAT "número de operación".
    pub operation_number: u64,
    pub fiscal_year: i32,
    /// Period name as SAT shows it, e.g. `Diciembre` or `Del Ejercicio`.
    pub period: String,
    /// Periodicity as SAT shows it, e.g. `1-Mensual`; empty when SAT omits it.
    pub periodicity: String,
    /// `Normal`, `Complementaria`, `Parcialidad 2`, …
    pub declaration_type: String,
    /// Complementary subtype; empty for normal declarations.
    pub complementary_type: String,
    pub filed_on: Option<chrono::NaiveDate>,
    /// Línea de captura; empty when nothing was payable.
    pub capture_line: String,
    /// Additional document for the same operation (annual parcialidades 2, 3, …).
    pub part: Option<u8>,
    /// Informative declaration concept, e.g. `Declaración Informativa de Operaciones con Terceros (DIOT)`.
    pub concept: Option<String>,
    /// Obligations the declaration covers, from "Consulta por obligación". Filled for the
    /// applications that offer it (`Provisional`, `DigitalPlatforms`); empty otherwise.
    pub obligations: Vec<Obligation>,
}

#[derive(Debug, Clone)]
pub enum DeclarationEvent {
    PdfDownloaded {
        declaration: Declaration,
        content: Vec<u8>,
    },
    DownloadFailed {
        declaration: Declaration,
        error: String,
    },
    Skipped {
        declaration: Declaration,
    },
}

#[async_trait]
pub trait DeclarationEventHandler: Send + Sync {
    /// Return `false` to skip documents already present in the host's storage.
    async fn should_download(&self, _declaration: &Declaration) -> bool {
        true
    }
    async fn on_declaration_event(&self, event: DeclarationEvent);
}

pub type SharedDeclarationEventHandler = Arc<dyn DeclarationEventHandler>;
