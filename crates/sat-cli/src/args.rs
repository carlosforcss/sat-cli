use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use sat_crawler::{
    CrawlerFilters, DeclarationDocument, DeclarationFilters, DeclarationKind, InvoiceDirection,
    InvoiceLookup, LoginType,
};
use sat_mass_download::MassDownloadService;

#[derive(Parser)]
#[command(name = "sat-cli")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    Crawl {
        #[command(subcommand)]
        subcommand: CrawlCommands,
    },
    /// Use SAT Descarga Masiva v1.5 with e.firma credentials.
    MassDownload {
        #[command(subcommand)]
        subcommand: MassDownloadCommands,
    },
    /// Read the public fiscal data behind a Constancia de Situación Fiscal (no credentials).
    Csf {
        #[command(subcommand)]
        subcommand: CsfCommands,
    },
    /// Ask SAT whether a CFDI is live or cancelled (public status service, no credentials).
    CfdiStatus(CfdiStatusArgs),
    /// Read SAT declaration PDFs (declarations, acuses de recibo, payment records) offline.
    Declarations {
        #[command(subcommand)]
        subcommand: DeclarationsCommands,
    },
    /// Parse a CFDI or CFDI de Retenciones XML file, or all XML files in a directory, and
    /// output JSON. The document kind is detected from the root element.
    Parse {
        /// Path to a .xml file or a directory containing .xml files.
        path: String,
        /// Output compact JSON instead of pretty JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Save SAT credentials interactively.
    Config,
    /// Check environment and saved configuration.
    Doctor,
}

#[derive(Debug, Clone, Args)]
pub struct MassDownloadCredentialArgs {
    /// Override the saved e.firma private-key passphrase.
    #[arg(long)]
    pub password: Option<String>,
    /// Override the saved e.firma certificate path.
    #[arg(long)]
    pub crt: Option<String>,
    /// Override the saved e.firma private-key path.
    #[arg(long)]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum MassDownloadDirection {
    Issued,
    Received,
    #[default]
    Both,
}

/// SAT Descarga Masiva document family.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum MassDownloadServiceArg {
    /// CFDI (facturas).
    #[default]
    Cfdi,
    /// CFDI de Retenciones e Información de Pagos.
    Retentions,
}

impl From<MassDownloadServiceArg> for MassDownloadService {
    fn from(value: MassDownloadServiceArg) -> Self {
        match value {
            MassDownloadServiceArg::Cfdi => Self::Cfdi,
            MassDownloadServiceArg::Retentions => Self::Retentions,
        }
    }
}

#[derive(Debug, Args)]
pub struct MassDownloadRequestArgs {
    #[command(flatten)]
    pub credentials: MassDownloadCredentialArgs,
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    pub start_date: chrono::NaiveDate,
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    pub end_date: Option<chrono::NaiveDate>,
    #[arg(long, value_enum, default_value_t)]
    pub direction: MassDownloadDirection,
    /// Document family to request; saved with the request record.
    #[arg(long, value_enum, default_value_t)]
    pub service: MassDownloadServiceArg,
}

#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("target")
        .required(true)
        .multiple(false)
        .args(["request_id", "all"])
))]
pub struct MassDownloadStatusArgs {
    #[command(flatten)]
    pub credentials: MassDownloadCredentialArgs,
    pub request_id: Option<String>,
    #[arg(long)]
    pub all: bool,
    /// With a request ID, require the request to belong to this service; with `--all`,
    /// refresh only this service's requests. The saved service is always used.
    #[arg(long, value_enum)]
    pub service: Option<MassDownloadServiceArg>,
}

#[derive(Debug, Args)]
pub struct MassDownloadDownloadArgs {
    #[command(flatten)]
    pub credentials: MassDownloadCredentialArgs,
    pub request_id: String,
    /// Require the request to belong to this service. The saved service is always used.
    #[arg(long, value_enum)]
    pub service: Option<MassDownloadServiceArg>,
}

