# SAT CLI workspace

Rust tools for Mexican SAT workflows. The workspace is package-first: reusable behavior lives in library crates, while `sat-cli` owns terminal prompts, local configuration, and filesystem output.

| Crate | Type | Responsibility |
|---|---|---|
| [`sat-crawler`](crates/sat-crawler) | Library | SAT authentication, invoice/CSF retrieval, events, and typed runtime errors |
| [`sat-cfdi`](crates/sat-cfdi) | Library | Typed CFDI XML parsing and complement models |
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

Add one or both packages to another Rust project:

```toml
[dependencies]
sat-crawler = "0.1"
sat-cfdi = "0.1"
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

`sat-crawler` does not persist credentials or downloaded files. Host applications provide content handlers and choose their own storage. An optional `CrawlObserver` supplies typed lifecycle, retry, and progress events for UI or telemetry integrations. See the [crawler package guide](crates/sat-crawler/README.md) for a complete integration. See the [CFDI package guide](crates/sat-cfdi/README.md) for parser examples.

## CLI configuration

```bash
export TWOCAPTCHA_API_KEY=your_2captcha_api_key
export SATCLI_DOCUMENTS_FOLDER=/absolute/path/to/downloads # optional
sat-cli config
```

Without `SATCLI_DOCUMENTS_FOLDER`, downloads are stored under `~/sat-cli/documents/<RFC>/`. Saved CLI credentials live at `~/sat-cli/config.json`. These paths are CLI policy, not library behavior.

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

### Download the CSF

```bash
sat-cli crawl download-csf
```

Writes `csf.pdf` to the configured download folder.

### Parse CFDI XML

```bash
sat-cli parse invoice.xml
sat-cli parse invoice.xml --compact
sat-cli parse ./invoices
```

A single file prints JSON. Directory mode sorts `.xml` files by path and emits one compact JSON object per line. Any unreadable or invalid entry makes the command fail after reporting all failed entries.

## Development checks

```bash
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo package --package sat-crawler --allow-dirty
cargo package --package sat-cfdi --allow-dirty
```
