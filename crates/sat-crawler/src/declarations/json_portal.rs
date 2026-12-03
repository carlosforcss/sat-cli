//! Applications sharing the "JSON search" contract (`pstcdypisr`, `pstcdi`, `PlaTec`, …):
//! `POST {base}/Consulta/Buscar` with a base64 JSON query returns a JSON-encoded row
//! list, and `GET {base}/Consulta/RecuperarArchivo*` returns the PDF.

use super::{anti_forgery_token, check_status, join, parse_sat_date, PortalError};
use crate::events::{
    Declaration, DeclarationDocument, DeclarationKind, DeclarationSource, Obligation,
};
use base64::{engine::general_purpose, Engine as _};
use reqwest::Url;
use serde::Deserialize;
use std::collections::HashMap;

const NO_RESULTS: &str = "NoResultadoConsulta";
const NO_OBLIGATIONS: &str = "SinConceptosPresentados";

/// How an application addresses its consult pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConsultPath {
    /// `/Consulta/Consulta?tipoDocumento={code}`
    Query,
    /// `/Consulta/Consulta/{code}`
    Segment,
}

/// One application of the JSON-search family.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct JsonApp {
    pub source: DeclarationSource,
    pub kind: DeclarationKind,
    /// Origin plus the application's virtual directory (e.g. `/PlaTec`), no trailing slash.
    pub base_url: &'static str,
    pub consult_path: ConsultPath,
    /// Searches need a `tipoConcepto` from the page's concept list (informative returns).
    pub concepts: bool,
    /// The application offers "Consulta por obligación" (`tipoDocumento=4`).
    pub obligations: bool,
    /// The application offers "Declaraciones pagadas".
    pub payment: bool,
    /// Earliest fiscal year the application accepts.
    pub first_year: i32,
}

/// Informative declaration concept (`#TipoConcepto`), e.g. `9006` DIOT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Concept {
    pub code: String,
    pub label: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Row {
    #[serde(deserialize_with = "operation_number")]
    pub numero_operacion: u64,
    #[serde(default)]
    pub tipo_declaracion: Option<String>,
    #[serde(default)]
    pub tipo_complementaria: Option<String>,
    #[serde(default)]
    pub periodo: Option<String>,
    #[serde(default)]
    pub id_periodo: Option<String>,
    #[serde(default)]
    pub periodicidad: Option<String>,
    #[serde(default)]
    pub linea_captura: Option<String>,
    #[serde(default)]
    pub fecha_declaracion: Option<String>,
    /// Comma-separated obligation codes; only filled for `tipoDocumento=4` searches.
    #[serde(default)]
    pub obligaciones: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SearchResponse {
    is_valid: bool,
    #[serde(default)]
    id_mensaje: Option<String>,
    #[serde(default)]
    declaraciones: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ConceptCatalogResponse {
    is_valid: bool,
    #[serde(default)]
    id_mensaje: Option<String>,
    #[serde(default, rename = "catalogoConcepto")]
    catalogo_concepto: HashMap<String, String>,
}

fn operation_number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Number(u64),
        Text(String),
    }
    match Raw::deserialize(deserializer)? {
        Raw::Number(value) => Ok(value),
        Raw::Text(text) => text.trim().parse().map_err(serde::de::Error::custom),
    }
}

/// SAT `tipoDocumento` code.
pub(crate) fn document_code(document: DeclarationDocument) -> &'static str {
    match document {
        DeclarationDocument::Declaration => "1",
        DeclarationDocument::Payment => "2",
        DeclarationDocument::Acknowledgement => "3",
    }
}

const OBLIGATIONS_CODE: &str = "4";

impl JsonApp {
    /// Consult page that carries the anti-forgery token, or `None` when the application
    /// does not offer that document.
    pub(crate) fn consult_url(
        &self,
        document: DeclarationDocument,
    ) -> Result<Option<Url>, PortalError> {
        if document == DeclarationDocument::Payment && !self.payment {
            return Ok(None);
        }
        self.consult_page(document_code(document)).map(Some)
    }

    fn consult_page(&self, code: &str) -> Result<Url, PortalError> {
        let path = match self.consult_path {
            ConsultPath::Query => format!("/Consulta/Consulta?tipoDocumento={code}"),
            ConsultPath::Segment => format!("/Consulta/Consulta/{code}"),
        };
        join(self.base_url, &path)
    }

    pub(crate) async fn search(
        &self,
        client: &reqwest::Client,
        token: &str,
        document_code: &str,
        fiscal_year: i32,
        concept: Option<&Concept>,
        conceptos: &[&str],
    ) -> Result<Vec<Row>, PortalError> {
        let mut query = query(document_code, fiscal_year, conceptos);
        if let Some(concept) = concept {
            query["tipoConcepto"] = concept.code.clone().into();
        }
        parse_search(&self.post(client, "/Consulta/Buscar", token, &query).await?)
    }

