# sat-crawler

Reusable asynchronous Rust client for selected Mexican SAT portal workflows:

- validate CIEC or FIEL credentials;
- download issued and received CFDI XML/PDF files;
- download the Constancia de Situación Fiscal (CSF) PDF;
- download declaration PDFs (provisional, annual, and informative declarations) with e.firma;
- read the taxpayer data behind a CSF (RFC + idCIF, or a CSF PDF) from SAT's public QR validator, without logging in;
- parse a CSF PDF offline into typed data, including the economic activities and fiscal obligations the validator does not publish.

The crate does not choose storage paths, write downloaded documents, or install a global logger. Applications receive content through event handlers and can subscribe to the crate's `tracing` events.

## Installation

```toml
[dependencies]
sat-crawler = "0.1"
async-trait = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Captcha solving requires `TWOCAPTCHA_API_KEY` in the process environment.

## Download invoices

```rust,no_run
use async_trait::async_trait;
use sat_crawler::{
    Crawler, CrawlerConfig, CrawlerType, Credentials, Invoice, InvoiceEvent,
    InvoiceEventHandler,
};
use std::sync::Arc;

struct Handler;

#[async_trait]
impl InvoiceEventHandler for Handler {
    async fn should_download(&self, invoice: &Invoice) -> bool {
        // Check application storage here to avoid duplicate downloads.
        !invoice.uuid.is_empty()
    }

