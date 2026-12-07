use crate::xml::{XmlDocument, XmlNode};
use crate::{
    DownloadDirection, DownloadResult, Fiel, MassDownloadError, Query, RequestState, ServiceStatus,
    SubmitResult, VerifyResult,
};
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::{Duration, SecondsFormat, Utc};
use openssl::hash::MessageDigest;
use openssl::sign::Signer;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

const SOAP_NAMESPACE: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const SERVICE_NAMESPACE: &str = "http://DescargaMasivaTerceros.sat.gob.mx";
const AUTH_NAMESPACE: &str = "http://DescargaMasivaTerceros.gob.mx";
const DSIG_NAMESPACE: &str = "http://www.w3.org/2000/09/xmldsig#";
const EXCLUSIVE_C14N: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const WS_SECURITY: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const WS_UTILITY: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd";
const X509_VALUE_TYPE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-x509-token-profile-1.0#X509v3";
const BASE64_ENCODING_TYPE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary";

const AUTH_ACTION: &str = "http://DescargaMasivaTerceros.gob.mx/IAutenticacion/Autentica";
const VERIFY_ACTION: &str = "http://DescargaMasivaTerceros.sat.gob.mx/IVerificaSolicitudDescargaService/VerificaSolicitudDescarga";
const DOWNLOAD_ACTION: &str =
    "http://DescargaMasivaTerceros.sat.gob.mx/IDescargaMasivaTercerosService/Descargar";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceEndpoints {
    pub authenticate: String,
    pub submit: String,
    pub verify: String,
    pub download: String,
}

impl ServiceEndpoints {
    pub fn new(
        authenticate: impl Into<String>,
        submit: impl Into<String>,
        verify: impl Into<String>,
        download: impl Into<String>,
    ) -> Self {
        Self {
            authenticate: authenticate.into(),
            submit: submit.into(),
            verify: verify.into(),
            download: download.into(),
        }
    }

    /// SAT Descarga Masiva endpoints for CFDI (facturas).
    pub fn cfdi() -> Self {
        Self::new(
            "https://cfdidescargamasivasolicitud.clouda.sat.gob.mx/Autenticacion/Autenticacion.svc",
            "https://cfdidescargamasivasolicitud.clouda.sat.gob.mx/SolicitaDescargaService.svc",
            "https://cfdidescargamasivasolicitud.clouda.sat.gob.mx/VerificaSolicitudDescargaService.svc",
            "https://cfdidescargamasiva.clouda.sat.gob.mx/DescargaMasivaService.svc",
        )
    }

    /// SAT Descarga Masiva endpoints for CFDI de Retenciones e Información de Pagos.
    /// Requests, signing, and responses are identical to [`ServiceEndpoints::cfdi`].
    pub fn retentions() -> Self {
        Self::new(
            "https://retendescargamasivasolicitud.clouda.sat.gob.mx/Autenticacion/Autenticacion.svc",
            "https://retendescargamasivasolicitud.clouda.sat.gob.mx/SolicitaDescargaService.svc",
            "https://retendescargamasivasolicitud.clouda.sat.gob.mx/VerificaSolicitudDescargaService.svc",
            "https://retendescargamasiva.clouda.sat.gob.mx/DescargaMasivaService.svc",
        )
    }
}

/// Document family served by SAT Descarga Masiva.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MassDownloadService {
    /// CFDI (facturas).
    #[default]
    Cfdi,
    /// CFDI de Retenciones e Información de Pagos.
    Retentions,
}

impl MassDownloadService {
    pub fn endpoints(self) -> ServiceEndpoints {
        match self {
            Self::Cfdi => ServiceEndpoints::cfdi(),
            Self::Retentions => ServiceEndpoints::retentions(),
        }
    }

    /// The serde name: `"cfdi"` or `"retentions"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cfdi => "cfdi",
            Self::Retentions => "retentions",
        }
    }
}

struct AuthenticationToken {
    value: String,
    expires_at: i64,
}

pub struct MassDownloadClient {
    fiel: Fiel,
    endpoints: ServiceEndpoints,
    http: reqwest::Client,
    token: Option<AuthenticationToken>,
}

impl MassDownloadClient {
    pub fn new(fiel: Fiel) -> Self {
        Self::with_endpoints(fiel, ServiceEndpoints::cfdi())
    }

    pub fn with_endpoints(fiel: Fiel, endpoints: ServiceEndpoints) -> Self {
        Self {
            fiel,
            endpoints,
            http: reqwest::Client::new(),
            token: None,
        }
    }