#[derive(Debug, Subcommand)]
pub enum MassDownloadCommands {
    /// Submit one request per selected direction.
    Request(MassDownloadRequestArgs),
    /// List every locally recorded request without loading credentials.
    List,
    /// Refresh one request or every nonterminal request for the active RFC.
    Status(MassDownloadStatusArgs),
    /// Verify and download every pending package for a finished request.
    Download(MassDownloadDownloadArgs),
}

#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("source")
        .required(true)
        .multiple(false)
        .args(["pdf", "rfc"])
))]
pub struct CsfScrapeArgs {
    /// Path to a CSF PDF; its RFC and idCIF are read from the PDF text.
    #[arg(long)]
    pub pdf: Option<String>,
    /// RFC of the taxpayer.
    #[arg(long, requires = "id_cif")]
    pub rfc: Option<String>,
    /// idCIF printed on the CSF.
    #[arg(long = "id-cif", requires = "rfc")]
    pub id_cif: Option<String>,
    /// Output compact JSON instead of pretty JSON.
    #[arg(long)]
    pub compact: bool,
}

#[derive(Debug, Args)]
pub struct CfdiStatusArgs {
    /// RFC of the issuer (Emisor).
    #[arg(long)]
    pub issuer: String,
    /// RFC of the receiver (Receptor).
    #[arg(long)]
    pub receiver: String,
    /// The CFDI's Total; SAT compares it by value (`100` matches `100.00`).
    #[arg(long)]
    pub total: String,
    /// Folio Fiscal (UUID).
    #[arg(long)]
    pub uuid: String,
    /// Output compact JSON instead of pretty JSON.
    #[arg(long)]
    pub compact: bool,
}

#[derive(Debug, Args)]
pub struct CsfParsePdfArgs {
    /// Path to a Constancia de Situación Fiscal PDF.
    pub file: String,
    /// Output compact JSON instead of pretty JSON.
    #[arg(long)]
    pub compact: bool,
}

#[derive(Debug, Subcommand)]
pub enum CsfCommands {
    /// Fetch the taxpayer data SAT publishes for an RFC and idCIF, or for a CSF PDF, as JSON.
    Scrape(CsfScrapeArgs),
    /// Read everything a CSF PDF states (identity, address, activities, regimes, obligations)
    /// as JSON, offline.
    ParsePdf(CsfParsePdfArgs),
}

#[derive(Debug, Args)]
pub struct DeclarationsParseArgs {
    /// Path to a declaration PDF or a directory containing .pdf files.
    pub path: String,
    /// Output compact JSON instead of pretty JSON (directories always print one compact JSON
    /// line per file).
    #[arg(long)]
    pub compact: bool,
}

#[derive(Debug, Subcommand)]
pub enum DeclarationsCommands {
    /// Parse a declaration, acuse de recibo, payment record or payment form PDF (or every PDF in
    /// a directory) into JSON: `{"file": …, "result": …}` on stdout; failures as
    /// `{"file": …, "error": …}` on stderr, with a non-zero exit status.
    Parse(DeclarationsParseArgs),
}

#[derive(Parser)]
pub struct CrawlArgs {
    #[arg(long)]
    pub username: Option<String>,
    #[arg(long)]
    pub password: Option<String>,
    #[arg(long)]
    pub crt: Option<String>,
    #[arg(long)]
    pub key: Option<String>,
    #[arg(long, value_parser = parse_login_type)]
    pub login_type: Option<LoginType>,
    /// Show the Chromium window instead of running headless.
    #[arg(long)]
    pub head: bool,
    /// Disable the Chromium sandbox (needed in some containers).
    #[arg(long)]
    pub no_sandbox: bool,
}

#[derive(Parser)]
pub struct DownloadFilterArgs {
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    start_date: Option<chrono::NaiveDate>,
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    end_date: Option<chrono::NaiveDate>,
}