    /// Obligations per operation number for one fiscal year, from "Consulta por
    /// obligación": the year's obligation catalog, then one search over all of them.
    pub(crate) async fn obligations(
        &self,
        client: &reqwest::Client,
        token: &str,
        fiscal_year: i32,
    ) -> Result<HashMap<u64, Vec<Obligation>>, PortalError> {
        let catalog = parse_concept_catalog(
            &self
                .post(
                    client,
                    "/Consulta/CatalogoConcepto",
                    token,
                    &query(OBLIGATIONS_CODE, fiscal_year, &[]),
                )
                .await?,
        )?;
        if catalog.is_empty() {
            return Ok(HashMap::new());
        }
        let codes: Vec<&str> = catalog.keys().map(String::as_str).collect();
        let rows = self
            .search(client, token, OBLIGATIONS_CODE, fiscal_year, None, &codes)
            .await?;
        Ok(obligations_by_operation(&rows, &catalog))
    }

    async fn post(
        &self,
        client: &reqwest::Client,
        path: &str,
        token: &str,
        query: &serde_json::Value,
    ) -> Result<String, PortalError> {
        let data = general_purpose::STANDARD.encode(query.to_string());
        let response = client
            .post(join(self.base_url, path)?)
            .header("X-Requested-With", "XMLHttpRequest")
            .form(&[
                ("__RequestVerificationToken", token),
                ("data", data.as_str()),
            ])
            .send()
            .await?;
        Ok(check_status(response)?.text().await?)
    }

    /// Typed declaration and its PDF URL for one search row.
    pub(crate) fn listing(
        &self,
        document: DeclarationDocument,
        fiscal_year: i32,
        row: &Row,
        concept: Option<&Concept>,
    ) -> Result<(Declaration, Url), PortalError> {
        let path = if document == DeclarationDocument::Payment && concept.is_none() {
            "/Consulta/RecuperarArchivoPagadas"
        } else {
            "/Consulta/RecuperarArchivo"
        };
        let mut url = join(self.base_url, path)?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("enLinea", "0")
                .append_pair("tipoDocumento", document_code(document))
                .append_pair("numeroOperacion", &row.numero_operacion.to_string())
                .append_pair("ejercicio", &fiscal_year.to_string());
            if let Some(concept) = concept {
                query
                    .append_pair("tipoArchivo", "0")
                    .append_pair("periodo", row.id_periodo.as_deref().unwrap_or_default())
                    .append_pair("tipoConcepto", &concept.code);
            }
        }
        let text = |value: &Option<String>| value.as_deref().unwrap_or_default().trim().to_owned();
        let declaration = Declaration {
            kind: self.kind,
            source: self.source,
            document,
            operation_number: row.numero_operacion,
            fiscal_year,
            period: text(&row.periodo),
            periodicity: text(&row.periodicidad),
            declaration_type: text(&row.tipo_declaracion),
            complementary_type: text(&row.tipo_complementaria),
            filed_on: row.fecha_declaracion.as_deref().and_then(parse_sat_date),
            capture_line: text(&row.linea_captura),
            part: None,
            concept: concept.map(|concept| concept.label.clone()),
            obligations: Vec::new(),
        };
        Ok((declaration, url))
    }
}

fn query(document_code: &str, fiscal_year: i32, conceptos: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "tipoDocumento": document_code,
        "idDeclaracion": "001",
        "tipoDeclaracion": "",
        "tipoComplementaria": "",
        "ejercicio": fiscal_year.to_string(),
        "periodicidad": "",
        "periodo": "",
        "fechaCausacion": "",
        "fechaPresentacion": "",
        "numeroOperacion": 0,
        "lineaCaptura": "",
        "conceptos": conceptos,
    })
}

pub(crate) fn page_token(html: &str) -> Result<String, PortalError> {
    anti_forgery_token(html, "#__AjaxAntiForgeryForm")
}

/// Concepts offered by the informative consult page. The page script holds them as
/// `var conceptos = "<JSON array of {key, value}>";` and fills `#TipoConcepto` from it.
pub(crate) fn concepts(html: &str) -> Result<Vec<Concept>, PortalError> {
    #[derive(Deserialize)]
    struct Entry {
        key: String,
        value: String,
    }
    let missing = || PortalError::Unexpected("informative consult page lists no concepts".into());
    let literal = html
        .split_once("var conceptos")
        .and_then(|(_, rest)| rest.split_once('='))
        .map(|(_, rest)| rest.trim_start())
        .ok_or_else(missing)?;
    let json: String = serde_json::Deserializer::from_str(literal)
        .into_iter::<String>()
        .next()
        .and_then(Result::ok)
        .ok_or_else(missing)?;
    let entries: Vec<Entry> = serde_json::from_str(&json).map_err(|_| missing())?;
    if entries.is_empty() {
        return Err(missing());
    }
    Ok(entries
        .into_iter()
        .map(|entry| Concept {
            code: entry.key.trim().to_owned(),
            label: super::normalize_text([entry.value.as_str()]),
        })
        .collect())
}

