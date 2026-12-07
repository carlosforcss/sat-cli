# sat-mass-download

Reusable Rust client for SAT Descarga Masiva v1.5 using e.firma credentials, for CFDI XML and for CFDI de Retenciones e Información de Pagos XML.

The crate owns certificate validation, deterministic SOAP/XMLDSIG signing, HTTP requests, token refresh, and typed SAT responses. Host applications own persistence, polling schedules, ZIP storage, and extraction. Transport uses Rustls; OpenSSL is limited to certificate, private-key, and signature operations.

```rust,no_run
use chrono::{Duration, Utc};
use sat_mass_download::{DownloadDirection, Fiel, MassDownloadClient, Query};

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let certificate = std::fs::read("certificate.cer")?;
let private_key = std::fs::read("private.key")?;
let fiel = Fiel::from_der(certificate, private_key, b"key-passphrase")?;
let mut client = MassDownloadClient::new(fiel);

let end = Utc::now().naive_utc();
let query = Query::new(end - Duration::days(1), end, DownloadDirection::Issued)?;
let submitted = client.submit(&query).await?;
if let Some(request_id) = submitted.request_id {
    let verification = client.verify(&request_id).await?;
    for package_id in verification.package_ids {
        let package = client.download(&package_id).await?;
        // Persist package.package before extracting it.
    }
}
# Ok(())
# }
```

## Contract

- `Fiel::from_der` accepts an X.509 DER certificate and encrypted PKCS#8 DER private key. It rejects mismatched, expired, not-yet-valid, and CSD (`OU`-bearing) credentials.
- `Query` covers regular issued and received CFDI XML for a period within the six-year SAT limit.
- `authenticate`, `submit`, `verify`, and `download` are explicit operations. There is no polling, sleeping, filesystem access, or ZIP extraction.
- Authentication tokens are reused and refreshed 30 seconds before their JWT expiration.
- `submit` and `download` are never automatically retried: a submit may already have created a request, and SAT limits package downloads.
- Well-formed SAT business statuses, including non-`5000` results, are returned to the caller. Transport failures, SOAP faults, signature failures, and malformed responses are errors.
- `verify` distinguishes two codes: `status` (`CodEstatus`) is the outcome of the verification call, while `request_code` (`CodigoEstadoSolicitud`) is the outcome of the registered request. When `status.code` is not `5000`, SAT may answer with `EstadoSolicitud="0"` or no state at all; the result is then `Ok` with `request_state: None`, no `request_code`, no `cfdi_count`, and no `package_ids`. Always check `status.is_success()` before reading `request_state`. `404` ("Error no controlado") is documented by SAT as retryable; SAT does not document a required delay between `submit` and the first `verify`, so consumers should wait briefly before verifying.
- An unrecognized `EstadoSolicitud`, or `0` alongside `CodEstatus="5000"`, is `MalformedResponse`; the message always includes `CodEstatus` and `Mensaje`.

## Services

SAT serves CFDI and retenciones from separate hosts with identical requests, signing, responses, and limits. `MassDownloadClient::new(fiel)` uses the CFDI endpoints (`ServiceEndpoints::cfdi()`). For constancias de retención use the retention endpoints:

```rust,no_run
use sat_mass_download::{Fiel, MassDownloadClient, MassDownloadService, ServiceEndpoints};

# fn example(fiel: Fiel) {
let client = MassDownloadClient::with_endpoints(fiel, ServiceEndpoints::retentions());
// Equivalent: MassDownloadService::Retentions.endpoints()
# let _ = client;
# }
```

`MassDownloadService` (`Cfdi` by default, `Retentions`) serializes as `"cfdi"`/`"retentions"` for hosts that store which service a request belongs to; verify and download a request with the same service that submitted it.

Use `MassDownloadClient::with_endpoints` with `ServiceEndpoints::new` for compatible private endpoints and local integration tests.
