# sat-parser

Parsers for SAT documents, in one pure crate (no network, no async, nothing written to disk): CFDI and CFDI de Retenciones XML (`cfdi`), Constancia de Situación Fiscal PDFs (`csf`), SAT declaration PDFs (`declarations`), and the shared PDF layer they build on (`pdf`). The `cfdi` module supports CFDI 3.3/4.0 and typed data for Pagos 2.0, Nómina 1.2, Carta Porte 3.1, and Timbre Fiscal Digital complements.

## Installation

```toml
[dependencies]
sat-parser = "0.1"
```

## Parse XML (`sat_parser::cfdi`)

```rust,no_run
use sat_parser::cfdi::{parse, parse_bytes};

# fn example(xml: &str, bytes: &[u8]) -> Result<(), sat_parser::cfdi::CfdiError> {
let invoice = parse(xml)?;
let same_shape = parse_bytes(bytes)?;

println!("{}", invoice.total);
println!("{}", invoice.issuer.taxpayer_id);
println!("{:?}", invoice.document_type);
println!("{:?}", invoice.fiscal_stamp_uuid());
# let _ = same_shape;
# Ok(())
# }
```

Both entry points reject HTML error pages saved as XML with `CfdiError::NotCfdi`. `parse_bytes` also rejects non-UTF-8 input.

## Complements

`Invoice::complement` contains a flat `Complement` with optional typed fields:
Malformed data in a recognized complement is returned as `CfdiError` instead of being silently dropped. Unknown complement namespaces are ignored.


```rust,no_run
# fn example(invoice: &sat_parser::cfdi::Invoice) {
if let Some(complement) = &invoice.complement {
    println!("stamp UUID: {:?}", complement.uuid);
    println!("payments: {:?}", complement.payments);
    println!("payroll: {:?}", complement.payroll);
    println!("freight: {:?}", complement.freight_transport);
}
# }
```

Convenience methods are also available:

- `invoice.line_items()`
- `invoice.payments()`
- `invoice.payroll()`
- `invoice.freight_transport()`
- `invoice.fiscal_stamp_uuid()`

Amounts remain strings to avoid decimal precision loss. Date helpers convert SAT date formats when callers need `chrono` values:

```rust,no_run
let issued_at = sat_parser::cfdi::parse_cfdi_datetime("2025-01-15T12:00:00")?;
let date = sat_parser::cfdi::parse_cfdi_date("2025-01-15")?;
# Ok::<(), chrono::ParseError>(())
```

## CFDI de Retenciones e Información de Pagos

`sat_parser::cfdi::retention::parse_retention(&[u8])` reads constancias de retención 1.0 (`http://www.sat.gob.mx/esquemas/retencionpago/1`) and 2.0 (`.../retencionpago/2`) into one `Retention` model: version, stamp UUID and date, `FechaExp` as local wall time (a 1.0 UTC offset is dropped), `CveRetenc`, issuer, national or foreign receiver, period, totals with each withheld tax (1.0 tax codes `01`–`03` normalized to `001`–`003`), and the related retention (2.0).

```rust,no_run
use sat_parser::cfdi::retention::parse_retention;
use sat_parser::cfdi::{RetentionKey, RetentionPaymentType};

# fn example(bytes: &[u8]) -> Result<(), sat_parser::cfdi::CfdiError> {
let retention = parse_retention(bytes)?;
println!("{:?}", RetentionKey::from_code(&retention.key).label());
for tax in &retention.totals.withheld_taxes {
    println!("{} {:?}", tax.amount, RetentionPaymentType::from_code(&tax.payment_type).label());
}
for complement in &retention.complements {
    println!("{} {:?}", complement.name, complement.fields);
}
# Ok(())
# }
```

Complements (Dividendos, Intereses, Pagosaextranjeros, ServiciosPlataformasTecnologicas, …) are kept generically: local name, namespace, `Version`, and every attribute in document order, nested ones as `"Child.Attr"`. A root other than `Retenciones` is `CfdiError::NotRetention`, an unknown namespace or version is `CfdiError::UnsupportedRetention`, and missing or invalid required data is `CfdiError::InvalidRetention`.

