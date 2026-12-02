# sat-csf

Reusable Rust scraper for the fiscal data behind a SAT *Constancia de Situación Fiscal* (CSF).

Every CSF prints a QR code that opens SAT's public validator page. This crate requests that page for an RFC and idCIF and parses it into a typed `Taxpayer`: identity (persona física or moral), registered address, taxpayer status, and fiscal regimes with their `c_RegimenFiscal` codes. No e.firma, CIEC, browser, or CAPTCHA is involved, and the crate never writes files. The approach and field set follow [`phpcfdi/csf-scraper`](https://github.com/phpcfdi/csf-scraper) (MIT).

```rust,no_run
use sat_csf::CsfClient;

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

## Contract

- The RFC is validated (12 characters = moral, 13 = física) and upper-cased; the idCIF must be ASCII alphanumeric because it is placed in the SAT URL. Invalid input fails before any request.
- Rows are matched by their SAT label, not by position. Unknown labels are kept in `extra_data`; a page with no recognized label is `UnrecognizedPage`.
- Text fields are SAT's values with whitespace normalized; blank or missing values are `""`. Dates are ISO `NaiveDate`, `None` when SAT omits them. `regimen_id` is `None` for regime texts outside the bundled catalog.
- SAT's "no information" answer is `CsfError::NotFound(message)` with SAT's own message. HTTP failures are `HttpStatus`; transport failures are `Request`, whose text never includes the RFC or idCIF.
- Requests are not retried. Callers own retry and rate policy.
- PDF text is extracted in-process (`pdf-extract`); no `pdftotext` install is needed. Only the `RFC:` and `idCIF:` lines are read.
- Transport is Rustls with normal certificate validation.

Use `CsfClient::with_endpoint` for compatible private endpoints and local tests.

## Fixtures

Test HTML fixtures `scrap_*.html`, `error.html`, and `csf-content.txt` come from `phpcfdi/csf-scraper` under its MIT license (`tests/fixtures/LICENSE-phpcfdi-csf-scraper`).
