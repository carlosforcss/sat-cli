//! Client for SAT's public CFDI status service (`ConsultaCFDIService`), the service behind the
//! QR code printed on every CFDI. It needs no credentials: the issuer RFC, receiver RFC, total
//! and UUID of a CFDI are enough to learn whether it is live or cancelled, whether and how it
//! can be cancelled, the state of a cancellation request, and whether the issuer is on SAT's
//! EFOS list.
//!
//! The client performs no retries and no pacing: the caller owns its retry and rate policy.

mod error;
mod query;
mod response;

use std::time::Duration;

pub use error::CfdiStatusError;
pub use query::CfdiStatusQuery;
pub use response::{Cancellability, CancellationStatus, CfdiState, CfdiStatus, EfosStatus};

/// SAT's production endpoint.
pub const STATUS_ENDPOINT: &str =
    "https://consultaqr.facturaelectronica.sat.gob.mx/ConsultaCFDIService.svc";
const SOAP_ACTION: &str = "http://tempuri.org/IConsultaCFDIService/Consulta";

/// Queries SAT's CFDI status service. Cheap to clone (the HTTP connection pool is shared).
#[derive(Debug, Clone)]
pub struct CfdiStatusClient {
    http: reqwest::Client,
    endpoint: reqwest::Url,
}

impl CfdiStatusClient {
    pub fn new() -> Result<Self, CfdiStatusError> {
        Self::with_endpoint(STATUS_ENDPOINT)
    }

    /// Targets a compatible endpoint, used by local integration tests.
    pub fn with_endpoint(endpoint: &str) -> Result<Self, CfdiStatusError> {
        let endpoint = reqwest::Url::parse(endpoint)
            .map_err(|_| CfdiStatusError::InvalidEndpoint(endpoint.to_owned()))?;
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .user_agent(concat!("sat-cfdi-status/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(CfdiStatusError::Client)?;
        Ok(Self { http, endpoint })
    }

    /// Asks SAT for the status of one CFDI. A CFDI SAT does not know (or whose data do not
    /// match: SAT compares the total by value, so `100`, `100.0` and `100.00` are the same) is
    /// `Ok` with [`CfdiState::NotFound`], never an error.
    pub async fn query(&self, query: &CfdiStatusQuery) -> Result<CfdiStatus, CfdiStatusError> {
        let body = soap_envelope(&query.printed_expression());
        let response = self
            .http
            .post(self.endpoint.clone())
            .header("Content-Type", "text/xml; charset=utf-8")
            .header("SOAPAction", SOAP_ACTION)
            .body(body)
            .send()
            .await
            .map_err(|e| CfdiStatusError::Request(e.without_url()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| CfdiStatusError::Request(e.without_url()))?;
        // A SOAP fault comes with HTTP 500; read it before treating the status as an error.
        if let Some(fault) = response::fault(&text) {
            return Err(fault);
        }
        if !status.is_success() {
            return Err(CfdiStatusError::HttpStatus(status.as_u16()));
        }
        response::parse(&text)
    }
}

fn soap_envelope(expression: &str) -> String {
    format!(
        "<soapenv:Envelope xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         xmlns:tem=\"http://tempuri.org/\"><soapenv:Header/><soapenv:Body><tem:Consulta>\
         <tem:expresionImpresa>{}</tem:expresionImpresa></tem:Consulta></soapenv:Body>\
         </soapenv:Envelope>",
        quick_xml::escape::escape(expression)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expression_is_escaped_inside_the_envelope() {
        let query = CfdiStatusQuery::new(
            "AÑ&010101AAA",
            "DIM8701081LA",
            "10.5",
            "cee4be01-adfa-4deb-8421-add60f0bedac",
        )
        .unwrap();
        let body = soap_envelope(&query.printed_expression());
        assert!(body.contains(
            "<tem:expresionImpresa>?re=AÑ&amp;amp;010101AAA&amp;rr=DIM8701081LA&amp;tt=10.5\
             &amp;id=CEE4BE01-ADFA-4DEB-8421-ADD60F0BEDAC</tem:expresionImpresa>"
        ));
    }
}
