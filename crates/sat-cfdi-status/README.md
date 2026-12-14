# sat-cfdi-status

Client for SAT's public CFDI status service (`ConsultaCFDIService`), the service behind the QR code printed on every CFDI. It needs no e.firma, CIEC, browser or CAPTCHA: the issuer RFC, receiver RFC, total and UUID are enough.

```rust,no_run
use sat_cfdi_status::{CfdiState, CfdiStatusClient, CfdiStatusQuery};

# async fn example() -> Result<(), sat_cfdi_status::CfdiStatusError> {
let client = CfdiStatusClient::new()?;
let query = CfdiStatusQuery::new(
    "POT9207213D6",
    "DIM8701081LA",
    "2010.01",
    "CEE4BE01-ADFA-4DEB-8421-ADD60F0BEDAC",
)?;
let status = client.query(&query).await?;
if status.state == CfdiState::Cancelled {
    // …
}
# Ok(())
# }
```

## Contract

- `CfdiStatusQuery::new` validates before anything is sent: RFCs of 12 or 13 letters and digits (`Ñ` and `&` allowed), a non-negative decimal total with up to 6 decimals, a canonical `8-4-4-4-12` UUID. RFCs and UUID are trimmed and upper-cased.
- SAT compares the total by value: `100`, `100.0` and `100.00` find the same CFDI. A wrong total, an RFC swap or an unknown UUID all answer `No Encontrado`.
- `CfdiState::NotFound` is an answer, not an error. SAT fills the other fields of a not-found answer with leftover values; they are dropped (`None`).
- `cancellability`, `cancellation` and `efos` are `None` when SAT leaves them empty. Text SAT may add later is kept in the `Other(String)` variants, never an error. An unknown `Estado` is `MalformedResponse`.
- `efos`: `200` is `NotListed`, `100` is `Listed` (the issuer is on SAT's list of taxpayers who simulate operations).
- One HTTP request per call, 30-second timeout, Rustls with certificate verification. No retries, pacing or caching: the caller owns its retry and rate policy. `Request` and `HttpStatus` errors are worth retrying later; `SoapFault` and `MalformedResponse` usually are not.
- `CfdiStatusClient::with_endpoint` targets a compatible endpoint (local tests).
