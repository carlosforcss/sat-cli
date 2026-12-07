# sat-parser

One pure crate for all SAT document parsing: `cfdi/` (XML), `csf/` (Constancia PDF and taxpayer types), `declarations/` (declaration, acuse, payment and payment-form PDFs), `pdf/` (shared PDF layer: open/truncate at last `%%EOF`/decrypt/`catch_unwind`, positioned lines and words, `fold_str`). No network, async, or filesystem access; network code stays in `sat-crawler`. Everything below describes `cfdi/` (paths relative to `src/cfdi/`).

Typed parser for Mexican SAT CFDI XML. Supports CFDI 3.3/4.0 and typed Pagos 2.0, Nómina 1.2, Carta Porte 3.1, and Timbre Fiscal Digital data, plus CFDI de Retenciones e Información de Pagos 1.0/2.0 (`retention` module).

## Public entry points

```rust
use sat_parser::cfdi::{parse, parse_bytes};

let invoice = parse(xml)?;
let invoice_from_bytes = parse_bytes(bytes)?;
# let _ = (invoice, invoice_from_bytes);
# Ok::<(), sat_parser::cfdi::CfdiError>(())
```

- `parse(&str)` strips a UTF-8 BOM and rejects HTML error pages.
- `parse_bytes(&[u8])` requires UTF-8 and delegates to `parse`.
- Both return `CfdiError`; never panic or silently substitute defaults for a malformed document.
- `retention::parse_retention(&[u8])` parses Retenciones 1.0/2.0 with a namespace-aware element tree (not serde); a non-`Retenciones` root returns `CfdiError::NotRetention` so callers can fall back to `parse_bytes`.

## Data model

`Invoice` represents `cfdi:Comprobante`. Common convenience methods:

- `line_items()`
- `payments()`
- `payroll()`
- `freight_transport()`
- `fiscal_stamp_uuid()`

Amounts and SAT date strings remain `String` to avoid precision loss and preserve source values. Callers may opt into `parse_cfdi_datetime` or `parse_cfdi_date`.

## Complements

`Invoice::complement` is `Option<Complement>`. `Complement` has optional fields for fiscal-stamp attributes, payroll, payments, and freight transport. Unknown complement namespaces are currently ignored; do not document an enum-based `ComplementKind` API unless one exists in code.

Namespace declarations may live on the root CFDI element. `root_ns_decls`, `split_complement`, and `parse_complement` cooperate to preserve that context.

## Internal layout

| File | Responsibility |
|---|---|
| `invoice.rs` | Core CFDI structs and accessors |
| `catalogs.rs` | SAT code enums with forward-compatible unknown values (`from_code`, optional `label()`) |
| `retention.rs` | CFDI de Retenciones 1.0/2.0 model and parser; complements kept generically |
| `complement.rs` | Complement extraction and dispatch |
| `payment.rs` | Pagos 2.0 |
| `payroll.rs` | Nómina 1.2 |
| `freight.rs` | Carta Porte 3.1 |
| `error.rs` | Public parser errors |

Serde field names are the external JSON contract. Rename them only as an intentional breaking change.

## Other modules

| Path | Responsibility |
|---|---|
| `pdf/open.rs` | `PdfError`, truncation after the last `%%EOF`, `with_document`, `text_from_pdf`, test `minimal_pdf` builder |
| `pdf/layout.rs` | Glyphs → `Line`/`Word` with horizontal extents; `lines_from_fixture` for tests |
| `pdf/text.rs` | `fold`/`fold_str`/`fold_glyphs` accent and case folding |
| `csf/constancia.rs` | Offline CSF PDF parser over positioned text; fixtures in `csf/testdata/` |
| `csf/identifiers.rs`, `csf/pdf_identifiers.rs` | `Rfc`, `PersonKind`, idCIF validation; RFC/idCIF reader |
| `declarations/mod.rs`, `model.rs`, `error.rs` | `parse_declaration`, `PARSER_VERSION`, the output model (serde is the JSON contract), `DeclarationError`; `tests*.rs` + `testdata/` hold synthetic positioned-line fixtures (invented values) |
| `declarations/detect.rs`, `doc.rs`, `header.rs`, `form.rs` | Kind detection from page-1 title lines; header/body split per page; header label scanner (also legacy declaration grid); money/date parsing, cells, clusters and column groups |
| `declarations/concepts.rs`, `capture.rs`, `acknowledgement.rs`, `payment.rs`, `payment_form.rs` | Fully read documents: concept blocks, capture line and seal, acuse, payment record with bank block, annual installment form |
| `declarations/body.rs` | The body engine shared by declarations: clusters → headings, fields, tables with named columns (page-break joins, details under rows), 12-month `History` |
| `declarations/figures.rs`, `provisional.rs`, `annual.rs`, `diot.rs` | Per-family readers on top of the engine: obligations, payment block, personal deductions, DIOT sections; key-figure labels (`figures.rs`) |
| `csf/models.rs`, `csf/regimen_catalog.rs`, `csf/error.rs` | `Taxpayer`/`Identity`/`Regimen`, `c_RegimenFiscal` catalog, `CsfError` |

## Verification

```bash
cargo test --package sat-parser
cargo clippy --package sat-parser --all-targets -- -D warnings
cargo package --package sat-parser --allow-dirty
```

Parser regression tests should use realistic minimized XML and assert typed values or error variants, not source text.
