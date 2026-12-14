# SAT CLI workspace

Rust tools for Mexican SAT workflows. The workspace is package-first: reusable behavior lives in library crates, while `sat-cli` owns terminal prompts, local configuration, and filesystem output.

| Crate | Type | Responsibility |
|---|---|---|
| [`sat-crawler`](crates/sat-crawler) | Library | SAT authentication, invoice/CSF/declaration retrieval, credential-free CSF QR-validator client, events, and typed runtime errors |
| [`sat-parser`](crates/sat-parser) | Library | Pure parsers for SAT documents: CFDI and CFDI de Retenciones XML, Constancia de Situación Fiscal PDF, and the shared PDF layer |
| [`sat-cfdi-status`](crates/sat-cfdi-status) | Library | Credential-free client for SAT's public CFDI status service: live or cancelled, cancellability, cancellation request state, EFOS |
| [`sat-mass-download`](crates/sat-mass-download) | Library | e.firma validation, SAT Descarga Masiva v1.5 (CFDI and retenciones) SOAP signing, HTTP operations, and typed responses |
| [`sat-cli`](crates/sat-cli) | Binary | Commands, credential persistence, paths, and downloaded-file storage |

> [!WARNING]
> SAT pages and authentication flows change without notice. Treat this project as active development and test portal workflows before production use.

## Build the CLI

```bash
git clone https://github.com/carlosforcss/sat-cli.git
cd sat-cli
cargo build --release --package sat-cli
install target/release/sat-cli /usr/local/bin/sat-cli
```

## Use the libraries

Add any reusable package independently:

```toml
[dependencies]
sat-crawler = "0.1"
sat-parser = "0.1"
sat-mass-download = "0.1"
```

```rust,no_run
use sat_crawler::{CrawlerConfig, Credentials};

let config = CrawlerConfig::new(
    Credentials::ciec("RFC123456789", "secret"),
    Default::default(),
);
config.validate()?;
# Ok::<(), sat_crawler::ConfigError>(())
```

`sat-crawler` does not persist credentials or downloaded files. Host applications provide content handlers and choose their own storage. An optional `CrawlObserver` supplies typed lifecycle, retry, and progress events for UI or telemetry integrations. `sat-mass-download` likewise performs no polling or filesystem work: applications explicitly authenticate, submit, verify, and download. See the [crawler package guide](crates/sat-crawler/README.md), [mass-download package guide](crates/sat-mass-download/README.md), and [parser package guide](crates/sat-parser/README.md).

## CLI configuration

```bash
export TWOCAPTCHA_API_KEY=your_2captcha_api_key
export SATCLI_DOCUMENTS_FOLDER=/absolute/path/to/downloads # optional
sat-cli config
```

Without `SATCLI_DOCUMENTS_FOLDER`, downloads are stored under `~/sat-cli/documents/<RFC>/`. Saved CLI credentials live at `~/sat-cli/config.json`. Mass-download request records live at `~/sat-cli/mass-download/<RFC>/requests/`. These paths are CLI policy, not library behavior.

## Commands

### Diagnose the environment

```bash
sat-cli doctor
```

Checks the captcha key, saved credentials, FIEL paths, and download-folder configuration.

### Validate credentials

```bash
sat-cli crawl validate-credentials
sat-cli crawl validate-credentials --username RFCXXXX --password PASSXXXXX
sat-cli crawl validate-credentials \
  --login-type fiel \
  --username RFCXXXX \
  --password KEY_PASSWORD \
  --crt ~/certs/certificate.cer \
  --key ~/certs/private.key
```

Command flags override saved values for that invocation.
Use `--head` to show Chromium or `--no-sandbox` when the host environment cannot provide a Chromium sandbox.


### Download invoices

```bash
sat-cli crawl download-invoices
sat-cli crawl download-invoices --start-date 01/01/2025 --end-date 31/03/2025
sat-cli crawl download-issued-invoices --start-date 01/01/2025
sat-cli crawl download-received-invoices --end-date 31/03/2025
```

Dates use `dd/mm/YYYY`. A start date after the end date is rejected before launching Chromium.

To fetch exactly the invoices you know, search them by Folio Fiscal instead of listing a date range:

```bash
sat-cli crawl download-invoices --uuid 11111111-1111-4111-8111-111111111111
sat-cli crawl download-invoices \
  --uuid 11111111-1111-4111-8111-111111111111 \
  --uuid 22222222-2222-4222-8222-222222222222 \
  --direction received
```

`--uuid` is repeatable and cannot be combined with `--start-date`/`--end-date`. `--direction issued|received` searches only that portal page (`ConsultaEmisor` or `ConsultaReceptor`); without it the received page is searched first, then the issued one. Every UUID must be `8-4-4-4-12` hexadecimal digits (either case) and is validated before launching Chromium; repeated UUIDs are searched once. Invoices that are already saved are skipped, and UUIDs the portal does not list are reported on stderr (`[WARN] Invoice <UUID> was not found …`). The JSON printed at the end counts the lookups requested, found, not found, failed, and skipped.

### Use Descarga Masiva

Descarga Masiva requires e.firma/FIEL credentials; CIEC credentials are rejected before any HTTP request.

```bash
# Submit issued and received XML requests. --end-date defaults to today.
sat-cli mass-download request --start-date 01/01/2025
sat-cli mass-download request \
  --start-date 01/01/2025 \
  --end-date 31/01/2025 \
  --direction issued

# Discover durable local request IDs without credentials or network access.
sat-cli mass-download list

# Refresh one request, or all nonterminal requests for the active certificate RFC.
sat-cli mass-download status REQUEST_ID
sat-cli mass-download status --all

# Verify a finished request, save each ZIP, and extract its XML files.
sat-cli mass-download download REQUEST_ID

# CFDI de Retenciones e Información de Pagos (constancias de retención).
sat-cli mass-download request --service retentions --direction received --start-date 01/01/2025
sat-cli mass-download status --all --service retentions
```

`--service cfdi|retentions` (default `cfdi`) selects the SAT Descarga Masiva service. Retentions use SAT's `retendescargamasiva*` hosts with the same e.firma, request shape, and limits as CFDI. The service is saved in the request record, so `status` and `download` always use the service the request was submitted to; passing `--service` to them only checks that (or, with `status --all`, refreshes just that service's requests). Records saved before this option existed are CFDI.

The `--password`, `--crt`, and `--key` options override saved FIEL values for one mass-download invocation. Request and status stages are explicit; the CLI does not poll. Accepted request IDs are persisted immediately, including the issued half of a `--direction both` submission when the received half fails.

Packages are saved at `<documents-folder>/mass-download/<request-id>/<package-id>.zip` before extraction. Existing valid ZIPs are reused, avoiding an extra SAT download while retrying extraction. CFDI XML files are extracted into the normal RFC document directory and retention XML files into its `retentions/` subdirectory. Unsafe ZIP paths, directories, symlinks, non-XML entries, duplicate basenames, and differing existing XML files are rejected.

SAT limits and lifecycle still apply: up to 200,000 XML records per request, package availability for 72 hours, and at most two downloads per package. Split oversized periods manually; this version does not partition or resubmit them automatically.

### Download the CSF

```bash
sat-cli crawl download-csf
```

Writes `csf.pdf` to the configured download folder.

### Download declarations

```bash
# Every kind and document for the last five fiscal years.
sat-cli crawl download-declarations
sat-cli crawl download-declarations --start-year 2019 --end-year 2025
sat-cli crawl download-declarations \
  --kind provisional,digital-platforms \
  --document acknowledgement,payment
```

Requires e.firma/FIEL credentials (saved or passed with `--login-type fiel --crt --key --password`); CIEC is rejected before Chromium starts.

| `--kind` | SAT "Declaraciones" tab | Saved under |
|---|---|---|
| `provisional` | Provisionales y definitivas, including RESICO, actividad empresarial, arrendamiento, retenciones por salarios | `provisional/` (current platform, 2022+) and `legacy-provisional/` (2024 and earlier) |
| `digital-platforms` | Plataformas tecnológicas: ISR/IVA payments and withholdings (2020+) | `digital-platforms/` |
| `annual` | Anual personas físicas, including RESICO, RIF, REFIPRES | `annual/` |
| `informative` | Informativas such as DIOT (2025+) | `informative/` |