/// Parses `/Consulta/Buscar`. `Declaraciones` is a JSON-encoded string; SAT's
/// `NoResultadoConsulta` answer is an empty year, not an error.
pub(crate) fn parse_search(body: &str) -> Result<Vec<Row>, PortalError> {
    let response: SearchResponse = serde_json::from_str(body)
        .map_err(|error| PortalError::Unexpected(format!("search response: {error}")))?;
    if !response.is_valid {
        return match response.id_mensaje.as_deref() {
            Some(NO_RESULTS) => Ok(Vec::new()),
            message => Err(PortalError::Rejected(
                message.unwrap_or("no message").to_owned(),
            )),
        };
    }
    match response.declaraciones.as_deref().map(str::trim) {
        None | Some("") => Ok(Vec::new()),
        Some(rows) => serde_json::from_str(rows)
            .map_err(|error| PortalError::Unexpected(format!("declaration rows: {error}"))),
    }
}

/// Parses `/Consulta/CatalogoConcepto` into code → name. SAT's
/// `SinConceptosPresentados` answer is a year without obligations.
fn parse_concept_catalog(body: &str) -> Result<HashMap<String, String>, PortalError> {
    let response: ConceptCatalogResponse = serde_json::from_str(body)
        .map_err(|error| PortalError::Unexpected(format!("obligation catalog: {error}")))?;
    if response.is_valid {
        return Ok(response.catalogo_concepto);
    }
    match response.id_mensaje.as_deref() {
        Some(NO_OBLIGATIONS) => Ok(HashMap::new()),
        message => Err(PortalError::Rejected(
            message.unwrap_or("no message").to_owned(),
        )),
    }
}

