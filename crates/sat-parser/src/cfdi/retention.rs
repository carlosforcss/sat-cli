//! CFDI de Retenciones e Información de Pagos (constancias de retención), versions 1.0 and 2.0.
//!
//! Both versions are read into one [`Retention`] model. Amounts stay as the XML strings;
//! complements other than the fiscal stamp are kept generically as attribute lists.

use crate::cfdi::CfdiError;
use chrono::NaiveDateTime;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::NsReader;
use serde::{Deserialize, Serialize};

const NAMESPACE_V1: &str = "http://www.sat.gob.mx/esquemas/retencionpago/1";
const NAMESPACE_V2: &str = "http://www.sat.gob.mx/esquemas/retencionpago/2";
const ROOT: &str = "Retenciones";
const STAMP: &str = "TimbreFiscalDigital";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retention {
    /// `"1.0"` or `"2.0"`.
    pub version: String,
    /// TimbreFiscalDigital UUID, uppercase.
    pub uuid: String,
    /// TimbreFiscalDigital `FechaTimbrado`.
    pub stamped_at: Option<NaiveDateTime>,
    /// `FolioInt`.
    pub internal_folio: Option<String>,
    /// `FechaExp` as local wall time; a 1.0 UTC offset is dropped.
    pub issued_at: NaiveDateTime,
    /// `LugarExpRetenc` postal code (2.0 only).
    pub issued_place: Option<String>,
    /// `CveRetenc` as written in the XML (c_CveRetenc, see [`crate::cfdi::RetentionKey`]).
    pub key: String,
    /// `DescRetenc`.
    pub key_description: Option<String>,
    /// `CfdiRetenRelacionados` (2.0 only).
    pub related: Option<RelatedRetention>,
    pub issuer: RetentionIssuer,
    pub receiver: RetentionReceiver,
    pub period: RetentionPeriod,
    pub totals: RetentionTotals,
    /// Every complement except the TimbreFiscalDigital, in document order.
    pub complements: Vec<RetentionComplement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedRetention {
    /// c_TipoRelacion.
    pub relation_type: String,
    pub uuid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionIssuer {
    /// 2.0 `RfcE`, 1.0 `RFCEmisor`.
    pub rfc: String,
    /// `NomDenRazSocE` (required in 2.0, optional in 1.0).
    pub name: Option<String>,
    /// `RegimenFiscalE` (2.0 only).
    pub tax_regime: Option<String>,
    /// `CURPE` (1.0 only).
    pub curp: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RetentionNationality {
    Nacional,
    Extranjero,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionReceiver {
    /// 2.0 `NacionalidadR`, 1.0 `Nacionalidad`.
    pub nationality: RetentionNationality,
    /// Nacional: 2.0 `RfcR`, 1.0 `RFCRecep`.
    pub rfc: Option<String>,
    /// `NomDenRazSocR`.
    pub name: Option<String>,
    /// Nacional: 2.0 `CurpR`, 1.0 `CURPR`.
    pub curp: Option<String>,
    /// Nacional: `DomicilioFiscalR` (2.0 only).
    pub postal_code: Option<String>,
    /// Extranjero: 2.0 `NumRegIdTribR`, 1.0 `NumRegIdTrib`.
    pub foreign_tax_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionPeriod {
    pub start_month: u8,
    pub end_month: u8,
    /// 2.0 `Ejercicio`, 1.0 `Ejerc`.
    pub year: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionTotals {
    /// `MontoTotOperacion` (1.0 `montoTotOperacion`).
    pub operation_amount: String,
    /// `MontoTotGrav`.
    pub taxed_amount: String,
    /// `MontoTotExent`.
    pub exempt_amount: String,
    /// `MontoTotRet`.
    pub withheld_amount: String,
    /// `UtilidadBimestral` (2.0 only).
    pub bimonthly_profit: Option<String>,
    /// `ISRCorrespondiente` (2.0 only).
    pub corresponding_isr: Option<String>,
    pub withheld_taxes: Vec<WithheldTax>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithheldTax {
    /// `BaseRet`.
    pub base: Option<String>,
    /// c_Impuesto: `"001"` ISR, `"002"` IVA, `"003"` IEPS. Retenciones 1.0 codes
    /// `"01"`..`"03"` are normalized to these; other values are kept as written.
    pub tax: Option<String>,
    /// `MontoRet` (1.0 `montoRet`).
    pub amount: String,
    /// `TipoPagoRet` as written (see [`crate::cfdi::RetentionPaymentType`]).
    pub payment_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionComplement {
    /// Element local name, e.g. `"Dividendos"`.
    pub name: String,
    pub namespace: String,
    /// The complement's `Version` attribute.
    pub version: Option<String>,
    /// Attributes in document order; nested elements as `"Child.Attr"` paths. `Version`,
    /// namespace declarations and `xsi:*` attributes are omitted.
    pub fields: Vec<(String, String)>,
}

/// Parse a CFDI de Retenciones e Información de Pagos 1.0 or 2.0 document (UTF-8).
///
/// Returns [`CfdiError::NotRetention`] when the root element is not `Retenciones`
/// (e.g. a regular CFDI), [`CfdiError::UnsupportedRetention`] for an unknown namespace or
/// version, and [`CfdiError::InvalidRetention`] when required data is missing or invalid.
pub fn parse_retention(xml: &[u8]) -> Result<Retention, CfdiError> {
    let xml = xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml);
    let head = xml.trim_ascii_start();
    if starts_with_ignore_case(head, b"<!DOCTYPE html") || starts_with_ignore_case(head, b"<html") {
        return Err(CfdiError::NotCfdi);
    }

    let (version, root) = read_document(xml)?;
    let names = match version {
        Version::V1 => &V1_NAMES,
        Version::V2 => &V2_NAMES,
    };

    let mut uuid = None;
    let mut stamped_at = None;
    let mut complements = Vec::new();
    for complement in root
        .children_named("Complemento")
        .flat_map(|element| &element.children)
    {
        if complement.name == STAMP {
            uuid = Some(complement.required("UUID")?.trim().to_ascii_uppercase());
            stamped_at = complement
                .optional("FechaTimbrado")
                .map(|value| parse_local_datetime(value, "TimbreFiscalDigital FechaTimbrado"))
                .transpose()?;
        } else {
            complements.push(generic_complement(complement));
        }
    }
    let uuid = uuid.ok_or_else(|| {
        CfdiError::InvalidRetention("document has no TimbreFiscalDigital UUID".to_owned())
    })?;

    Ok(Retention {
        version: version.as_str().to_owned(),
        uuid,
        stamped_at,
        internal_folio: root.optional_owned("FolioInt"),
        issued_at: parse_local_datetime(root.required("FechaExp")?, "FechaExp")?,
        issued_place: names
            .issued_place
            .and_then(|name| root.optional_owned(name)),
        key: root.required("CveRetenc")?.trim().to_owned(),
        key_description: root.optional_owned("DescRetenc"),
        related: root
            .child("CfdiRetenRelacionados")
            .map(|related| {
                Ok::<_, CfdiError>(RelatedRetention {
                    relation_type: related.required("TipoRelacion")?.to_owned(),
                    uuid: related.required("UUID")?.trim().to_ascii_uppercase(),
                })
            })
            .transpose()?,
        issuer: issuer(root.required_child("Emisor")?, names)?,
        receiver: receiver(root.required_child("Receptor")?, names)?,
        period: period(root.required_child("Periodo")?, names)?,
        totals: totals(root.required_child("Totales")?, names)?,
        complements,
    })
}

#[derive(Debug, Clone, Copy)]
enum Version {
    V1,
    V2,
}

impl Version {
    fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "1.0",
            Self::V2 => "2.0",
        }
    }
}

/// Attribute names that differ between Retenciones 1.0 and 2.0.
struct Names {
    issued_place: Option<&'static str>,
    issuer_rfc: &'static str,
    issuer_tax_regime: Option<&'static str>,
    issuer_curp: Option<&'static str>,
    nationality: &'static str,
    receiver_rfc: &'static str,
    receiver_curp: &'static str,
    receiver_postal_code: Option<&'static str>,
    foreign_tax_id: &'static str,
    year: &'static str,
    operation_amount: &'static str,
    taxed_amount: &'static str,
    exempt_amount: &'static str,
    withheld_amount: &'static str,
    bimonthly_profit: Option<&'static str>,
    corresponding_isr: Option<&'static str>,
    tax: &'static str,
    tax_amount: &'static str,
}

const V1_NAMES: Names = Names {
    issued_place: None,
    issuer_rfc: "RFCEmisor",
    issuer_tax_regime: None,
    issuer_curp: Some("CURPE"),
    nationality: "Nacionalidad",
    receiver_rfc: "RFCRecep",
    receiver_curp: "CURPR",
    receiver_postal_code: None,
    foreign_tax_id: "NumRegIdTrib",
    year: "Ejerc",
    operation_amount: "montoTotOperacion",
    taxed_amount: "montoTotGrav",
    exempt_amount: "montoTotExent",
    withheld_amount: "montoTotRet",
    bimonthly_profit: None,
    corresponding_isr: None,
    tax: "Impuesto",
    tax_amount: "montoRet",
};

const V2_NAMES: Names = Names {
    issued_place: Some("LugarExpRetenc"),
    issuer_rfc: "RfcE",
    issuer_tax_regime: Some("RegimenFiscalE"),
    issuer_curp: None,
    nationality: "NacionalidadR",
    receiver_rfc: "RfcR",
    receiver_curp: "CurpR",
    receiver_postal_code: Some("DomicilioFiscalR"),
    foreign_tax_id: "NumRegIdTribR",
    year: "Ejercicio",
    operation_amount: "MontoTotOperacion",
    taxed_amount: "MontoTotGrav",
    exempt_amount: "MontoTotExent",
    withheld_amount: "MontoTotRet",
    bimonthly_profit: Some("UtilidadBimestral"),
    corresponding_isr: Some("ISRCorrespondiente"),
    tax: "ImpuestoRet",
    tax_amount: "MontoRet",
};

fn issuer(element: &Element, names: &Names) -> Result<RetentionIssuer, CfdiError> {
    Ok(RetentionIssuer {
        rfc: element.required(names.issuer_rfc)?.trim().to_owned(),
        name: element.optional_owned("NomDenRazSocE"),
        tax_regime: names
            .issuer_tax_regime
            .and_then(|name| element.optional_owned(name)),
        curp: names
            .issuer_curp
            .and_then(|name| element.optional_owned(name)),
    })
}

fn receiver(element: &Element, names: &Names) -> Result<RetentionReceiver, CfdiError> {
    let national = element.child("Nacional");
    let foreign = element.child("Extranjero");
    let nationality = match element.optional(names.nationality).map(str::trim) {
        Some("Nacional") => RetentionNationality::Nacional,
        Some("Extranjero") => RetentionNationality::Extranjero,
        Some(other) => {
            return Err(CfdiError::InvalidRetention(format!(
                "Receptor {} '{other}' is neither Nacional nor Extranjero",
                names.nationality
            )))
        }
        None if national.is_some() => RetentionNationality::Nacional,
        None if foreign.is_some() => RetentionNationality::Extranjero,
        None => {
            return Err(CfdiError::InvalidRetention(format!(
                "Receptor is missing {}",
                names.nationality
            )))
        }
    };
    match nationality {
        RetentionNationality::Nacional => {
            let national = national.ok_or_else(|| {
                CfdiError::InvalidRetention("Receptor Nacional has no Nacional node".to_owned())
            })?;
            Ok(RetentionReceiver {
                nationality,
                rfc: Some(national.required(names.receiver_rfc)?.trim().to_owned()),
                name: national.optional_owned("NomDenRazSocR"),
                curp: national.optional_owned(names.receiver_curp),
                postal_code: names
                    .receiver_postal_code
                    .and_then(|name| national.optional_owned(name)),
                foreign_tax_id: None,
            })
        }
        RetentionNationality::Extranjero => {
            let foreign = foreign.ok_or_else(|| {
                CfdiError::InvalidRetention("Receptor Extranjero has no Extranjero node".to_owned())
            })?;
            Ok(RetentionReceiver {
                nationality,
                rfc: None,
                name: foreign.optional_owned("NomDenRazSocR"),
                curp: None,
                postal_code: None,
                foreign_tax_id: foreign.optional_owned(names.foreign_tax_id),
            })
        }
    }
}

fn period(element: &Element, names: &Names) -> Result<RetentionPeriod, CfdiError> {
    let month = |name: &str| -> Result<u8, CfdiError> {
        let value = element.required(name)?;
        value
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|month| (1..=12).contains(month))
            .ok_or_else(|| {
                CfdiError::InvalidRetention(format!("Periodo {name} '{value}' is not a month"))
            })
    };
    let year = element.required(names.year)?;
    Ok(RetentionPeriod {
        start_month: month("MesIni")?,
        end_month: month("MesFin")?,
        year: year.trim().parse().map_err(|_| {
            CfdiError::InvalidRetention(format!("Periodo {} '{year}' is not a year", names.year))
        })?,
    })
}

fn totals(element: &Element, names: &Names) -> Result<RetentionTotals, CfdiError> {
    let withheld_taxes = element
        .children_named("ImpRetenidos")
        .map(|tax| {
            Ok(WithheldTax {
                base: tax.optional_owned("BaseRet"),
                tax: tax.optional(names.tax).map(normalize_tax),
                amount: tax.required(names.tax_amount)?.trim().to_owned(),
                payment_type: tax.required("TipoPagoRet")?.trim().to_owned(),
            })
        })
        .collect::<Result<Vec<_>, CfdiError>>()?;
    Ok(RetentionTotals {
        operation_amount: element.required(names.operation_amount)?.trim().to_owned(),
        taxed_amount: element.required(names.taxed_amount)?.trim().to_owned(),
        exempt_amount: element.required(names.exempt_amount)?.trim().to_owned(),
        withheld_amount: element.required(names.withheld_amount)?.trim().to_owned(),
        bimonthly_profit: names
            .bimonthly_profit
            .and_then(|name| element.optional_owned(name)),
        corresponding_isr: names
            .corresponding_isr
            .and_then(|name| element.optional_owned(name)),
        withheld_taxes,
    })
}

/// Retenciones 1.0 uses c_TipoImpuesto (`01` ISR, `02` IVA, `03` IEPS); 2.0 uses c_Impuesto.
fn normalize_tax(value: &str) -> String {
    match value.trim() {
        "01" | "001" => "001".to_owned(),
        "02" | "002" => "002".to_owned(),
        "03" | "003" => "003".to_owned(),
        other => other.to_owned(),
    }
}

fn generic_complement(element: &Element) -> RetentionComplement {
    let mut fields = Vec::new();
    for attribute in element.attributes.iter().filter(|a| !a.is_xsi()) {
        if attribute.name != "Version" {
            fields.push((attribute.name.clone(), attribute.value.clone()));
        }
    }
    for child in &element.children {
        flatten_fields(child, &child.name, &mut fields);
    }
    RetentionComplement {
        name: element.name.clone(),
        namespace: element.namespace.clone().unwrap_or_default(),
        version: element.optional_owned("Version"),
        fields,
    }
}

fn flatten_fields(element: &Element, path: &str, fields: &mut Vec<(String, String)>) {
    for attribute in element.attributes.iter().filter(|a| !a.is_xsi()) {
        fields.push((
            format!("{path}.{}", attribute.name),
            attribute.value.clone(),
        ));
    }
    for child in &element.children {
        flatten_fields(child, &format!("{path}.{}", child.name), fields);
    }
}

/// `YYYY-MM-DDThh:mm:ss`, optionally followed by fractional seconds and a `Z`/`±hh:mm`
/// offset, which is dropped: SAT dates are Mexican local wall time.
fn parse_local_datetime(value: &str, field: &str) -> Result<NaiveDateTime, CfdiError> {
    let invalid =
        || CfdiError::InvalidRetention(format!("{field} '{value}' is not a SAT date-time"));
    let trimmed = value.trim();
    let (head, rest) = (
        trimmed.get(..19).ok_or_else(invalid)?,
        trimmed.get(19..).ok_or_else(invalid)?,
    );
    let datetime =
        NaiveDateTime::parse_from_str(head, "%Y-%m-%dT%H:%M:%S").map_err(|_| invalid())?;
    let rest = match rest.strip_prefix('.') {
        Some(fraction) => {
            let offset = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
            if offset.len() == fraction.len() {
                return Err(invalid());
            }
            offset
        }
        None => rest,
    };
    if rest.is_empty() || rest == "Z" || is_utc_offset(rest) {
        Ok(datetime)
    } else {
        Err(invalid())
    }
}

fn is_utc_offset(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 6
        && matches!(bytes[0], b'+' | b'-')
        && bytes[1..3].iter().all(u8::is_ascii_digit)
        && bytes[3] == b':'
        && bytes[4..6].iter().all(u8::is_ascii_digit)
}

fn starts_with_ignore_case(value: &[u8], prefix: &[u8]) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

// ── Minimal namespace-aware element tree ─────────────────────────────────────

struct Attribute {
    prefix: Option<String>,
    name: String,
    value: String,
}

impl Attribute {
    fn is_xsi(&self) -> bool {
        self.prefix.as_deref() == Some("xsi")
    }
}

struct Element {
    name: String,
    namespace: Option<String>,
    attributes: Vec<Attribute>,
    children: Vec<Element>,
}

impl Element {
    fn optional(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name && !attribute.is_xsi())
            .map(|attribute| attribute.value.as_str())
            .filter(|value| !value.trim().is_empty())
    }

    fn optional_owned(&self, name: &str) -> Option<String> {
        self.optional(name).map(|value| value.trim().to_owned())
    }

    fn required(&self, name: &str) -> Result<&str, CfdiError> {
        self.optional(name)
            .ok_or_else(|| CfdiError::InvalidRetention(format!("{} is missing {name}", self.name)))
    }

    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    fn required_child(&self, name: &str) -> Result<&Element, CfdiError> {
        self.child(name)
            .ok_or_else(|| CfdiError::InvalidRetention(format!("{} has no {name} node", self.name)))
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }
}

fn xml_error(error: impl Into<quick_xml::Error>) -> CfdiError {
    CfdiError::Xml(quick_xml::DeError::from(error.into()))
}

/// Reads the whole document into an [`Element`] tree after checking that the root is a
/// supported `Retenciones` element.
fn read_document(xml: &[u8]) -> Result<(Version, Element), CfdiError> {
    let mut reader = NsReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut stack: Vec<Element> = Vec::new();
    let mut version = None;

    loop {
        buf.clear();
        let (resolved, event) = reader
            .read_resolved_event_into(&mut buf)
            .map_err(xml_error)?;
        let namespace = match resolved {
            ResolveResult::Bound(namespace) => {
                Some(String::from_utf8_lossy(namespace.as_ref()).into_owned())
            }
            ResolveResult::Unbound | ResolveResult::Unknown(_) => None,
        };
        let (start, empty) = match &event {
            Event::Start(start) => (start, false),
            Event::Empty(start) => (start, true),
            Event::End(_) => {
                let element = stack.pop().ok_or_else(|| {
                    CfdiError::InvalidRetention("unexpected closing tag".to_owned())
                })?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(element),
                    None => return Ok((version.expect("root version is set"), element)),
                }
                continue;
            }
            Event::Eof => {
                let root = if stack.is_empty() {
                    "document has no root element"
                } else {
                    "document ends before the root element closes"
                };
                return Err(CfdiError::InvalidRetention(root.to_owned()));
            }
            _ => continue,
        };
        let element = element(start, namespace)?;
        if stack.is_empty() {
            version = Some(root_version(&element)?);
        }
        if empty {
            match stack.last_mut() {
                Some(parent) => parent.children.push(element),
                None => return Ok((version.expect("root version is set"), element)),
            }
        } else {
            stack.push(element);
        }
    }
}

fn element(start: &BytesStart<'_>, namespace: Option<String>) -> Result<Element, CfdiError> {
    let mut attributes = Vec::new();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(xml_error)?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        attributes.push(Attribute {
            prefix: attribute
                .key
                .prefix()
                .map(|prefix| String::from_utf8_lossy(prefix.as_ref()).into_owned()),
            name: String::from_utf8_lossy(attribute.key.local_name().as_ref()).into_owned(),
            value: attribute.unescape_value().map_err(xml_error)?.into_owned(),
        });
    }
    Ok(Element {
        name: String::from_utf8_lossy(start.local_name().as_ref()).into_owned(),
        namespace,
        attributes,
        children: Vec::new(),
    })
}

fn root_version(root: &Element) -> Result<Version, CfdiError> {
    if root.name != ROOT {
        return Err(CfdiError::NotRetention {
            root: root.name.clone(),
        });
    }
    let namespace = root.namespace.as_deref().unwrap_or_default();
    let version = match namespace {
        NAMESPACE_V1 => Version::V1,
        NAMESPACE_V2 => Version::V2,
        other => {
            return Err(CfdiError::UnsupportedRetention(format!(
                "namespace '{other}'"
            )))
        }
    };
    match root.optional("Version").map(str::trim) {
        Some(value) if value == version.as_str() => Ok(version),
        Some(value) => Err(CfdiError::UnsupportedRetention(format!(
            "Version '{value}' in namespace '{namespace}'"
        ))),
        None => Err(CfdiError::InvalidRetention(
            "Retenciones is missing Version".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_datetimes_with_and_without_offsets() {
        let expected =
            NaiveDateTime::parse_from_str("2019-01-31T12:30:45", "%Y-%m-%dT%H:%M:%S").unwrap();
        for value in [
            "2019-01-31T12:30:45",
            "2019-01-31T12:30:45-06:00",
            "2019-01-31T12:30:45.123",
            "2019-01-31T12:30:45Z",
            " 2019-01-31T12:30:45+00:00 ",
        ] {
            assert_eq!(parse_local_datetime(value, "FechaExp").unwrap(), expected);
        }
        for value in [
            "2019-01-31",
            "2019-01-31T12:30:45.",
            "2019-01-31T12:30:45-6",
            "31/01/2019 12:30:45",
        ] {
            assert!(matches!(
                parse_local_datetime(value, "FechaExp"),
                Err(CfdiError::InvalidRetention(_))
            ));
        }
    }

    #[test]
    fn normalizes_version_one_tax_codes() {
        assert_eq!(normalize_tax("01"), "001");
        assert_eq!(normalize_tax("02"), "002");
        assert_eq!(normalize_tax("003"), "003");
        assert_eq!(normalize_tax("ISR"), "ISR");
    }
}
