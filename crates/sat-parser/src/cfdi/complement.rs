use crate::cfdi::error::CfdiError;
use crate::cfdi::freight::FreightTransportComplement;
use crate::cfdi::payment::PaymentsComplement;
use crate::cfdi::payroll::PayrollComplement;
use quick_xml::name::ResolveResult;
use serde::{Deserialize, Serialize};

const NS_PAYMENTS: &str = "http://www.sat.gob.mx/Pagos20";
/// Recepción de pagos 1.0 (CFDI 3.3). Same elements as 2.0 without `Totales`, `ObjetoImpDR`,
/// `EquivalenciaDR` or taxes, and with `MetodoDePagoDR` and `TipoCambioDR` on each document.
const NS_PAYMENTS_1: &str = "http://www.sat.gob.mx/Pagos";
const NS_PAYROLL: &str = "http://www.sat.gob.mx/nomina12";
const NS_FREIGHT: &str = "http://www.sat.gob.mx/CartaPorte31";
const NS_FISCAL_STAMP: &str = "http://www.sat.gob.mx/TimbreFiscalDigital";

#[derive(Debug, Clone, Deserialize)]
struct FiscalStamp {
    #[serde(rename(deserialize = "@UUID"))]
    uuid: String,
    #[serde(rename(deserialize = "@FechaTimbrado"))]
    stamp_date: String,
    #[serde(rename(deserialize = "@NoCertificadoSAT"))]
    sat_certificate_number: String,
    #[serde(rename(deserialize = "@SelloCFD"))]
    cfdi_seal: String,
    #[serde(rename(deserialize = "@SelloSAT"))]
    sat_seal: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Complement {
    pub uuid: Option<String>,
    pub stamp_date: Option<String>,
    pub sat_certificate_number: Option<String>,
    pub cfdi_seal: Option<String>,
    pub sat_seal: Option<String>,

    /// Every complement the CFDI declares, in document order, including those this parser does
    /// not read (`read == false`).
    pub declared: Vec<DeclaredComplement>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub payroll: Option<PayrollComplement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payments: Option<PaymentsComplement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freight_transport: Option<FreightTransportComplement>,
}

/// A complement present in `cfdi:Complemento`, identified by its namespace and version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeclaredComplement {
    /// Namespace URI, e.g. `http://www.sat.gob.mx/nomina12`.
    pub namespace: String,
    /// Local element name, e.g. `Nomina`.
    pub name: String,
    /// Its `Version` attribute (`version` in the Timbre Fiscal Digital 1.0).
    pub version: Option<String>,
    /// Whether this parser reads it into a typed field of [`Complement`].
    pub read: bool,
}

/// Parse the inner XML content of a `cfdi:Complemento` element into a flat Complement struct.
/// `inherited_ns` carries xmlns declarations from the outer document's root element so that
/// namespace prefixes declared there (e.g. xmlns:nomina12) resolve correctly for complement
/// elements that don't redeclare them.
pub fn parse_complement(inner_xml: &str, inherited_ns: &str) -> Result<Complement, CfdiError> {
    use quick_xml::events::Event;
    use quick_xml::NsReader;

    if inner_xml.trim().is_empty() {
        return Ok(Complement::default());
    }

    let mut complement = Complement::default();
    let wrapped = format!("<root {}>{}</root>", inherited_ns, inner_xml);
    let mut reader = NsReader::from_str(&wrapped);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut depth = 0u32;

    loop {
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ns, Event::Start(element))) => {
                depth += 1;
                if depth == 2 {
                    declare(&mut complement, ns, &element, inner_xml)?;
                }
            }
            Ok((ns, Event::Empty(element))) => {
                if depth == 1 {
                    declare(&mut complement, ns, &element, inner_xml)?;
                }
            }
            Ok((_, Event::End(_))) => {
                depth = depth.saturating_sub(1);
            }
            Ok((_, Event::Eof)) => break,
            Err(error) => return Err(xml_error(error)),
            _ => {}
        }
        buf.clear();
    }

    Ok(complement)
}