fn obligations_by_operation(
    rows: &[Row],
    catalog: &HashMap<String, String>,
) -> HashMap<u64, Vec<Obligation>> {
    rows.iter()
        .map(|row| {
            let obligations = row
                .obligaciones
                .as_deref()
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|code| !code.is_empty())
                .map(|code| Obligation {
                    code: code.to_owned(),
                    name: catalog.get(code).cloned().unwrap_or_default(),
                })
                .collect();
            (row.numero_operacion, obligations)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarations::apps::{INFORMATIVE, PROVISIONAL};

    const ROWS: &str = r#"{"IsValid":true,"IdMensaje":"","Declaraciones":"[{\"TipoDeclaracion\":\"Complementaria\",\"TipoComplementaria\":\"Modificación de Obligaciones\",\"Periodo\":\"Diciembre\",\"NumeroOperacion\":230240085840,\"LineaCaptura\":\"04230ETA300037705272\",\"FechaDeclaracion\":\"19/01/2023\",\"Obligaciones\":null,\"FechaCausacion\":\"18/01/2023\",\"Periodicidad\":\"1-Mensual\",\"Estatus\":0},{\"TipoDeclaracion\":\"Normal\",\"TipoComplementaria\":\"\",\"Periodo\":\"Septiembre\",\"NumeroOperacion\":\"260380605526\",\"LineaCaptura\":\"\",\"FechaDeclaracion\":\"04/11/2026\",\"Obligaciones\":null,\"Periodicidad\":\"1-Mensual\",\"Estatus\":0,\"EstadoDeclaracion\":1,\"IdPeriodo\":\"009\"}]"}"#;

    #[test]
    fn search_rows_are_decoded_from_the_nested_json_string() {
        let rows = parse_search(ROWS).unwrap();

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].numero_operacion, 230240085840);
        assert_eq!(
            rows[0].tipo_complementaria.as_deref(),
            Some("Modificación de Obligaciones")
        );
        assert_eq!(rows[1].numero_operacion, 260380605526);
        assert_eq!(rows[1].id_periodo.as_deref(), Some("009"));
    }

    #[test]
    fn no_results_is_an_empty_year_but_other_rejections_are_errors() {
        let empty = r#"{"IsValid":false,"IdMensaje":"NoResultadoConsulta","Declaraciones":""}"#;
        assert_eq!(parse_search(empty).unwrap(), Vec::new());

        let rejected = r#"{"IsValid":false,"IdMensaje":"ErrorConsulta","Declaraciones":""}"#;
        assert!(matches!(
            parse_search(rejected),
            Err(PortalError::Rejected(message)) if message == "ErrorConsulta"
        ));

        assert!(matches!(
            parse_search("<!DOCTYPE html><html></html>"),
            Err(PortalError::Unexpected(_))
        ));
    }

    #[test]
    fn download_urls_follow_each_application_contract() {
        let rows = parse_search(ROWS).unwrap();

        let (declaration, url) = PROVISIONAL
            .listing(DeclarationDocument::Payment, 2022, &rows[0], None)
            .unwrap();
        assert_eq!(
            url.as_str(),
            "https://pstcdypisr.clouda.sat.gob.mx/Consulta/RecuperarArchivoPagadas?enLinea=0&tipoDocumento=2&numeroOperacion=230240085840&ejercicio=2022"
        );
        assert_eq!(declaration.kind, DeclarationKind::Provisional);
        assert_eq!(
            declaration.filed_on,
            chrono::NaiveDate::from_ymd_opt(2023, 1, 19)
        );
        assert_eq!(declaration.capture_line, "04230ETA300037705272");

        let diot = Concept {
            code: "9006".into(),
            label: "DIOT".into(),
        };
        let (declaration, url) = INFORMATIVE
            .listing(
                DeclarationDocument::Acknowledgement,
                2026,
                &rows[1],
                Some(&diot),
            )
            .unwrap();
        assert_eq!(
            url.as_str(),
            "https://pstcdi.clouda.sat.gob.mx/Consulta/RecuperarArchivo?enLinea=0&tipoDocumento=3&numeroOperacion=260380605526&ejercicio=2026&tipoArchivo=0&periodo=009&tipoConcepto=9006"
        );
        assert_eq!(declaration.concept.as_deref(), Some("DIOT"));
    }

    #[test]
    fn obligations_are_attached_by_operation_with_catalog_names() {
        let catalog = parse_concept_catalog(
            r#"{"IsValid":true,"IdMensaje":"","catalogoConcepto":{"0112":"ISR retenciones por salarios","0161":"ISR personas físicas. Actividad empresarial y profesional"}}"#,
        )
        .unwrap();
        let rows = parse_search(
            r#"{"IsValid":true,"IdMensaje":"","Declaraciones":"[{\"NumeroOperacion\":262060018722,\"Obligaciones\":\"0112,0161\"},{\"NumeroOperacion\":252280153493,\"Obligaciones\":\"0112\"}]"}"#,
        )
        .unwrap();

        let obligations = obligations_by_operation(&rows, &catalog);

        assert_eq!(
            obligations[&262060018722],
            vec![
                Obligation {
                    code: "0112".into(),
                    name: "ISR retenciones por salarios".into(),
                },
                Obligation {
                    code: "0161".into(),
                    name: "ISR personas físicas. Actividad empresarial y profesional".into(),
                },
            ]
        );
        assert_eq!(obligations[&252280153493].len(), 1);
        assert!(parse_concept_catalog(
            r#"{"IsValid":false,"IdMensaje":"SinConceptosPresentados","catalogoConcepto":{}}"#
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn informative_concepts_come_from_the_inline_script_json() {
        let html = r#"<script>
            var tipoDocumento = "3";
            var conceptos = "[{\"key\":\"9002\",\"value\":\"DIEMSE\"},{\"key\":\"9006\",\"value\":\"Declaración Informativa de Operaciones con Terceros (DIOT)\"}]";
            $(function () { CargarCatalogos(conceptos); });
        </script>"#;

        assert_eq!(
            concepts(html).unwrap(),
            vec![
                Concept {
                    code: "9002".into(),
                    label: "DIEMSE".into(),
                },
                Concept {
                    code: "9006".into(),
                    label: "Declaración Informativa de Operaciones con Terceros (DIOT)".into(),
                },
            ]
        );
        assert!(matches!(
            concepts("<select id=\"TipoConcepto\"></select>"),
            Err(PortalError::Unexpected(_))
        ));
    }

    #[test]
    fn digital_platform_urls_keep_the_application_directory() {
        use crate::declarations::apps::DIGITAL_PLATFORMS;
        assert_eq!(
            DIGITAL_PLATFORMS
                .consult_url(DeclarationDocument::Acknowledgement)
                .unwrap()
                .unwrap()
                .as_str(),
            "https://ptscpteweb.clouda.sat.gob.mx/PlaTec/Consulta/Consulta?tipoDocumento=3"
        );
        assert_eq!(
            INFORMATIVE
                .consult_url(DeclarationDocument::Payment)
                .unwrap(),
            None
        );
    }
}
