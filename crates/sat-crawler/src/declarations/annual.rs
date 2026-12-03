//! `anualpf`: `POST /Consulta/Buscar?Length=8` returns an HTML fragment with one
//! panel per document; each panel's `generaArchivo(...)` call names the PDF.

use super::{
    anti_forgery_token, check_status, join, normalize_text, parse_sat_date, selector, PortalError,
};
use crate::constants::ANNUAL_BASE_URL;
use crate::events::{Declaration, DeclarationDocument, DeclarationKind, DeclarationSource};
use reqwest::Url;
use scraper::{ElementRef, Html};

/// Hidden values the search form posts back.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SearchForm {
    pub token: String,
    pub rfc: String,
}

/// SAT `tipoDocumento` code; the annual application uses the same codes as the others.
fn document_code(document: DeclarationDocument) -> &'static str {
    super::json_portal::document_code(document)
}

pub(crate) fn consult_url(document: DeclarationDocument) -> Result<Url, PortalError> {
    join(
        ANNUAL_BASE_URL,
        &format!(
            "/Consulta/Consulta?tipoDocumento={}",
            document_code(document)
        ),
    )
}

/// Token and RFC the consult page's `form#frmBuscar` posts back.
pub(crate) fn search_form(html: &str) -> Result<SearchForm, PortalError> {
    let token = anti_forgery_token(html, "#frmBuscar")?;
    let rfc = Html::parse_document(html)
        .select(&selector("#frmBuscar input#Rfc"))
        .find_map(|input| input.value().attr("value"))
        .map(str::trim)
        .filter(|rfc| !rfc.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| PortalError::Unexpected("annual search form has no RFC".into()))?;
    Ok(SearchForm { token, rfc })
}

pub(crate) async fn search(
    client: &reqwest::Client,
    form: &SearchForm,
    document: DeclarationDocument,
    fiscal_year: i32,
) -> Result<Vec<(Declaration, Url)>, PortalError> {
    let year = fiscal_year.to_string();
    let form = [
        ("__RequestVerificationToken", form.token.as_str()),
        ("IdDocumento", document_code(document)),
        ("IdDeclaracion", "002"),
        ("Rfc", form.rfc.as_str()),
        ("IdTipoDeclaracion", ""),
        ("IdPeriodo", ""),
        ("IdEjercicio", year.as_str()),
        ("FechaPresentacion", ""),
        ("NumeroOperacion", ""),
        ("LineaCaptura", ""),
    ];
    let response = client
        .post(join(ANNUAL_BASE_URL, "/Consulta/Buscar?Length=8")?)
        .header("X-Requested-With", "XMLHttpRequest")
        .form(&form)
        .send()
        .await?;
    parse_results(
        &check_status(response)?.text().await?,
        document,
        fiscal_year,
    )
}

/// Parses the result fragment. An empty `#divResultado` is an empty year.
pub(crate) fn parse_results(
    html: &str,
    document: DeclarationDocument,
    fiscal_year: i32,
) -> Result<Vec<(Declaration, Url)>, PortalError> {
    let fragment = Html::parse_document(html);
    if fragment.select(&selector("#divResultado")).next().is_none() {
        return Err(PortalError::Unexpected(
            "annual search response has no #divResultado".into(),
        ));
    }
    fragment
        .select(&selector("#divResultado .panel.panel-default"))
        .map(|panel| parse_panel(panel, document, fiscal_year))
        .collect()
}

