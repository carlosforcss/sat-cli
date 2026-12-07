# Changelog

## Unreleased

### Added

- Reusable `sat-mass-download` crate for SAT Descarga Masiva v1.5 CFDI XML operations.
- e.firma certificate/private-key validation, deterministic WS-Security/XMLDSIG signing, typed SAT business responses, token reuse, and pre-expiry refresh.
- `sat-cli mass-download request`, `list`, `status`, and `download` stages with durable per-RFC request records.
- Atomic package ZIP persistence and hardened XML extraction with saved-package reuse, path validation, duplicate detection, identical-file reuse, and conflict reporting.
- CFDI de Retenciones e Información de Pagos download: `sat_mass_download::MassDownloadService` (`Cfdi`, `Retentions`; serde `"cfdi"`/`"retentions"`) with `endpoints()`, and `ServiceEndpoints::retentions()` for SAT's `retendescargamasiva*` hosts. Requests, signing, and limits are the same as CFDI.
- `sat-cli mass-download request|status|download --service cfdi|retentions`. The service is saved in each request record (records without it are CFDI), so `status` and `download` always use the submitting service; `status --all` verifies each record against its own service. Retention XML is extracted into `<documents-folder>/retentions/`.
- `sat_cfdi::retention::parse_retention` for Retenciones 1.0 and 2.0 into a `Retention` model (issuer, national/foreign receiver, period, totals and withheld taxes, related retention, stamp UUID/date, and generic complements), with `CfdiError::{NotRetention, UnsupportedRetention, InvalidRetention}`.
- `sat_cfdi::RetentionKey` (c_CveRetenc) and `RetentionPaymentType` (c_TipoPagoRet) catalogs with `label()`; every catalog enum gains `from_code`.
- `sat-cli parse` detects CFDI de Retenciones documents by their root element and prints them as `Retention` JSON.
- `sat_crawler::csf` module (`CsfClient`, `parse_page`, `identifiers_from_pdf`) that scrapes SAT's public CSF QR validator for typed taxpayer data (persona física/moral identity, address, status, regimes with `c_RegimenFiscal` codes) and reads RFC/idCIF from CSF PDFs, based on `phpcfdi/csf-scraper`. It needs no credentials or browser and always uses Rustls.
- `sat-cli csf scrape` command (`--rfc`/`--id-cif` or `--pdf`) printing that data as JSON without credentials.
- `sat_crawler::csf::parse_constancia` reads a CSF PDF offline into a typed `Constancia` (`Domicilio`, `ActividadEconomica`, `RegimenConstancia`, `Obligacion`): place and date of issue, persona física/moral identity, padrón status, address, and the economic activities, regimes (with `c_RegimenFiscal` codes) and obligations tables with start and end dates. Tables are rebuilt from glyph positions, so wrapped cells and tables continued on the next page are read; unreadable values are reported in `warnings` instead of failing the document.
- `sat-cli csf parse-pdf <FILE> [--compact]` printing that data as JSON.
- `CrawlerType::DownloadDeclarations` in `sat-crawler`: downloads declaration, acuse de recibo, and paid-declaration PDFs with e.firma. `DeclarationFilters` selects fiscal years, `DeclarationKind`s (SAT's "Declaraciones" tabs: `Provisional`, `DigitalPlatforms`, `Annual`, `Informative`), and documents; each kind maps to its SAT applications (`pstcdypisr` + `ptscdecprov`, `ptscpteweb/PlaTec`, `anualpf`, `pstcdi`), and `Declaration::source` records the application. Provisional and digital-platform declarations carry their `obligations` (code and name from "Consulta por obligación"), which identifies RESICO and other regimes. Each application signs in on its own IdP when needed; expired sessions are signed in again. Research notes and the catalog of SAT declaration applications are in `crates/sat-crawler/docs/declarations.md`.
- `sat-cli crawl download-declarations` (`--start-year`, `--end-year`, `--kind`, `--document`) saving PDFs under `<documents-folder>/declarations/` and skipping existing files.

### Changed

- `ServiceEndpoints::sat()` is renamed `ServiceEndpoints::cfdi()`.

### Fixed

- `MassDownloadClient::verify` no longer hides the SAT status when `CodEstatus` is not `5000` and `EstadoSolicitud` is `0`, empty, or missing. It returns `Ok` with `request_state: None` and the real `CodEstatus`/`Mensaje`. Unknown states, and `0` with `5000`, remain `MalformedResponse` and now include `CodEstatus` and `Mensaje`.
- `sat-cli` keeps the last known request state and package IDs when a later verification returns a non-success SAT status.
- `CrawlerType::DownloadCsf` with e.firma failed before signing in (`Could not find node with given id`): SAT answers an empty page when its e.firma form URL is opened directly. The login now opens SAT's login page, uses its "e.firma" button and waits for the form (up to 45 s), failing with `SAT did not show the e.firma sign-in form` when it never appears.
- `CrawlerType::DownloadCsf` with e.firma decided the sign-in outcome from the URL (having left `login.siat.sat.gob.mx/nidp`) and failed with `CSF FIEL login failed: Unknown error` when the page after submitting was neither elsewhere nor the form with a message. The outcome now comes from the page: SAT's message in `#divError` is a failure, the form being gone is a sign-in. The login also waits for SAT's page to read the certificate and key before signing, and the "Generar Constancia" error names the page the flow ended on.
- The CSF PDF request failed on Linux with `error sending request` (`dh key too small`): `rfcampc.siat.sat.gob.mx` prefers a DHE suite with a 1024-bit key, which OpenSSL 3 refuses. The crawler's download client (CSF PDF, invoice XML and PDF) now uses Rustls on every platform, so the server negotiates ECDHE.
