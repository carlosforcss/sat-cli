use super::error::CsfClientError;
use super::page::parse_page;
use reqwest::Url;
use sat_parser::csf::{identifiers_from_pdf, validate_id_cif, Rfc, Taxpayer};
use std::time::Duration;

/// SAT's public QR validator, the page printed as a QR code on every CSF.
pub const QR_VALIDATOR_URL: &str =
    "https://siat.sat.gob.mx/app/qr/faces/pages/mobile/validadorqr.jsf";

/// Fetches the fiscal data SAT publishes for an RFC and idCIF. No e.firma or CIEC is involved.
///
/// Requests are never retried: the caller owns retry and rate policy.
#[derive(Debug, Clone)]
pub struct CsfClient {
    http: reqwest::Client,
    endpoint: Url,
}

impl CsfClient {
    pub fn new() -> Result<Self, CsfClientError> {
        Self::with_endpoint(QR_VALIDATOR_URL)
    }

    /// Targets a compatible endpoint, used by local integration tests.
    pub fn with_endpoint(endpoint: &str) -> Result<Self, CsfClientError> {
        let endpoint = Url::parse(endpoint)
            .map_err(|_| CsfClientError::InvalidEndpoint(endpoint.to_owned()))?;
        // The crawler enables `native-tls` too; this client is verified against Rustls.
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .user_agent(concat!("sat-crawler/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(CsfClientError::Client)?;
        Ok(Self { http, endpoint })
    }

    /// Downloads and parses the data for `rfc` and `id_cif`.
    pub async fn fetch(&self, rfc: &str, id_cif: &str) -> Result<Taxpayer, CsfClientError> {
        let rfc = Rfc::parse(rfc)?;
        let id_cif = validate_id_cif(id_cif)?;
        let html = self.download(&rfc, &id_cif).await?;
        parse_page(&html, &rfc, &id_cif)
    }

    /// Reads the RFC and idCIF from a CSF PDF, then behaves like [`CsfClient::fetch`].
    pub async fn fetch_from_pdf(&self, pdf: &[u8]) -> Result<Taxpayer, CsfClientError> {
        let identifiers = identifiers_from_pdf(pdf)?;
        self.fetch(identifiers.rfc.as_str(), &identifiers.id_cif)
            .await
    }

    async fn download(&self, rfc: &Rfc, id_cif: &str) -> Result<String, CsfClientError> {
        let mut url = self.endpoint.clone();
        url.query_pairs_mut()
            .append_pair("D1", "10")
            .append_pair("D2", "1")
            .append_pair("D3", &format!("{id_cif}_{}", rfc.as_str()));
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| CsfClientError::Request(error.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(CsfClientError::HttpStatus(status.as_u16()));
        }
        response
            .text()
            .await
            .map_err(|error| CsfClientError::Request(error.without_url()))
    }
}