fn parse_panel(
    panel: ElementRef<'_>,
    document: DeclarationDocument,
    fiscal_year: i32,
) -> Result<(Declaration, Url), PortalError> {
    let fields = labelled_values(panel);
    let field = |label: &str| {
        fields
            .iter()
            .find(|(key, _)| key == label)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let onclick = panel
        .select(&selector("img[onclick*='generaArchivo(']"))
        .find_map(|image| image.value().attr("onclick"))
        .ok_or_else(|| PortalError::Unexpected("annual result without download link".into()))?;
    let call = GenerateCall::parse(onclick)?;

    let mut url = join(ANNUAL_BASE_URL, "/GeneraArchivo/GeneraArchivoPdf")?;
    url.query_pairs_mut()
        .append_pair("enLinea", "0")
        .append_pair("numeroOperacion", &call.operation_number.to_string())
        .append_pair("tipoDocumento", &call.document_code)
        .append_pair("uriBlob", &call.uri_blob)
        .append_pair("ejercicio", &call.fiscal_year.to_string());

    let declaration = Declaration {
        kind: DeclarationKind::Annual,
        source: DeclarationSource::Annual,
        document,
        operation_number: call.operation_number,
        fiscal_year,
        period: field("Período:"),
        periodicity: String::new(),
        declaration_type: field("Tipo de Declaración:"),
        complementary_type: field("Tipo de Complementaria:"),
        filed_on: parse_sat_date(&field("Fecha de Presentación:")),
        capture_line: field("Línea de Captura:"),
        part: blob_part(&call.uri_blob),
        concept: None,
        obligations: Vec::new(),
    };
    Ok((declaration, url))
}

/// `label.control-label` texts paired with the element that follows each label.
fn labelled_values(panel: ElementRef<'_>) -> Vec<(String, String)> {
    panel
        .select(&selector("label.control-label"))
        .filter_map(|label| {
            let value = label.next_siblings().find_map(ElementRef::wrap)?;
            Some((normalize_text(label.text()), normalize_text(value.text())))
        })
        .collect()
}

/// `…{guid}.2.pdf` is the second document of one operation (a parcialidad).
fn blob_part(uri_blob: &str) -> Option<u8> {
    let name = uri_blob.rsplit('/').next()?;
    let stem = name.rsplit_once('.')?.0;
    let (_, suffix) = stem.rsplit_once('.')?;
    (suffix.len() <= 2).then(|| suffix.parse().ok()).flatten()
}

/// Arguments of `generaArchivo(numeroOperacion, tipoDocumento, 'uriBlob', ejercicio)`.
struct GenerateCall {
    operation_number: u64,
    document_code: String,
    uri_blob: String,
    fiscal_year: i32,
}

impl GenerateCall {
    fn parse(onclick: &str) -> Result<Self, PortalError> {
        let malformed =
            || PortalError::Unexpected(format!("unrecognized download call: {onclick}"));
        let arguments = onclick
            .split_once("generaArchivo(")
            .and_then(|(_, rest)| rest.rsplit_once(')'))
            .map(|(arguments, _)| arguments)
            .ok_or_else(malformed)?;
        let (head, rest) = arguments.split_once('\'').ok_or_else(malformed)?;
        let (uri_blob, tail) = rest.rsplit_once('\'').ok_or_else(malformed)?;
        let mut head = head
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let operation_number = head
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(malformed)?;
        let document_code = head.next().ok_or_else(malformed)?.to_owned();
        let fiscal_year = tail
            .trim_matches(|c: char| c == ',' || c.is_whitespace())
            .parse()
            .map_err(|_| malformed())?;
        Ok(Self {
            operation_number,
            document_code,
            uri_blob: uri_blob.to_owned(),
            fiscal_year,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(heading: &str, operation: u64, kind: &str, complementary: &str, blob: &str) -> String {
        format!(
            r#"<div class="panel panel-default">
              <div class="panel-heading"><h4 class="panel-title"><a role="button">{heading}</a></h4></div>
              <div class="panel-collapse collapse in"><div class="panel-body">
                <div class="row"><div class="form-group">
                  <label class="col-sm-1 control-label">Período:</label>
                  <div class="col-sm-3">
                      Del Ejercicio <input id="hidConsulta" name="hidConsulta" type="hidden" value="" />
                  </div>
                  <label class="col-sm-2 control-label">No. de Operación:</label>
                  <div class="col-sm-2">{operation}</div>
                  <label class="control-label">Línea de Captura:</label>
                  <div class="col-sm-2">04250HCT985646209238</div>
                </div></div>
                <div class="row"><div class="form-group">
                  <label class="col-sm-2 control-label">Tipo de Declaración:</label>
                  <div class="col-sm-2">{kind}</div>
                  <label class="col-sm-2 control-label">Tipo de Complementaria:</label>
                  <div class="col-sm-2">{complementary}</div>
                  <label class="col-sm-2 control-label">Fecha de Presentación:</label>
                  <div class="col-sm-2">29/04/2025</div>
                </div></div>
                <div class="row"><div class="form-group">
                  <label class="col-sm-2 control-label">Descargar:</label>
                  <div class="col-sm-2"><img src="/Images/imagenpdf.jpg" onclick="generaArchivo({operation}, 3, '{blob}', 2024);" /></div>
                </div></div>
              </div></div>
            </div>"#
        )
    }

    #[test]
    fn every_panel_is_one_document_including_parcialidades() {
        let blob = "https://example.blob.core.windows.net/contenedoracuse/Recepcion.XAXX010101000.6.2024.0d0790e3-2b3a";
        let html = format!(
            r#"<div id="divFiltro"></div><div id="divResultado"><div class="panel-group">{}{}</div></div>"#,
            panel(
                "Complementaria / Del Ejercicio",
                250060464872,
                "Complementaria",
                "Modificaci&#243;n de Declaraci&#243;n",
                &format!("{blob}.pdf")
            ),
            panel(
                "Normal Parcialidad 2 / Del Ejercicio",
                250241211224,
                "Normal Parcialidad 2",
                "",
                &format!("{blob}.2.pdf")
            ),
        );

        let results = parse_results(&html, DeclarationDocument::Acknowledgement, 2024).unwrap();

        assert_eq!(results.len(), 2);
        let (first, url) = &results[0];
        assert_eq!(first.operation_number, 250060464872);
        assert_eq!(first.complementary_type, "Modificación de Declaración");
        assert_eq!(first.period, "Del Ejercicio");
        assert_eq!(first.part, None);
        assert_eq!(first.filed_on, chrono::NaiveDate::from_ymd_opt(2025, 4, 29));
        assert_eq!(
            url.query_pairs().find(|(k, _)| k == "uriBlob").unwrap().1,
            format!("{blob}.pdf")
        );
        let (second, _) = &results[1];
        assert_eq!(second.declaration_type, "Normal Parcialidad 2");
        assert_eq!(second.part, Some(2));
        assert_eq!(second.capture_line, "04250HCT985646209238");
    }

    #[test]
    fn empty_result_container_is_an_empty_year() {
        let html = r#"<div id="divFiltro"></div><div id="divResultado"> </div>"#;

        assert!(parse_results(html, DeclarationDocument::Declaration, 2018)
            .unwrap()
            .is_empty());
        assert!(matches!(
            parse_results("<html>login</html>", DeclarationDocument::Declaration, 2018),
            Err(PortalError::Unexpected(_))
        ));
    }

    #[test]
    fn numeric_blob_suffixes_mark_additional_documents() {
        assert_eq!(
            blob_part("https://h/contenedordeclaracion/RFC.6.2024.d47f4b07-0e4a.xml"),
            None
        );
        assert_eq!(
            blob_part("https://h/contenedoracuse/Recepcion.RFC.6.2024.d47f.3.pdf"),
            Some(3)
        );
    }
}