`RetentionKey` (c_CveRetenc) and `RetentionPaymentType` (c_TipoPagoRet, including the 1.0 literals "Pago definitivo"/"Pago provisional") provide `label()`; every catalog enum has `from_code`.

## Constancia de Situación Fiscal (`sat_parser::csf`)

`csf::parse_constancia(bytes)` reads everything a Constancia de Situación Fiscal PDF states into a `Constancia`: RFC, idCIF, place and date of issue, identity (`Identity::Fisica` or `Identity::Moral`), nombre comercial, padrón status and dates, `domicilio`, and the `actividades`, `regimenes` (with `c_RegimenFiscal` code) and `obligaciones` tables. `csf::identifiers_from_pdf(bytes)` reads only the RFC and idCIF. The module also holds the types for the data SAT's public QR validator publishes (`Taxpayer`, `Identity`, `Regimen`), `Rfc`/`PersonKind` validation and the regime catalog; fetching and scraping the validator page is `sat_crawler::csf`. Errors are `csf::CsfError`. A document that is a CSF but has unreadable parts is returned with `warnings` instead of failing.

```rust,no_run
# fn example() -> Result<(), Box<dyn std::error::Error>> {
let constancia = sat_parser::csf::parse_constancia(&std::fs::read("csf.pdf")?)?;
for obligacion in &constancia.obligaciones {
    println!("{} — {}", obligacion.descripcion, obligacion.vencimiento);
}
# Ok(())
# }
```

## Declarations (`sat_parser::declarations`)

`declarations::parse_declaration(bytes)` reads a SAT declaration PDF — a declaration, acuse de recibo, "información registrada de pagos" record or annual installment payment form; provisional, annual or DIOT; current or legacy renderer — into a `ParsedDeclaration`. Acuses, payment records and payment forms are read completely (header, concepts, capture line, bank payment, installments, digital seal); declaration bodies are read into sections of label/value fields (with `amount_cents`), tables with named columns (CFDI count tables, `Total` rows), typed 12-month histories (month, amount, status, operation number, filing date) and `key_figures` (ingresos, deducciones, base gravable, impuesto a cargo/a favor, retenciones, IVA causado/acreditable, cantidad a pagar…); whatever is not recognized stays verbatim and is reported in `warnings`. Parsing is partial: only an unreadable PDF, an unrecognized document type or a missing operation number is a `DeclarationError`; everything else unexpected is a `warnings` entry (never quoting the document). Money is `i64` centavos; dates are Mexico local time. Bump `PARSER_VERSION` with every change to the output shape or semantics. The output model is described in [`docs/declarations.md`](docs/declarations.md).

```rust,no_run
use sat_parser::declarations::{parse_declaration, Body};

# fn example() -> Result<(), Box<dyn std::error::Error>> {
let parsed = parse_declaration(&std::fs::read("acuse.pdf")?)?;
println!("{} {:?}", parsed.header.operation_number, parsed.document);
if let Body::Acknowledgement { concepts, capture_line, .. } = &parsed.body {
    for concept in concepts {
        println!("{} {:?}", concept.name, concept.cantidad_a_pagar);
    }
    if let Some(line) = capture_line {
        println!("{} {:?}", line.value, line.total_to_pay);
    }
}
for warning in &parsed.warnings {
    eprintln!("{warning}");
}
# Ok(())
# }
```

## PDF layer (`sat_parser::pdf`)

Every PDF parser opens documents through this layer: the bytes are truncated after the last `%%EOF` (real SAT declaration PDFs are a valid PDF followed by an HTML page, which `pdf-extract` rejects), encrypted files are opened with the empty password, and extractor panics become `PdfError`. Glyph positions are grouped into lines and words so tables can be rebuilt by column; accent- and case-insensitive label matching (`fold_str`) lives here too. Only `PdfError` is public; the rest is crate-internal.