fn bound_ns_uri(ns: ResolveResult<'_>) -> Result<String, CfdiError> {
    match ns {
        ResolveResult::Bound(namespace) => std::str::from_utf8(namespace.as_ref())
            .map(str::to_owned)
            .map_err(xml_error),
        _ => Ok(String::new()),
    }
}

/// Records a top-level complement element and reads it when its namespace is supported.
fn declare(
    complement: &mut Complement,
    ns: ResolveResult<'_>,
    element: &quick_xml::events::BytesStart<'_>,
    inner_xml: &str,
) -> Result<(), CfdiError> {
    let namespace = bound_ns_uri(ns)?;
    let local_name = element.local_name();
    let local = std::str::from_utf8(local_name.as_ref()).map_err(xml_error)?;
    let mut version = None;
    for attribute in element.attributes().flatten() {
        let key = attribute.key.local_name();
        if key.as_ref() == b"Version" || key.as_ref() == b"version" {
            version = Some(attribute.unescape_value().map_err(xml_error)?.into_owned());
        }
    }
    let read = dispatch_into(complement, &namespace, local, inner_xml)?;
    complement.declared.push(DeclaredComplement {
        namespace,
        name: local.to_owned(),
        version,
        read,
    });
    Ok(())
}

/// Reads a supported complement into `complement`; `false` when the namespace is not supported.
fn dispatch_into(
    complement: &mut Complement,
    namespace: &str,
    local_name: &str,
    inner_xml: &str,
) -> Result<bool, CfdiError> {
    let element_xml = capture_element(inner_xml, local_name);
    match namespace {
        NS_FISCAL_STAMP => {
            let stamp = quick_xml::de::from_str::<FiscalStamp>(&element_xml)?;
            complement.uuid = Some(stamp.uuid);
            complement.stamp_date = Some(stamp.stamp_date);
            complement.sat_certificate_number = Some(stamp.sat_certificate_number);
            complement.cfdi_seal = Some(stamp.cfdi_seal);
            complement.sat_seal = Some(stamp.sat_seal);
        }
        NS_PAYROLL => {
            complement.payroll = Some(quick_xml::de::from_str(&element_xml)?);
        }
        NS_PAYMENTS | NS_PAYMENTS_1 => {
            complement.payments = Some(quick_xml::de::from_str(&element_xml)?);
        }
        NS_FREIGHT => {
            complement.freight_transport = Some(quick_xml::de::from_str(&element_xml)?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn xml_error(error: impl std::fmt::Display) -> CfdiError {
    CfdiError::Xml(quick_xml::DeError::Custom(error.to_string()))
}

fn capture_element(xml: &str, local_name: &str) -> String {
    let open_pat_colon = format!(":{} ", local_name);
    let open_pat_bare = format!("<{} ", local_name);
    let open_pat_colon2 = format!(":{}>", local_name);
    let open_pat_bare2 = format!("<{}>", local_name);

    let start = xml
        .find(&open_pat_colon)
        .map(|i| xml[..i].rfind('<').unwrap_or(i))
        .or_else(|| xml.find(&open_pat_bare))
        .or_else(|| {
            xml.find(&open_pat_colon2)
                .map(|i| xml[..i].rfind('<').unwrap_or(i))
        })
        .or_else(|| xml.find(&open_pat_bare2));

    let Some(start) = start else {
        return String::new();
    };

    let close_pat_colon = format!(":{}>", local_name);
    let close_pat_bare = format!("</{}>", local_name);

    let end = xml[start..]
        .find(&close_pat_colon)
        .map(|i| start + i + close_pat_colon.len())
        .or_else(|| {
            xml[start..]
                .find(&close_pat_bare)
                .map(|i| start + i + close_pat_bare.len())
        });

    match end {
        Some(end) => xml[start..end].to_string(),
        None => xml[start..].to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_known_complement_is_rejected() {
        let xml = concat!(
            r#"<tfd:TimbreFiscalDigital "#,
            r#"xmlns:tfd="http://www.sat.gob.mx/TimbreFiscalDigital" "#,
            r#"UUID="incomplete"/>"#
        );

        assert!(parse_complement(xml, "").is_err());
    }
}