    pub async fn authenticate(&mut self) -> Result<(), MassDownloadError> {
        let envelope = self.authentication_envelope()?;
        let endpoint = self.endpoints.authenticate.clone();
        let response = self.send(&endpoint, AUTH_ACTION, envelope, None).await?;
        let document = XmlDocument::parse(&response)?;
        let token = document
            .node("autenticaresult")
            .map(|node| node.text.trim())
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                MassDownloadError::MalformedResponse(
                    "authentication response has no AutenticaResult token".to_owned(),
                )
            })?
            .to_owned();
        let expires_at = jwt_expiration(&token)?;
        self.token = Some(AuthenticationToken {
            value: token,
            expires_at,
        });
        Ok(())
    }

    pub async fn submit(&mut self, query: &Query) -> Result<SubmitResult, MassDownloadError> {
        self.ensure_authenticated().await?;
        let (envelope, action_name) = self.submit_envelope(query)?;
        let action = format!("{SERVICE_NAMESPACE}/ISolicitaDescargaService/{action_name}");
        let endpoint = self.endpoints.submit.clone();
        let token = self.current_token()?.to_owned();
        let response = self
            .send(&endpoint, &action, envelope, Some(&token))
            .await?;
        parse_submit_response(&response)
    }

    pub async fn verify(&mut self, request_id: &str) -> Result<VerifyResult, MassDownloadError> {
        self.ensure_authenticated().await?;
        let envelope = self.verify_envelope(request_id)?;
        let endpoint = self.endpoints.verify.clone();
        let token = self.current_token()?.to_owned();
        let response = self
            .send(&endpoint, VERIFY_ACTION, envelope, Some(&token))
            .await?;
        parse_verify_response(&response)
    }

    pub async fn download(
        &mut self,
        package_id: &str,
    ) -> Result<DownloadResult, MassDownloadError> {
        self.ensure_authenticated().await?;
        let envelope = self.download_envelope(package_id)?;
        let endpoint = self.endpoints.download.clone();
        let token = self.current_token()?.to_owned();
        let response = self
            .send(&endpoint, DOWNLOAD_ACTION, envelope, Some(&token))
            .await?;
        parse_download_response(&response)
    }

    async fn ensure_authenticated(&mut self) -> Result<(), MassDownloadError> {
        let refresh_before = Utc::now().timestamp() + 30;
        if self
            .token
            .as_ref()
            .is_none_or(|token| token.expires_at <= refresh_before)
        {
            self.authenticate().await?;
        }
        Ok(())
    }

    fn current_token(&self) -> Result<&str, MassDownloadError> {
        self.token
            .as_ref()
            .map(|token| token.value.as_str())
            .ok_or_else(|| MassDownloadError::InvalidToken("token is unavailable".to_owned()))
    }

    async fn send(
        &self,
        endpoint: &str,
        soap_action: &str,
        envelope: String,
        token: Option<&str>,
    ) -> Result<String, MassDownloadError> {
        let mut request = self
            .http
            .post(endpoint)
            .header(CONTENT_TYPE, "text/xml; charset=utf-8")
            .header("SOAPAction", soap_action)
            .body(envelope);
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("WRAP access_token=\"{token}\""));
        }

        let response = request.send().await?;
        let status = response.status();
        let body = response.text().await?;
        if !status.is_success() {
            if let Err(fault @ MassDownloadError::SoapFault { .. }) = XmlDocument::parse(&body) {
                return Err(fault);
            }
            return Err(MassDownloadError::HttpStatus {
                status: status.as_u16(),
                body,
            });
        }
        Ok(body)
    }

    fn authentication_envelope(&self) -> Result<String, MassDownloadError> {
        let created = Utc::now();
        let expires = created + Duration::minutes(5);
        let created = created.to_rfc3339_opts(SecondsFormat::Millis, true);
        let expires = expires.to_rfc3339_opts(SecondsFormat::Millis, true);
        let token_id = format!("uuid-{}-1", Uuid::new_v4());
        let timestamp = format!(
            "<u:Timestamp xmlns:u=\"{WS_UTILITY}\" u:Id=\"_0\"><u:Created>{created}</u:Created><u:Expires>{expires}</u:Expires></u:Timestamp>"
        );
        let key_info = format!(
            "<KeyInfo><o:SecurityTokenReference><o:Reference URI=\"#{token_id}\" ValueType=\"{X509_VALUE_TYPE}\"></o:Reference></o:SecurityTokenReference></KeyInfo>"
        );
        let signature = self.signature(&timestamp, "#_0", key_info)?;
        let certificate = STANDARD.encode(self.fiel.certificate_der()?);

        Ok(format!(
            "<s:Envelope xmlns:s=\"{SOAP_NAMESPACE}\" xmlns:u=\"{WS_UTILITY}\"><s:Header><o:Security xmlns:o=\"{WS_SECURITY}\" s:mustUnderstand=\"1\"><u:Timestamp u:Id=\"_0\"><u:Created>{created}</u:Created><u:Expires>{expires}</u:Expires></u:Timestamp><o:BinarySecurityToken u:Id=\"{token_id}\" ValueType=\"{X509_VALUE_TYPE}\" EncodingType=\"{BASE64_ENCODING_TYPE}\">{certificate}</o:BinarySecurityToken>{signature}</o:Security></s:Header><s:Body><Autentica xmlns=\"{AUTH_NAMESPACE}\"></Autentica></s:Body></s:Envelope>"
        ))
    }

    fn submit_envelope(&self, query: &Query) -> Result<(String, &'static str), MassDownloadError> {
        let node_name = match query.direction() {
            DownloadDirection::Issued => "SolicitaDescargaEmitidos",
            DownloadDirection::Received => "SolicitaDescargaRecibidos",
        };
        let attributes = query
            .attributes(self.fiel.rfc())
            .into_iter()
            .map(|(name, value)| format!("{name}=\"{}\"", escape_xml(&value)))
            .collect::<Vec<_>>()
            .join(" ");
        let target = format!(
            "<des:{node_name} xmlns:des=\"{SERVICE_NAMESPACE}\"><des:solicitud {attributes}></des:solicitud></des:{node_name}>"
        );
        let signature = self.signature(&target, "", self.key_info()?)?;
        let envelope = format!(
            "<s:Envelope xmlns:s=\"{SOAP_NAMESPACE}\" xmlns:des=\"{SERVICE_NAMESPACE}\" xmlns:xd=\"{DSIG_NAMESPACE}\"><s:Header></s:Header><s:Body><des:{node_name}><des:solicitud {attributes}>{signature}</des:solicitud></des:{node_name}></s:Body></s:Envelope>"
        );
        Ok((envelope, node_name))
    }

    fn verify_envelope(&self, request_id: &str) -> Result<String, MassDownloadError> {
        let request_id = escape_xml(request_id);
        let rfc = escape_xml(self.fiel.rfc());
        let target = format!(
            "<des:VerificaSolicitudDescarga xmlns:des=\"{SERVICE_NAMESPACE}\"><des:solicitud IdSolicitud=\"{request_id}\" RfcSolicitante=\"{rfc}\"></des:solicitud></des:VerificaSolicitudDescarga>"
        );
        let signature = self.signature(&target, "", self.key_info()?)?;
        Ok(format!(
            "<s:Envelope xmlns:s=\"{SOAP_NAMESPACE}\" xmlns:des=\"{SERVICE_NAMESPACE}\" xmlns:xd=\"{DSIG_NAMESPACE}\"><s:Header></s:Header><s:Body><des:VerificaSolicitudDescarga><des:solicitud IdSolicitud=\"{request_id}\" RfcSolicitante=\"{rfc}\">{signature}</des:solicitud></des:VerificaSolicitudDescarga></s:Body></s:Envelope>"
        ))
    }

    fn download_envelope(&self, package_id: &str) -> Result<String, MassDownloadError> {
        let package_id = escape_xml(package_id);
        let rfc = escape_xml(self.fiel.rfc());
        let target = format!(
            "<des:PeticionDescargaMasivaTercerosEntrada xmlns:des=\"{SERVICE_NAMESPACE}\"><des:peticionDescarga IdPaquete=\"{package_id}\" RfcSolicitante=\"{rfc}\"></des:peticionDescarga></des:PeticionDescargaMasivaTercerosEntrada>"
        );
        let signature = self.signature(&target, "", self.key_info()?)?;
        Ok(format!(
            "<s:Envelope xmlns:s=\"{SOAP_NAMESPACE}\" xmlns:des=\"{SERVICE_NAMESPACE}\" xmlns:xd=\"{DSIG_NAMESPACE}\"><s:Header></s:Header><s:Body><des:PeticionDescargaMasivaTercerosEntrada><des:peticionDescarga IdPaquete=\"{package_id}\" RfcSolicitante=\"{rfc}\">{signature}</des:peticionDescarga></des:PeticionDescargaMasivaTercerosEntrada></s:Body></s:Envelope>"
        ))
    }

    fn signature(
        &self,
        canonical_target: &str,
        reference_uri: &str,
        key_info: String,
    ) -> Result<String, MassDownloadError> {
        let digest = STANDARD.encode(openssl::sha::sha1(canonical_target.as_bytes()));
        let canonical_signed_info = format!(
            "<SignedInfo xmlns=\"{DSIG_NAMESPACE}\"><CanonicalizationMethod Algorithm=\"{EXCLUSIVE_C14N}\"></CanonicalizationMethod><SignatureMethod Algorithm=\"{DSIG_NAMESPACE}rsa-sha1\"></SignatureMethod><Reference URI=\"{}\"><Transforms><Transform Algorithm=\"{EXCLUSIVE_C14N}\"></Transform></Transforms><DigestMethod Algorithm=\"{DSIG_NAMESPACE}sha1\"></DigestMethod><DigestValue>{digest}</DigestValue></Reference></SignedInfo>",
            escape_xml(reference_uri)
        );
        let mut signer = Signer::new(MessageDigest::sha1(), &self.fiel.private_key)
            .map_err(|error| MassDownloadError::Signature(error.to_string()))?;
        signer
            .update(canonical_signed_info.as_bytes())
            .map_err(|error| MassDownloadError::Signature(error.to_string()))?;
        let signature_value = signer
            .sign_to_vec()
            .map_err(|error| MassDownloadError::Signature(error.to_string()))?;
        let signed_info = canonical_signed_info.replacen(
            &format!("<SignedInfo xmlns=\"{DSIG_NAMESPACE}\">"),
            "<SignedInfo>",
            1,
        );
        Ok(format!(
            "<Signature xmlns=\"{DSIG_NAMESPACE}\">{signed_info}<SignatureValue>{}</SignatureValue>{key_info}</Signature>",
            STANDARD.encode(signature_value)
        ))
    }

    fn key_info(&self) -> Result<String, MassDownloadError> {
        let issuer = escape_xml(&self.fiel.issuer_name()?);
        let serial = self.fiel.certificate_serial()?;
        let certificate = STANDARD.encode(self.fiel.certificate_der()?);
        Ok(format!(
            "<KeyInfo><X509Data><X509IssuerSerial><X509IssuerName>{issuer}</X509IssuerName><X509SerialNumber>{serial}</X509SerialNumber></X509IssuerSerial><X509Certificate>{certificate}</X509Certificate></X509Data></KeyInfo>"
        ))
    }
}

