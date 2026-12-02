# sat-crawler

Reusable asynchronous Rust client for selected Mexican SAT portal workflows:

- validate CIEC or FIEL credentials;
- download issued and received CFDI XML/PDF files;
- download the Constancia de Situación Fiscal (CSF) PDF;
- read the taxpayer data behind a CSF (RFC + idCIF, or a CSF PDF) from SAT's public QR validator, without logging in.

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

## Read CSF taxpayer data

Every CSF prints a QR code that opens SAT's public validator page. `sat_crawler::csf::CsfClient` requests that page for an RFC and idCIF and parses it into a typed `Taxpayer`: identity (persona física or moral), registered address, taxpayer status, and fiscal regimes with their `c_RegimenFiscal` codes. No e.firma, CIEC, browser, or CAPTCHA is involved, and nothing is written to disk. The approach and field set follow [`phpcfdi/csf-scraper`](https://github.com/phpcfdi/csf-scraper) (MIT).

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

`parse_page(html, &rfc, id_cif)` and `identifiers_from_pdf(bytes)` are public for callers that fetch pages or read PDFs themselves.

- The RFC is validated (12 characters = moral, 13 = física) and upper-cased; the idCIF must be ASCII alphanumeric because it is placed in the SAT URL. Invalid input fails before any request.
- Rows are matched by their SAT label, not by position. Unknown labels are kept in `extra_data`; a page with no recognized label is `UnrecognizedPage`.
- Text fields are SAT's values with whitespace normalized; blank or missing values are `""`. Dates are ISO `NaiveDate`, `None` when SAT omits them. `regimen_id` is `None` for regime texts outside the bundled catalog.
- SAT's "no information" answer is `CsfError::NotFound(message)` with SAT's own message. HTTP failures are `HttpStatus`; transport failures are `Request`, whose text never includes the RFC or idCIF.
- Requests are not retried; callers own retry and rate policy.
- PDF text is extracted in-process (`pdf-extract`); no `pdftotext` install is needed. Only the `RFC:` and `idCIF:` lines are read.
- This client always uses Rustls with normal certificate validation (the rest of the crate uses the system TLS stack).

Use `CsfClient::with_endpoint` for compatible private endpoints and local tests. Test fixtures `scrap_*.html`, `error.html`, and `csf-content.txt` come from `phpcfdi/csf-scraper` under its MIT license (`tests/fixtures/csf/LICENSE-phpcfdi-csf-scraper`).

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

The observer receives lifecycle, phase, retry, date-range, page, row-count, and invoice-discovery events. Every observed `run()` emits `Started`, then either `Completed` or `Failed` when the future returns normally.

Observer callbacks are synchronous and should return quickly. Forward events to a channel when the consumer needs asynchronous UI, telemetry, or persistence work.

`CrawlEvent` never contains credentials, session tokens, CAPTCHA solutions, XML, or PDF bytes. `InvoiceEventHandler` and `CsfEventHandler` remain the separate content-delivery APIs.

Detailed developer diagnostics continue through `tracing`; the crate never installs a subscriber:

```rust,no_run
tracing_subscriber::fmt::init();
```
