# sat-cfdi

Typed parser for Mexican SAT CFDI XML. Supports CFDI 3.3/4.0 and typed Pagos 2.0, Nómina 1.2, Carta Porte 3.1, and Timbre Fiscal Digital data, plus CFDI de Retenciones e Información de Pagos 1.0/2.0 (`retention` module).

## Public entry points

```rust
use sat_cfdi::{parse, parse_bytes};

let invoice = parse(xml)?;
let invoice_from_bytes = parse_bytes(bytes)?;
# let _ = (invoice, invoice_from_bytes);
# Ok::<(), sat_cfdi::CfdiError>(())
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

## Verification

```bash
cargo test --package sat-cfdi
cargo clippy --package sat-cfdi --all-targets -- -D warnings
cargo package --package sat-cfdi --allow-dirty
```

Parser regression tests should use realistic minimized XML and assert typed values or error variants, not source text.