fn parse_submit_response(source: &str) -> Result<SubmitResult, MassDownloadError> {
    let document = XmlDocument::parse(source)?;
    let result = document
        .node("solicitadescargaemitidosresult")
        .or_else(|| document.node("solicitadescargarecibidosresult"))
        .ok_or_else(|| {
            MassDownloadError::MalformedResponse("submit response result is missing".to_owned())
        })?;
    Ok(SubmitResult {
        status: service_status(result)?,
        request_id: nonempty_attribute(result, "idsolicitud"),
    })
}

fn parse_verify_response(source: &str) -> Result<VerifyResult, MassDownloadError> {
    let document = XmlDocument::parse(source)?;
    let result = document
        .node("verificasolicituddescargaresult")
        .ok_or_else(|| {
            MassDownloadError::MalformedResponse("verify response result is missing".to_owned())
        })?;
    let status = service_status(result)?;
    let malformed_state = |detail: String| {
        MassDownloadError::MalformedResponse(format!(
            "{detail}; CodEstatus={}, Mensaje={:?}",
            status.code, status.message
        ))
    };
    let state_value = result
        .attribute("estadosolicitud")
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if !status.is_success() && state_value.is_none_or(|value| value == "0") {
        return Ok(VerifyResult {
            status,
            request_state: None,
            request_code: None,
            cfdi_count: None,
            package_ids: Vec::new(),
        });
    }
    let state_value =
        state_value.ok_or_else(|| malformed_state("missing EstadoSolicitud".to_owned()))?;
    let state = state_value
        .parse::<i64>()
        .map_err(|_| malformed_state(format!("invalid EstadoSolicitud value {state_value:?}")))?;
    let request_state = match state {
        1..=6 => RequestState::try_from(state as u8)
            .map_err(|state| malformed_state(format!("unknown EstadoSolicitud value {state}")))?,
        state => {
            return Err(malformed_state(format!(
                "unknown EstadoSolicitud value {state}"
            )));
        }
    };
    let cfdi_count = result
        .attribute("numerocfdis")
        .filter(|value| !value.is_empty())
        .map(|value| {
            value.parse::<u64>().map_err(|_| {
                MassDownloadError::MalformedResponse(format!("invalid NumeroCFDIs value {value}"))
            })
        })
        .transpose()?;
    let package_ids = document
        .nodes("idspaquetes")
        .map(|node| node.text.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect();

    Ok(VerifyResult {
        status,
        request_state: Some(request_state),
        request_code: nonempty_attribute(result, "codigoestadosolicitud"),
        cfdi_count,
        package_ids,
    })
}

fn parse_download_response(source: &str) -> Result<DownloadResult, MassDownloadError> {
    let document = XmlDocument::parse(source)?;
    let response = document.node("respuesta").ok_or_else(|| {
        MassDownloadError::MalformedResponse("download response status is missing".to_owned())
    })?;
    let status = service_status(response)?;
    let package = if status.is_success() {
        let encoded = document
            .node("paquete")
            .map(|node| node.text.trim())
            .filter(|package| !package.is_empty())
            .ok_or_else(|| {
                MassDownloadError::MalformedResponse(
                    "successful download response has no package".to_owned(),
                )
            })?;
        Some(STANDARD.decode(encoded).map_err(|error| {
            MassDownloadError::MalformedResponse(format!("invalid package base64: {error}"))
        })?)
    } else {
        None
    };
    Ok(DownloadResult { status, package })
}

fn service_status(node: &XmlNode) -> Result<ServiceStatus, MassDownloadError> {
    let code = node
        .attribute("codestatus")
        .filter(|code| !code.is_empty())
        .ok_or_else(|| {
            MassDownloadError::MalformedResponse(format!("{} has no CodEstatus", node.local_name))
        })?
        .to_owned();
    let message = node.attribute("mensaje").unwrap_or_default().to_owned();
    Ok(ServiceStatus { code, message })
}

fn nonempty_attribute(node: &XmlNode, name: &str) -> Option<String> {
    node.attribute(name)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn jwt_expiration(token: &str) -> Result<i64, MassDownloadError> {
    let payload = token
        .split('.')
        .nth(1)
        .ok_or_else(|| MassDownloadError::InvalidToken("JWT payload is missing".to_owned()))?;
    let decoded = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| URL_SAFE.decode(payload))
        .map_err(|error| MassDownloadError::InvalidToken(error.to_string()))?;
    let value: Value = serde_json::from_slice(&decoded)
        .map_err(|error| MassDownloadError::InvalidToken(error.to_string()))?;
    value
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or_else(|| MassDownloadError::InvalidToken("JWT exp claim is missing".to_owned()))
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            character => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::tests::{fixture, PASSPHRASE};
    use chrono::{NaiveDate, Timelike};
    use openssl::sign::Verifier;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client() -> MassDownloadClient {
        let (certificate, key) = fixture(false);
        MassDownloadClient::new(Fiel::from_der(certificate, key, PASSPHRASE).unwrap())
    }

    #[test]
    fn generated_submit_signature_verifies_cryptographically() {
        let client = client();
        let start = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let end = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(23, 59, 59)
            .unwrap();
        let query = Query::new(start, end, DownloadDirection::Issued).unwrap();
        let (envelope, _) = client.submit_envelope(&query).unwrap();
        verify_envelope_signature(&client, &envelope);
        assert!(envelope.contains("EstadoComprobante=\"Todos\" FechaFinal="));
        assert!(envelope.contains("RfcEmisor=\"AAA010101AAA\""));
    }

    #[test]
    fn generated_authentication_signature_verifies_cryptographically() {
        let client = client();
        let envelope = client.authentication_envelope().unwrap();
        verify_envelope_signature(&client, &envelope);
    }

    fn verify_envelope_signature(client: &MassDownloadClient, envelope: &str) {
        let start = envelope.find("<SignedInfo>").unwrap();
        let end = envelope.find("</SignedInfo>").unwrap() + "</SignedInfo>".len();
        let canonical = envelope[start..end].replacen(
            "<SignedInfo>",
            &format!("<SignedInfo xmlns=\"{DSIG_NAMESPACE}\">"),
            1,
        );
        let signature_start = envelope.find("<SignatureValue>").unwrap() + "<SignatureValue>".len();
        let signature_end = envelope.find("</SignatureValue>").unwrap();
        let signature = STANDARD
            .decode(&envelope[signature_start..signature_end])
            .unwrap();
        let public_key = client.fiel.certificate.public_key().unwrap();
        let mut verifier = Verifier::new(MessageDigest::sha1(), &public_key).unwrap();
        verifier.update(canonical.as_bytes()).unwrap();
        assert!(verifier.verify(&signature).unwrap());
    }
    #[test]
    fn preserves_non_success_verify_status_when_state_is_zero() {
        let result = parse_verify_response(
            r#"<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus="404" EstadoSolicitud="0" Mensaje="Error no controlado"/></Body></Envelope>"#,
        )
        .unwrap();

        assert_eq!(result.status.code, "404");
        assert_eq!(result.status.message, "Error no controlado");
        assert_eq!(result.request_state, None);
        assert_eq!(result.request_code, None);
        assert_eq!(result.cfdi_count, None);
        assert!(result.package_ids.is_empty());
    }

    #[test]
    fn preserves_non_success_verify_status_when_state_is_missing_or_empty() {
        for state_attribute in ["", r#" EstadoSolicitud="""#] {
            let response = format!(
                r#"<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus="5004"{state_attribute} Mensaje="No se encontró la información"/></Body></Envelope>"#
            );
            let result = parse_verify_response(&response).unwrap();

            assert_eq!(result.status.code, "5004");
            assert_eq!(result.request_state, None);
        }
    }

    #[test]
    fn rejects_zero_state_on_success_without_hiding_service_status() {
        let error = parse_verify_response(
            r#"<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus="5000" EstadoSolicitud="0" Mensaje="Solicitud recibida con éxito"/></Body></Envelope>"#,
        )
        .unwrap_err();
        let message = error.to_string();

        assert!(matches!(error, MassDownloadError::MalformedResponse(_)));
        assert!(message.contains("unknown EstadoSolicitud value 0"));
        assert!(message.contains("CodEstatus=5000"));
        assert!(message.contains("Solicitud recibida con éxito"));
    }

    #[test]
    fn parses_phpcfdi_submit_and_verify_fixtures() {
        let submit = parse_submit_response(
            r#"<s:Envelope xmlns:s="urn:s"><s:Body><SolicitaDescargaEmitidosResponse><SolicitaDescargaEmitidosResult IdSolicitud="d49af78d" CodEstatus="5000" Mensaje="Solicitud Aceptada"/></SolicitaDescargaEmitidosResponse></s:Body></s:Envelope>"#,
        )
        .unwrap();
        assert_eq!(submit.request_id.as_deref(), Some("d49af78d"));

        let verify = parse_verify_response(
            r#"<s:Envelope xmlns:s="urn:s"><s:Body><VerificaSolicitudDescargaResponse><VerificaSolicitudDescargaResult CodEstatus="5000" EstadoSolicitud="3" CodigoEstadoSolicitud="5000" NumeroCFDIs="12345" Mensaje="Solicitud Aceptada"><IdsPaquetes>package-01</IdsPaquetes><IdsPaquetes>package-02</IdsPaquetes></VerificaSolicitudDescargaResult></VerificaSolicitudDescargaResponse></s:Body></s:Envelope>"#,
        )
        .unwrap();
        assert_eq!(verify.request_state, Some(RequestState::Finished));
        assert_eq!(verify.cfdi_count, Some(12345));
        assert_eq!(verify.package_ids, ["package-01", "package-02"]);
    }

    #[test]
    fn parses_all_request_states_and_download_statuses() {
        for value in 1..=6 {
            let response = format!(
                "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"{value}\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"0\" Mensaje=\"ok\"/></Body></Envelope>"
            );
            let result = parse_verify_response(&response).unwrap();
            assert_eq!(result.request_state.unwrap() as u8, value);
        }

        let success = parse_download_response(
            "<Envelope><Header><respuesta CodEstatus=\"5000\" Mensaje=\"ok\"/></Header><Body><Paquete>UEsDBA==</Paquete></Body></Envelope>",
        )
        .unwrap();
        assert_eq!(success.package, Some(b"PK\x03\x04".to_vec()));

        let failure = parse_download_response(
            "<Envelope><Header><respuesta CodEstatus=\"5008\" Mensaje=\"maximum downloads\"/></Header><Body/></Envelope>",
        )
        .unwrap();
        assert_eq!(failure.status.code, "5008");
        assert_eq!(failure.package, None);
    }

    #[test]
    fn xml_escape_covers_attribute_characters() {
        assert_eq!(escape_xml("<&>\"'"), "&lt;&amp;&gt;&quot;&apos;");
    }

    #[test]
    fn query_fixture_dates_have_no_fractional_seconds() {
        let value = Utc::now().naive_utc().with_nanosecond(0).unwrap();
        assert!(!value.format("%Y-%m-%dT%H:%M:%S").to_string().contains('.'));
    }

    fn client_for(server: &MockServer) -> MassDownloadClient {
        let (certificate, key) = fixture(false);
        let fiel = Fiel::from_der(certificate, key, PASSPHRASE).unwrap();
        MassDownloadClient::with_endpoints(
            fiel,
            ServiceEndpoints::new(
                format!("{}/authenticate", server.uri()),
                format!("{}/submit", server.uri()),
                format!("{}/verify", server.uri()),
                format!("{}/download", server.uri()),
            ),
        )
    }

    fn recent_query() -> Query {
        let end = Utc::now().naive_utc().with_nanosecond(0).unwrap();
        Query::new(end - Duration::hours(1), end, DownloadDirection::Issued).unwrap()
    }

    fn jwt(expiration: i64) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&serde_json::json!({ "exp": expiration })).unwrap());
        format!("{header}.{payload}.fixture-signature")
    }

    fn authentication_response(token: &str) -> String {
        format!(
            "<Envelope><Body><AutenticaResponse><AutenticaResult>{token}</AutenticaResult></AutenticaResponse></Body></Envelope>"
        )
    }

    async fn mount_authentication(server: &MockServer, token: &str, expected: u64) {
        Mock::given(method("POST"))
            .and(path("/authenticate"))
            .and(header("content-type", "text/xml; charset=utf-8"))
            .and(header("SOAPAction", AUTH_ACTION))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(authentication_response(token)),
            )
            .expect(expected)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn authenticates_then_reuses_token_for_all_operations_with_exact_headers() {
        let server = MockServer::start().await;
        let token = jwt(Utc::now().timestamp() + 3600);
        mount_authentication(&server, &token, 1).await;
        let authorization = format!("WRAP access_token=\"{token}\"");

        Mock::given(method("POST"))
            .and(path("/submit"))
            .and(header("content-type", "text/xml; charset=utf-8"))
            .and(header(
                "SOAPAction",
                &format!(
                    "{SERVICE_NAMESPACE}/ISolicitaDescargaService/SolicitaDescargaEmitidos"
                ),
            ))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><SolicitaDescargaEmitidosResult IdSolicitud=\"request-1\" CodEstatus=\"5000\" Mensaje=\"accepted\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/verify"))
            .and(header("SOAPAction", VERIFY_ACTION))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"3\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"1\" Mensaje=\"finished\"><IdsPaquetes>package-1</IdsPaquetes></VerificaSolicitudDescargaResult></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/download"))
            .and(header("SOAPAction", DOWNLOAD_ACTION))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Header><respuesta CodEstatus=\"5000\" Mensaje=\"ok\"/></Header><Body><Paquete>UEsDBA==</Paquete></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = client_for(&server);
        let submit = client.submit(&recent_query()).await.unwrap();
        assert_eq!(submit.request_id.as_deref(), Some("request-1"));
        let verify = client.verify("request-1").await.unwrap();
        assert_eq!(verify.package_ids, ["package-1"]);
        let download = client.download("package-1").await.unwrap();
        assert_eq!(download.package, Some(b"PK\x03\x04".to_vec()));
        server.verify().await;
    }

    #[tokio::test]
    async fn refreshes_token_thirty_seconds_before_expiration() {
        let server = MockServer::start().await;
        let token = jwt(Utc::now().timestamp() + 1);
        mount_authentication(&server, &token, 2).await;
        Mock::given(method("POST"))
            .and(path("/verify"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"2\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"0\" Mensaje=\"processing\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = client_for(&server);
        client.authenticate().await.unwrap();
        let result = client.verify("request-1").await.unwrap();

        assert_eq!(result.request_state, Some(RequestState::InProgress));
        server.verify().await;
    }

    #[tokio::test]
    async fn does_not_retry_submit_or_download_after_http_failures() {
        let server = MockServer::start().await;
        let token = jwt(Utc::now().timestamp() + 3600);
        mount_authentication(&server, &token, 1).await;
        Mock::given(method("POST"))
            .and(path("/submit"))
            .respond_with(ResponseTemplate::new(503).set_body_string("submit unavailable"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/download"))
            .respond_with(ResponseTemplate::new(503).set_body_string("download unavailable"))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = client_for(&server);
        let submit_error = client.submit(&recent_query()).await.unwrap_err();
        let download_error = client.download("package-1").await.unwrap_err();

        assert!(matches!(
            submit_error,
            MassDownloadError::HttpStatus { status: 503, .. }
        ));
        assert!(matches!(
            download_error,
            MassDownloadError::HttpStatus { status: 503, .. }
        ));
        server.verify().await;
    }

    const RETENTION_REQUEST_HOST: &str = "https://retendescargamasivasolicitud.clouda.sat.gob.mx";
    const RETENTION_DOWNLOAD_HOST: &str = "https://retendescargamasiva.clouda.sat.gob.mx";

    /// Points the real retention endpoints at the mock server, keeping each host
    /// as a path prefix so the test proves which SAT URL every operation used.
    fn rehosted(endpoints: ServiceEndpoints, server: &MockServer) -> ServiceEndpoints {
        let rehost = |url: &str| {
            url.replace(
                RETENTION_REQUEST_HOST,
                &format!("{}/retendescargamasivasolicitud", server.uri()),
            )
            .replace(
                RETENTION_DOWNLOAD_HOST,
                &format!("{}/retendescargamasiva", server.uri()),
            )
        };
        ServiceEndpoints::new(
            rehost(&endpoints.authenticate),
            rehost(&endpoints.submit),
            rehost(&endpoints.verify),
            rehost(&endpoints.download),
        )
    }

    fn retention_token() -> String {
        jwt(Utc::now().timestamp() + 3600)
    }

    #[test]
    fn service_endpoints_match_sat_hosts() {
        let cfdi = MassDownloadService::Cfdi.endpoints();
        let retentions = MassDownloadService::Retentions.endpoints();
        assert_eq!(cfdi, ServiceEndpoints::cfdi());
        assert_eq!(retentions, ServiceEndpoints::retentions());
        assert_eq!(
            retentions.authenticate,
            format!("{RETENTION_REQUEST_HOST}/Autenticacion/Autenticacion.svc")
        );
        assert_eq!(
            retentions.submit,
            format!("{RETENTION_REQUEST_HOST}/SolicitaDescargaService.svc")
        );
        assert_eq!(
            retentions.verify,
            format!("{RETENTION_REQUEST_HOST}/VerificaSolicitudDescargaService.svc")
        );
        assert_eq!(
            retentions.download,
            format!("{RETENTION_DOWNLOAD_HOST}/DescargaMasivaService.svc")
        );
        assert!(cfdi
            .submit
            .starts_with("https://cfdidescargamasivasolicitud."));
        assert_eq!(MassDownloadService::default(), MassDownloadService::Cfdi);
    }

    #[test]
    fn service_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&MassDownloadService::Retentions).unwrap(),
            "\"retentions\""
        );
        assert_eq!(
            serde_json::from_str::<MassDownloadService>("\"cfdi\"").unwrap(),
            MassDownloadService::Cfdi
        );
        for service in [MassDownloadService::Cfdi, MassDownloadService::Retentions] {
            assert_eq!(
                serde_json::to_string(&service).unwrap(),
                format!("\"{}\"", service.as_str())
            );
        }
    }

    #[tokio::test]
    async fn retentions_client_posts_every_operation_to_retention_urls() {
        let server = MockServer::start().await;
        let token = retention_token();
        let authorization = format!("WRAP access_token=\"{token}\"");
        Mock::given(method("POST"))
            .and(path(
                "/retendescargamasivasolicitud/Autenticacion/Autenticacion.svc",
            ))
            .and(header("SOAPAction", AUTH_ACTION))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(authentication_response(&token)),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(
                "/retendescargamasivasolicitud/SolicitaDescargaService.svc",
            ))
            .and(header(
                "SOAPAction",
                &format!("{SERVICE_NAMESPACE}/ISolicitaDescargaService/SolicitaDescargaRecibidos"),
            ))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><SolicitaDescargaRecibidosResult IdSolicitud=\"retention-request\" CodEstatus=\"5000\" Mensaje=\"accepted\"/></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(
                "/retendescargamasivasolicitud/VerificaSolicitudDescargaService.svc",
            ))
            .and(header("SOAPAction", VERIFY_ACTION))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Body><VerificaSolicitudDescargaResult CodEstatus=\"5000\" EstadoSolicitud=\"3\" CodigoEstadoSolicitud=\"5000\" NumeroCFDIs=\"1\" Mensaje=\"finished\"><IdsPaquetes>retention-package</IdsPaquetes></VerificaSolicitudDescargaResult></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/retendescargamasiva/DescargaMasivaService.svc"))
            .and(header("SOAPAction", DOWNLOAD_ACTION))
            .and(header("authorization", &authorization))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<Envelope><Header><respuesta CodEstatus=\"5000\" Mensaje=\"ok\"/></Header><Body><Paquete>UEsDBA==</Paquete></Body></Envelope>",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let (certificate, key) = fixture(false);
        let fiel = Fiel::from_der(certificate, key, PASSPHRASE).unwrap();
        let mut client = MassDownloadClient::with_endpoints(
            fiel,
            rehosted(MassDownloadService::Retentions.endpoints(), &server),
        );
        let end = Utc::now().naive_utc().with_nanosecond(0).unwrap();
        let query = Query::new(end - Duration::hours(1), end, DownloadDirection::Received).unwrap();

        let submit = client.submit(&query).await.unwrap();
        assert_eq!(submit.request_id.as_deref(), Some("retention-request"));
        let verify = client.verify("retention-request").await.unwrap();
        assert_eq!(verify.package_ids, ["retention-package"]);
        let download = client.download("retention-package").await.unwrap();
        assert_eq!(download.package, Some(b"PK\x03\x04".to_vec()));
        server.verify().await;
    }
}