`--document` is `declaration` (full form), `acknowledgement` (acuse de recibo), or `payment` (paid declaration; only declarations with a registered payment have one). Files are written to `<documents-folder>/declarations/<application>/<fiscal-year>/<operation-number>-<document>[-<part>].pdf`; existing files are skipped, so a rerun downloads only what is missing. For provisional and digital-platform declarations the log lists the obligation codes each one covers (for example `0161` actividad empresarial, `0112` retenciones por salarios), which is how a RESICO declaration is told apart. Which kinds contain data depends on the taxpayer's regimes.

### Read CSF data

```bash
sat-cli csf scrape --rfc DIM8701081LA --id-cif 1904014102123
sat-cli csf scrape --pdf ~/sat-cli/documents/DIM8701081LA/csf.pdf --compact
```

Prints JSON with the taxpayer data SAT publishes for the RFC and idCIF: identity, address, status, and regimes with their `c_RegimenFiscal` codes. It uses SAT's public QR validator, so no e.firma, CIEC, browser, or CAPTCHA is needed. With `--pdf`, the RFC and idCIF are read from the PDF text (for example, the file written by `crawl download-csf`). The command fails when SAT has no CSF issued for the data, naming SAT's message.

```bash
sat-cli csf parse-pdf ~/sat-cli/documents/DIM8701081LA/csf.pdf
sat-cli csf parse-pdf csf.pdf --compact
```

Reads the CSF PDF itself, offline, and prints JSON with everything it states: identity (persona física or moral), padrón status, address, place and date of issue, and the economic activities, regimes (with `c_RegimenFiscal` codes) and fiscal obligations (with their due-date text) tables, including end dates. The QR validator used by `csf scrape` has no activities or obligations. The command fails only when the file is not a CSF (no RFC or idCIF); anything it could not read cleanly is listed in `warnings`.

### Check a CFDI's status

```bash
sat-cli cfdi-status --issuer POT9207213D6 --receiver DIM8701081LA --total 2010.01 --uuid CEE4BE01-ADFA-4DEB-8421-ADD60F0BEDAC
```

Prints SAT's answer as JSON: `state` (`active`, `cancelled`, `not_found`), `cancellability`, `cancellation` (for example `in_progress` while a cancellation waits for the receiver) and `efos`, plus SAT's `code` text. It uses SAT's public status service (the one behind the CFDI's QR code), so no credentials, browser or CAPTCHA are needed. SAT compares the total by value; a CFDI it does not find (unknown UUID or data that do not match) is printed with `"state": "not_found"`, not reported as an error.

### Parse declaration PDFs

```bash
sat-cli declarations parse acuse.pdf
sat-cli declarations parse acuse.pdf --compact
sat-cli declarations parse ~/sat-cli/documents/<RFC>/declarations/provisional/2025
```

Reads declarations, acuses de recibo, "información registrada de pagos" records and annual payment forms offline and prints `{"file": …, "result": …}` JSON (`result` is `sat_parser::declarations::ParsedDeclaration`; see [`crates/sat-parser/docs/declarations.md`](crates/sat-parser/docs/declarations.md)). Given a directory it parses its `*.pdf` files in path order, one compact JSON line each. A file that cannot be read, is not a recognized declaration document or has no operation number prints `{"file": …, "error": …}` on stderr and makes the exit status non-zero; the rest are still parsed. Anything else unexpected is a `warnings` entry in the result. PDFs followed by an HTML page, as the legacy application serves them, are accepted. Output contains the taxpayer's data, so handle it accordingly.

### Parse CFDI and CFDI de Retenciones XML

```bash
sat-cli parse invoice.xml
sat-cli parse invoice.xml --compact
sat-cli parse ./invoices
sat-cli parse ~/sat-cli/documents/<RFC>/retentions
```

A single file prints JSON. Directory mode sorts `.xml` files by path and emits one compact JSON object per line. Any unreadable or invalid entry makes the command fail after reporting all failed entries.

Documents whose root element is `Retenciones` (CFDI de Retenciones e Información de Pagos 1.0 or 2.0) print `sat_parser::cfdi::retention::Retention` JSON; every other XML is parsed as a CFDI.

## Development checks

```bash
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo package --package sat-crawler --allow-dirty
cargo package --package sat-parser --allow-dirty
cargo package --package sat-mass-download --allow-dirty
```