impl From<DownloadFilterArgs> for CrawlerFilters {
    fn from(filters: DownloadFilterArgs) -> Self {
        Self {
            start_date: filters.start_date,
            end_date: filters.end_date,
        }
    }
}

/// Portal page searched for the `--uuid` invoices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InvoiceDirectionArg {
    /// Invoices the taxpayer issued (ConsultaEmisor).
    Issued,
    /// Invoices the taxpayer received (ConsultaReceptor).
    Received,
}

impl From<InvoiceDirectionArg> for InvoiceDirection {
    fn from(direction: InvoiceDirectionArg) -> Self {
        match direction {
            InvoiceDirectionArg::Issued => Self::Issued,
            InvoiceDirectionArg::Received => Self::Received,
        }
    }
}

#[derive(Parser)]
pub struct InvoiceLookupArgs {
    /// Download only the invoice with this Folio Fiscal (UUID) instead of a date range.
    /// Repeat the flag for several invoices.
    #[arg(
        long = "uuid",
        value_name = "UUID",
        conflicts_with_all = ["start_date", "end_date"]
    )]
    uuids: Vec<String>,
    /// Where to look for the --uuid invoices (default: received, then issued).
    #[arg(long, value_enum, requires = "uuids")]
    direction: Option<InvoiceDirectionArg>,
}

impl InvoiceLookupArgs {
    pub fn into_lookups(self) -> Vec<InvoiceLookup> {
        let direction = self.direction.map(InvoiceDirection::from);
        self.uuids
            .into_iter()
            .map(|uuid| InvoiceLookup { uuid, direction })
            .collect()
    }
}