    async fn on_invoice_event(&self, event: InvoiceEvent) {
        match event {
            InvoiceEvent::XmlDownloaded { invoice, content } => {
                println!("received {} XML bytes for {}", content.len(), invoice.uuid);
            }
            InvoiceEvent::PdfDownloaded { invoice, content } => {
                println!("received {} PDF bytes for {}", content.len(), invoice.uuid);
            }
            InvoiceEvent::XmlDownloadFailed { invoice, error }
            | InvoiceEvent::PdfDownloadFailed { invoice, error } => {
                eprintln!("download failed for {}: {error}", invoice.uuid);
            }
            InvoiceEvent::Skipped { invoice } => println!("skipped {}", invoice.uuid),
            // Only the by-Folio-Fiscal crawl emits this (see below).
            InvoiceEvent::NotFound { uuid, .. } => println!("not found: {uuid}"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = CrawlerConfig::new(
        Credentials::ciec("RFC123456789", "secret"),
        Default::default(),
    );

    let report = Crawler::new(CrawlerType::DownloadReceivedInvoices, config)
        .with_event_handler(Arc::new(Handler))
        .run()
        .await?;

    println!("{}", report.message);
    Ok(())
}
```

Invoice download operations require an `InvoiceEventHandler`; CSF downloads require a `CsfEventHandler`. Missing handlers fail before a browser is launched, preventing downloaded bytes from being silently discarded.

## Download invoices by Folio Fiscal

`CrawlerType::DownloadInvoicesByUuid` fetches exactly the invoices you name instead of listing a date range, so recovering a handful of missing invoices does not re-list years of them. It signs in once and, for each lookup in order, searches SAT's "Folio Fiscal" filter. It requires an `InvoiceEventHandler`.

```rust,no_run
use sat_crawler::{
    Crawler, CrawlerConfig, CrawlerType, Credentials, InvoiceDirection, InvoiceLookup,
};
# use sat_crawler::{InvoiceEvent, InvoiceEventHandler};
# use std::sync::Arc;
# struct Handler;
# #[async_trait::async_trait]
# impl InvoiceEventHandler for Handler { async fn on_invoice_event(&self, _: InvoiceEvent) {} }

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let config = CrawlerConfig::new(
    Credentials::ciec("RFC123456789", "secret"),
    Default::default(),
);

let report = Crawler::new(CrawlerType::DownloadInvoicesByUuid, config)
    .with_lookups(vec![
        InvoiceLookup {
            uuid: "11111111-1111-4111-8111-111111111111".to_string(),
            direction: Some(InvoiceDirection::Received),
        },
        InvoiceLookup {
            uuid: "22222222-2222-4222-8222-222222222222".to_string(),
            direction: None,
        },
    ])
    .with_event_handler(Arc::new(Handler))
    .run()
    .await?;

println!("{}", report.message);
# Ok(())
# }
```

- `InvoiceLookup::direction`: `Some(InvoiceDirection::Issued)` searches only `ConsultaEmisor.aspx`, `Some(Received)` only `ConsultaReceptor.aspx`, and `None` tries the received page first, then the issued one, stopping at the first page that lists the invoice.
- Lookups are validated before a browser is launched (`ConfigError::NoLookups`, `ConfigError::InvalidLookupUuid`): at least one, every `uuid` a canonical UUID (`8-4-4-4-12` hexadecimal digits, either case, surrounding whitespace ignored). UUIDs are upper-cased, and a lookup repeating an earlier UUID is dropped (the first stays, order is kept).
- A found invoice fires the same events as the date crawls: `CrawlProgress::InvoiceDiscovered`, `should_download`, then `XmlDownloaded`/`PdfDownloaded`/the failures, or `Skipped`. Only a row whose Folio Fiscal equals the requested one is processed, and `Invoice::uuid` is the normalised upper-case UUID, so events match their lookups.
- `CrawlProgress::LookupStarted { current, total, uuid, direction }` (one-based) marks the start of each lookup, for progress bars. The phases are `QueryingReceivedInvoices`/`QueryingIssuedInvoices` and `DownloadingInvoices`.
- A lookup that no tried page listed emits `InvoiceEvent::NotFound { uuid, direction }` once (`direction` is the requested one). A lookup that could not be completed, such as an expired session that outlasted the retries, emits nothing; it counts as failed in the message. The portal's sign-in form never counts as "not found".
- `InvoiceEventHandler::keep_going` (default `true`) is asked before each lookup. Returning `false` ends the crawl successfully; the remaining lookups are reported as not attempted. Use it to stop at a daily limit.
- `CrawlerResponse::message` summarises the run, for example `Invoice lookups: 5 requested, 3 found, 1 not found, 1 failed, 0 skipped (not attempted)`. A run where every attempted lookup failed returns `CrawlerError::Execution` instead.
- Diagnostics: a page without the Folio Fiscal controls fails the lookup with an error that lists the `input` ids the page has (never values or cookies), and a search that lists no rows logs, at `warn`, the visible text of the result area (up to 300 characters).

## Download declarations

`CrawlerType::DownloadDeclarations` downloads declaration PDFs (the declaration form, the acuse de recibo, and the paid declaration) from SAT's declaration applications. It requires FIEL credentials and a `DeclarationEventHandler`.

```rust,no_run
use async_trait::async_trait;
use sat_crawler::{
    Crawler, CrawlerConfig, CrawlerType, Credentials, Declaration, DeclarationDocument,
    DeclarationEvent, DeclarationEventHandler, DeclarationFilters, DeclarationKind,
};
use std::path::Path;
use std::sync::Arc;

struct Handler;

#[async_trait]
impl DeclarationEventHandler for Handler {
    async fn should_download(&self, declaration: &Declaration) -> bool {
        // Return false for documents already in application storage.
        declaration.operation_number != 0
    }

    async fn on_declaration_event(&self, event: DeclarationEvent) {
        if let DeclarationEvent::PdfDownloaded { declaration, content } = event {
            let obligations: Vec<&str> = declaration
                .obligations
                .iter()
                .map(|obligation| obligation.name.as_str())
                .collect();
            println!(
                "{:?}/{:?} {:?} {} ({} {}) {obligations:?}: {} bytes",
                declaration.kind,
                declaration.source,
                declaration.document,
                declaration.operation_number,
                declaration.period,
                declaration.fiscal_year,
                content.len()
            );
        }
    }
}

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let config = CrawlerConfig::new(
    Credentials::fiel(
        "RFC123456789",
        "private-key-password",
        Path::new("/secure/certificate.cer"),
        Path::new("/secure/private.key"),
    ),
    Default::default(),
);
let filters = DeclarationFilters {
    start_year: Some(2022),
    end_year: Some(2025),
    kinds: vec![DeclarationKind::Provisional, DeclarationKind::DigitalPlatforms],
    documents: vec![DeclarationDocument::Acknowledgement],
};

Crawler::new(CrawlerType::DownloadDeclarations, config)
    .with_declaration_filters(filters)
    .with_declaration_event_handler(Arc::new(Handler))
    .run()
    .await?;
# Ok(())
# }
```

`DeclarationFilters::kinds` selects what to download, following the tabs of SAT's "Declaraciones" menu. Each kind maps to one or more SAT applications; `Declaration::source` records which one a document came from.

| `DeclarationKind` | Covers | `DeclarationSource` (SAT application) |
|---|---|---|
| `Provisional` | Provisionales y definitivas: ISR/IVA/IEPS payments and withholdings, including **RESICO**, actividad empresarial y profesional, arrendamiento, retenciones por salarios | `Provisional` (`pstcdypisr`, 2022+) and `LegacyProvisional` (`ptscdecprov`, up to 2024 and other IEPS/ISR) |
| `DigitalPlatforms` | Plataformas tecnológicas: ISR/IVA payments and withholdings | `DigitalPlatforms` (`ptscpteweb/PlaTec`, 2020+) |
| `Annual` | Annual return of personas físicas, including RESICO, RIF, REFIPRES | `Annual` (`anualpf`) |
| `Informative` | DIOT (2025+) and every other concept the informative application lists | `Informative` (`pstcdi`) |

- RESICO has no application of its own: SAT files and consults its monthly declarations in `pstcdypisr` and its annual return in `anualpf`. `Declaration::obligations` (code and name, from SAT's "Consulta por obligación") tells which regime a `Provisional` or `DigitalPlatforms` declaration belongs to, e.g. `0161` "ISR personas físicas. Actividad empresarial y profesional"; filter on it in `should_download`. It is empty for the other applications.
- Not downloaded yet (cataloged in [`docs/declarations.md`](docs/declarations.md) §1b): ISR por recursos del extranjero retornados (`ptscf100`), informativa de plataformas tecnológicas (`ptscpteweb`), informativa IEPS por juegos con apuestas (`ptscpteinf`), DeclaraNOT (`ptscdecnot`), DIOT and other informativas before 2025 (`acuse.sat.gob.mx`, `ddcontazr`), and personas morales annual returns (`anualpm`).
- Which applications hold data depends on the taxpayer's regimes and years; for example, a persona física with actividad empresarial filed 2022–2024 monthly declarations in both provisional applications. The default queries every kind, every document, and fiscal years `end_year - 5 ..= end_year` (`end_year` defaults to the current year), skipping years an application does not accept; empty years cost one request.
- `Informative` has no paid-declaration document; that combination is skipped.
- `(source, document, operation_number, part)` identifies a file. SAT's own download names repeat across months. `part` numbers extra annual documents of one operation (parcialidades).
- Each application may require its own e.firma sign-in (`loginda.siat.sat.gob.mx` or `login.mat.sat.gob.mx`). Listings and PDFs are then fetched over HTTP with the session cookies; the legacy application's results grid is driven in the browser. An expired session is signed in again and the year is retried; documents already delivered are not repeated.
- A PDF that fails to download becomes `DeclarationEvent::DownloadFailed` (carrying SAT's visible message when SAT answers with an error page) and the crawl continues. SAT lists some paid declarations whose línea de captura has no registered payment; those fail with "La línea de captura no tiene pagos asociados" on every run.
- A listing SAT still refuses after three attempts (for example `ErrorConsulta` for `DigitalPlatforms` paid declarations of the current year) is skipped: `CrawlProgress::DeclarationsQueryRejected { source, document, fiscal_year, message }` reports it and the run's message ends with `; N queries rejected by SAT and skipped: DigitalPlatforms Payment 2026 (ErrorConsulta)`. If SAT rejected every listing the run fails. Any other listing failure after three attempts (expired session, HTTP error, unexpected page) fails the run.

Research notes (pages, endpoints, payloads) are in [`docs/declarations.md`](docs/declarations.md).

## Read CSF taxpayer data

Every CSF prints a QR code that opens SAT's public validator page. `sat_crawler::csf::CsfClient` requests that page for an RFC and idCIF and parses it into a typed `sat_parser::csf::Taxpayer`: identity (persona física or moral), registered address, taxpayer status, and fiscal regimes with their `c_RegimenFiscal` codes. No e.firma, CIEC, browser, or CAPTCHA is involved, and nothing is written to disk. The approach and field set follow [`phpcfdi/csf-scraper`](https://github.com/phpcfdi/csf-scraper) (MIT).

```rust,no_run
use sat_crawler::csf::CsfClient;

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let client = CsfClient::new()?;

// By RFC and the idCIF printed on the CSF:
let taxpayer = client.fetch("DIM8701081LA", "1904014102123").await?;

// Or straight from a CSF PDF (RFC and idCIF are read from its text):
let taxpayer = client.fetch_from_pdf(&std::fs::read("csf.pdf")?).await?;

println!("{}", serde_json::to_string_pretty(&taxpayer)?);
# Ok(())
# }
```

`parse_page(html, &rfc, id_cif)` is public for callers that fetch pages themselves, and `sat_parser::csf::identifiers_from_pdf(bytes)` reads the RFC and idCIF from a PDF. `Taxpayer`, `Identity`, `Regimen`, `Rfc`, and `PersonKind` live in `sat-parser`.

- The RFC is validated (12 characters = moral, 13 = física) and upper-cased; the idCIF must be ASCII alphanumeric because it is placed in the SAT URL. Invalid input fails before any request.
- Rows are matched by their SAT label, not by position. Unknown labels are kept in `extra_data`; a page with no recognized label is `UnrecognizedPage`.
- Text fields are SAT's values with whitespace normalized; blank or missing values are `""`. Dates are ISO `NaiveDate`, `None` when SAT omits them. `regimen_id` is `None` for regime texts outside the bundled catalog.
- SAT's "no information" answer is `CsfClientError::NotFound(message)` with SAT's own message. HTTP failures are `HttpStatus`; transport failures are `Request`, whose text never includes the RFC or idCIF. An invalid RFC or idCIF, or an unreadable PDF, is `CsfClientError::Document(sat_parser::csf::CsfError)`.
- Requests are not retried; callers own retry and rate policy.
- PDF text is extracted in-process by `sat-parser`; no `pdftotext` install is needed. Only the `RFC:` and `idCIF:` lines are read.
- This client always uses Rustls with normal certificate validation (the rest of the crate uses the system TLS stack).

Use `CsfClient::with_endpoint` for compatible private endpoints and local tests. Test fixtures `scrap_*.html`, `error.html`, and `csf-content.txt` come from `phpcfdi/csf-scraper` under its MIT license (`tests/fixtures/csf/LICENSE-phpcfdi-csf-scraper`).

## Parse a CSF PDF

`sat_parser::csf::parse_constancia(bytes)` (in the `sat-parser` crate, which has no network code) reads everything a Constancia de Situación Fiscal PDF states into a `Constancia`: RFC, idCIF, place and date of issue, identity (`Identity::Fisica` or `Identity::Moral` with razón social and régimen de capital), nombre comercial, padrón status and dates, `domicilio`, and the three tables: `actividades` (orden, descripción, porcentaje, fecha inicio/fin), `regimenes` (with `c_RegimenFiscal` code) and `obligaciones` (descripción, vencimiento text, fecha inicio/fin). It is offline: no request, no browser, nothing written.

```rust,no_run
# fn example() -> Result<(), Box<dyn std::error::Error>> {
let constancia = sat_parser::csf::parse_constancia(&std::fs::read("csf.pdf")?)?;
for obligacion in &constancia.obligaciones {
    println!("{} — {}", obligacion.descripcion, obligacion.vencimiento);
}
if !constancia.warnings.is_empty() {
    eprintln!("partially read: {:?}", constancia.warnings);
}
# Ok(())
# }
```

- The text layer is read with glyph positions. Table columns come from the header row (SAT centers each header in its column), so a word belongs to the column under it; a row starts at the line with its "Fecha Inicio" value. Wrapped cells, rows split by a page break, and tables continued on the next page without a repeated header are rebuilt.
- Labeled values (identification and address) are matched by label, one or two columns per line; wrapped values follow the label they sit under.
- Only bytes that are not a CSF (no valid `RFC:` or `idCIF:`) are an error (`sat_parser::csf::CsfError::Pdf`, `EmptyPdf`, `RfcNotInPdf`, `IdCifNotInPdf`, `InvalidRfc`, `InvalidIdCif`). A missing section, a missing required cell, or a value that cannot be parsed is reported in `warnings` and leaves that value `None`; the rest of the document is still returned. Empty tables are valid and produce no warning.
- Text fields are what the PDF shows with whitespace normalized, `""` when blank. Dates are ISO `NaiveDate` from `29 DE JULIO DE 2006` or `19/08/2019`; `issued_at` falls back to the date of the *cadena original* when the "Lugar y Fecha de Emisión" line cannot be read. `orden` is stored as printed: SAT repeats and reorders it, so use the row position as identity. The CSF prints no birth or constitution date; those fields are `None` (the QR validator has them).
- Contact and domicile-status labels some layouts print (`Correo Electrónico`, `Tel. Fijo Lada`, `Estado del domicilio`, ...) land in `extra_data`.
- The JSON form (`serde`) is snake_case with the identity fields flattened next to a `tipo_persona` tag, like `Taxpayer`.

## FIEL credentials

```rust,no_run
use sat_crawler::{CrawlerConfig, Credentials};
use std::path::Path;

// From files on disk.
let from_files = Credentials::fiel(
    "RFC123456789",
    "private-key-password",
    Path::new("/secure/certificate.cer"),
    Path::new("/secure/private.key"),
);

// From content held in memory (database, secret manager, request payload).
let cer_bytes: Vec<u8> = vec![/* .cer contents */];
let key_bytes: Vec<u8> = vec![/* .key contents */];
let from_memory = Credentials::fiel("RFC123456789", "private-key-password", cer_bytes, key_bytes);

CrawlerConfig::new(from_memory, Default::default()).validate()?;
# let _ = from_files;
# Ok::<(), sat_crawler::ConfigError>(())
```

The SAT form requires a file upload, so in-memory content is written to a private (`0600` on Unix) temporary file for each login attempt and deleted as soon as the attempt ends. The bytes are zeroed when the credentials are dropped and redacted from `Debug` output.

`CrawlerConfig::new` is pure: it does not read or write configuration files. Configuration persistence belongs to the host application.

## Date filters

```rust,no_run
use chrono::NaiveDate;
use sat_crawler::{Crawler, CrawlerFilters};
# use sat_crawler::{CrawlerConfig, CrawlerType, Credentials, InvoiceEventHandler};
# use std::sync::Arc;
# let config = CrawlerConfig::new(Credentials::ciec("RFC", "password"), Default::default());
# struct Handler;
# #[async_trait::async_trait]
# impl InvoiceEventHandler for Handler { async fn on_invoice_event(&self, _: sat_crawler::InvoiceEvent) {} }

let filters = CrawlerFilters {
    start_date: NaiveDate::from_ymd_opt(2025, 1, 1),
    end_date: NaiveDate::from_ymd_opt(2025, 1, 31),
};

let crawler = Crawler::new(CrawlerType::DownloadIssuedInvoices, config)
    .with_filters(filters)
    .with_event_handler(Arc::new(Handler));
```

A reversed date range returns `ConfigError::InvalidDateRange`.

## Observability

Attach a `CrawlObserver` to receive structured, user-facing status without parsing log messages:

```rust,no_run
use sat_crawler::{CrawlEvent, CrawlPhase, Crawler, CrawlerType};
# use sat_crawler::{CrawlerConfig, Credentials};
# let config = CrawlerConfig::new(Credentials::ciec("RFC", "password"), Default::default());

let crawler = Crawler::new(CrawlerType::ValidateCredentials, config)
    .with_observer(|event| match event {
        CrawlEvent::PhaseChanged {
            phase: CrawlPhase::Authenticating,
        } => println!("Signing in to SAT"),
        CrawlEvent::RetryScheduled {
            attempt,
            max_attempts,
            ..
        } => println!("Retrying: {attempt}/{max_attempts}"),
        CrawlEvent::Failed { error, .. } => eprintln!("Crawl failed: {error}"),
        _ => {}
    });
```

The observer receives lifecycle, phase, retry, date-range, lookup, page, row-count, and invoice-discovery events. Every observed `run()` emits `Started`, then either `Completed` or `Failed` when the future returns normally.

Observer callbacks are synchronous and should return quickly. Forward events to a channel when the consumer needs asynchronous UI, telemetry, or persistence work.

`CrawlEvent` never contains credentials, session tokens, CAPTCHA solutions, XML, or PDF bytes. `InvoiceEventHandler` and `CsfEventHandler` remain the separate content-delivery APIs.

Detailed developer diagnostics continue through `tracing`; the crate never installs a subscriber:

```rust,no_run
tracing_subscriber::fmt::init();
```
