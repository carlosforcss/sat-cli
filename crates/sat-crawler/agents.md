# sat-crawler

Reusable SAT portal automation library. The `sat-cli` crate is one consumer, not the owner of crawler behavior.

## Boundary

- `CrawlerConfig::new` is pure. Never add implicit config-file reads or writes.
- The library never chooses download directories or writes downloaded documents.
- Invoice, CSF, and declaration bytes leave the crate through content event handlers.
- Declaration portal behavior (pages, endpoints, payloads, quirks) is documented in `docs/declarations.md`; update it with any portal change.
- `csf/` is the credential-free CSF data scraper (public QR validator) and the offline CSF PDF parser. It returns typed data, performs no retries, reads no config, and writes no files; keep it independent of `Crawler`, handlers, and the browser.
- User-facing lifecycle and progress leave through `CrawlObserver`.
- Detailed diagnostics use `tracing`; the library never installs a subscriber.
- CLI prompts, environment diagnostics, credential persistence, and file naming belong in `sat-cli`.

## Public API

```rust
use sat_crawler::{CrawlerConfig, Credentials};

let config = CrawlerConfig::new(
    Credentials::ciec("RFC123456789", "secret"),
    Default::default(),
);
config.validate()?;
# Ok::<(), sat_crawler::ConfigError>(())
```

FIEL credentials use `Credentials::fiel(username, password, certificate, private_key)`, where each of `certificate` and `private_key` is a `FielSource` (`Path` or in-memory `Bytes`). Bytes are materialized into temporary `0600` files only for the duration of a login attempt (`FielSource::materialize`). Never log or serialize key bytes in events. Validation requires existing files or non-empty bytes.

`Crawler::run` returns `Result<CrawlerResponse, CrawlerError>`. Never encode operation failure as `success: false`; callers must be able to use `?`.

| Operation | Required integration |
|---|---|
| `ValidateCredentials` | None |
| Invoice download variants | `InvoiceEventHandler` |
| `DownloadCsf` | `CsfEventHandler` |
| `DownloadDeclarations` | `DeclarationEventHandler`; FIEL credentials (CIEC fails with `ConfigError::DeclarationsRequireFiel`) |

Missing handlers fail before Chromium starts.

## Invoice events

`InvoiceEventHandler::should_download` lets the host skip content already present in its own storage. `on_invoice_event` receives:

- `XmlDownloaded`
- `PdfDownloaded`
- `XmlDownloadFailed`
- `PdfDownloadFailed`
- `Skipped`

The event payload owns its bytes so handlers may move content into asynchronous storage.

## Crawl observer

`CrawlObserver` is the status plane. It receives typed lifecycle, phase, retry, and progress events without document bytes. Callbacks are synchronous and must remain non-blocking; clients can forward events to a channel.

Every observed `Crawler::run` emits `Started`, followed by exactly one `Completed` or `Failed` when the future returns normally. Never include credentials, cookies, CAPTCHA solutions, download tokens, XML, or PDF bytes in `CrawlEvent`.

Keep developer diagnostics in structured `tracing` events. Never add a generic user-facing `Log(String)` event or require clients to parse diagnostic messages.


## Internal layout

| File | Responsibility |
|---|---|
| `config.rs` | Public credentials/options/filters and typed validation errors |
| `crawler.rs` | Operation dispatch, handler invariants, browser startup |
| `events.rs` | Host integration traits and payloads |
| `observer.rs` | Typed client-facing lifecycle, retry, and progress events |
| `crawls/` | SAT workflows |
| `csf/` | Credential-free CSF taxpayer-data client: HTML parser, RFC/idCIF validation, PDF identifier reader, regime catalog; offline CSF PDF parser (`constancia.rs`) over positioned PDF text (`layout.rs`), with anonymised positioned-text fixtures in `csf/testdata/` |
| `utils.rs` | Private HTTP, date, captcha, and retry helpers |
| `constants.rs` | Private SAT endpoints/selectors |
| `declarations/` | Declaration application clients and parsers: application registry (`apps`), JSON search family (`json_portal`), annual result fragment (`annual`), legacy WebForms grid (`legacy`), cookie-jar HTTP client |
| `crawls/steps/login_portal.rs` | e.firma sign-in for any app behind `loginda.siat` or `login.mat`; JavaScript dialog dismissal |

Keep SAT selectors and endpoint-specific behavior private unless consumers need to configure them.

Declarations: the public selector is `DeclarationKind` (SAT menu tab); `DeclarationSource` is provenance (SAT application). `declarations/apps.rs` maps kinds to applications. An application of an existing contract family (JSON search, form fragment) is one `JsonApp`/`Application` entry plus a `DeclarationSource` variant. Record its research in `docs/declarations.md` §1b, smoke-test it, and state there whether downloads were verified with real documents or only listings.

## Verification

```bash
cargo test --package sat-crawler
cargo clippy --package sat-crawler --all-targets -- -D warnings
cargo package --package sat-crawler --allow-dirty
```

Portal changes require an actual authenticated smoke run. Unit tests only cover local invariants.