#[derive(Subcommand)]
pub enum CrawlCommands {
    ValidateCredentials {
        #[command(flatten)]
        args: CrawlArgs,
    },
    /// Download invoices by date range, or only the ones named with --uuid.
    DownloadInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
        #[command(flatten)]
        lookup: InvoiceLookupArgs,
    },
    DownloadIssuedInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
    },
    DownloadReceivedInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
    },
    /// Download the Constancia de Situación Fiscal (CSF) PDF from SAT.
    DownloadCsf {
        #[command(flatten)]
        args: CrawlArgs,
    },
    /// Download declaration PDFs (provisional incl. RESICO, digital platforms, annual, informative). Requires e.firma.
    DownloadDeclarations {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DeclarationFilterArgs,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeclarationKindArg {
    /// Provisionales y definitivas: ISR/IVA/IEPS incl. RESICO, actividad empresarial, arrendamiento, retenciones (current and legacy platforms).
    Provisional,
    /// Plataformas tecnológicas: ISR/IVA payments and withholdings (2020+).
    DigitalPlatforms,
    /// Annual return of personas físicas (incl. RESICO, RIF, REFIPRES).
    Annual,
    /// Informative declarations such as DIOT (2025+).
    Informative,
}

impl From<DeclarationKindArg> for DeclarationKind {
    fn from(kind: DeclarationKindArg) -> Self {
        match kind {
            DeclarationKindArg::Provisional => Self::Provisional,
            DeclarationKindArg::DigitalPlatforms => Self::DigitalPlatforms,
            DeclarationKindArg::Annual => Self::Annual,
            DeclarationKindArg::Informative => Self::Informative,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeclarationDocumentArg {
    /// The full declaration form.
    Declaration,
    /// Acuse de recibo.
    Acknowledgement,
    /// Paid declaration (only declarations with a registered payment).
    Payment,
}

impl From<DeclarationDocumentArg> for DeclarationDocument {
    fn from(document: DeclarationDocumentArg) -> Self {
        match document {
            DeclarationDocumentArg::Declaration => Self::Declaration,
            DeclarationDocumentArg::Acknowledgement => Self::Acknowledgement,
            DeclarationDocumentArg::Payment => Self::Payment,
        }
    }
}

#[derive(Debug, Parser)]
pub struct DeclarationFilterArgs {
    /// First fiscal year (default: five years before --end-year).
    #[arg(long)]
    start_year: Option<i32>,
    /// Last fiscal year (default: current year).
    #[arg(long)]
    end_year: Option<i32>,
    /// Declaration kinds to download (default: all).
    #[arg(long = "kind", value_enum, value_delimiter = ',')]
    kinds: Vec<DeclarationKindArg>,
    /// Documents to download (default: all).
    #[arg(long = "document", value_enum, value_delimiter = ',')]
    documents: Vec<DeclarationDocumentArg>,
}

impl From<DeclarationFilterArgs> for DeclarationFilters {
    fn from(args: DeclarationFilterArgs) -> Self {
        let defaults = Self::default();
        Self {
            start_year: args.start_year,
            end_year: args.end_year,
            kinds: if args.kinds.is_empty() {
                defaults.kinds
            } else {
                args.kinds.into_iter().map(Into::into).collect()
            },
            documents: if args.documents.is_empty() {
                defaults.documents
            } else {
                args.documents.into_iter().map(Into::into).collect()
            },
        }
    }
}

fn parse_login_type(value: &str) -> Result<LoginType, String> {
    if value.eq_ignore_ascii_case("ciec") {
        Ok(LoginType::Ciec)
    } else if value.eq_ignore_ascii_case("fiel") {
        Ok(LoginType::Fiel)
    } else {
        Err(format!(
            "invalid login type '{value}': expected 'ciec' or 'fiel'"
        ))
    }
}

fn parse_date(value: &str) -> Result<chrono::NaiveDate, String> {
    chrono::NaiveDate::parse_from_str(value, "%d/%m/%Y").map_err(|_| {
        format!("invalid date '{value}': expected dd/mm/YYYY (for example 01/01/2024)")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_invoice_lookups(arguments: &[&str]) -> Result<Vec<InvoiceLookup>, clap::Error> {
        let mut argv = vec!["sat-cli", "crawl", "download-invoices"];
        argv.extend_from_slice(arguments);
        match Cli::try_parse_from(argv)?.command {
            Commands::Crawl {
                subcommand: CrawlCommands::DownloadInvoices { lookup, .. },
            } => Ok(lookup.into_lookups()),
            _ => unreachable!("the arguments select download-invoices"),
        }
    }

    #[test]
    fn uuid_flag_repeats_and_applies_the_direction_to_every_lookup() {
        let lookups = parse_invoice_lookups(&[
            "--uuid",
            "11111111-1111-4111-8111-111111111111",
            "--uuid",
            "22222222-2222-4222-8222-222222222222",
            "--direction",
            "issued",
        ])
        .unwrap();

        assert_eq!(
            lookups,
            [
                InvoiceLookup {
                    uuid: "11111111-1111-4111-8111-111111111111".to_string(),
                    direction: Some(InvoiceDirection::Issued),
                },
                InvoiceLookup {
                    uuid: "22222222-2222-4222-8222-222222222222".to_string(),
                    direction: Some(InvoiceDirection::Issued),
                },
            ]
        );
    }

    #[test]
    fn without_a_direction_both_pages_are_searched() {
        let lookups =
            parse_invoice_lookups(&["--uuid", "11111111-1111-4111-8111-111111111111"]).unwrap();

        assert_eq!(lookups.len(), 1);
        assert_eq!(lookups[0].direction, None);
        assert!(parse_invoice_lookups(&[]).unwrap().is_empty());
    }

    #[test]
    fn uuid_flag_excludes_dates_and_direction_needs_a_uuid() {
        let uuid = "11111111-1111-4111-8111-111111111111";

        assert!(parse_invoice_lookups(&["--uuid", uuid, "--start-date", "01/01/2025"]).is_err());
        assert!(parse_invoice_lookups(&["--uuid", uuid, "--end-date", "31/01/2025"]).is_err());
        assert!(parse_invoice_lookups(&["--direction", "received"]).is_err());
        assert!(parse_invoice_lookups(&["--uuid", uuid, "--direction", "both"]).is_err());
    }
}
