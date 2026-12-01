# sat-cfdi

Typed parser for Mexican SAT CFDI XML documents. It supports CFDI 3.3/4.0 and typed data for Pagos 2.0, Nómina 1.2, Carta Porte 3.1, and Timbre Fiscal Digital complements.

## Installation

```toml
[dependencies]
sat-cfdi = "0.1"
```

## Parse XML

```rust,no_run
use sat_cfdi::{parse, parse_bytes};

# fn example(xml: &str, bytes: &[u8]) -> Result<(), sat_cfdi::CfdiError> {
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
# fn example(invoice: &sat_cfdi::Invoice) {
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
let issued_at = sat_cfdi::parse_cfdi_datetime("2025-01-15T12:00:00")?;
let date = sat_cfdi::parse_cfdi_date("2025-01-15")?;
# Ok::<(), chrono::ParseError>(())
```
