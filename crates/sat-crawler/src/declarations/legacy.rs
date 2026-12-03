//! `ptscdecprov` (legacy DyP, ASP.NET WebForms). The browser runs the search and
//! clicks each operation link; the postback points `iframe#frameDyP` at
//! `Pdf.aspx?p=…`, which is then fetched with the session cookies.

use super::{join, normalize_text, parse_sat_date, selector, PortalError};
use crate::constants::LEGACY_PROVISIONAL_BASE_URL;
use crate::events::{Declaration, DeclarationDocument, DeclarationKind, DeclarationSource};
use reqwest::Url;
use scraper::Html;

pub(crate) const SEARCH_BUTTON_ID: &str = "MainContent_btnBuscar";
pub(crate) const YEAR_SELECT_ID: &str =
    "MainContent_wucConsultasDeclaracion_wucDdlEjercicioFiscal_ddlCatalogo";
pub(crate) const FRAME_ID: &str = "frameDyP";
const GRID_ID: &str = "MainContent_wucConsultasDeclaracion_gvDeclaraciones";
const EMPTY_TEXT: &str = "no retornan ningún resultado";

pub(crate) fn page_url(document: DeclarationDocument) -> Result<Url, PortalError> {
    let page = match document {
        DeclarationDocument::Declaration => "ConsultaDeclaracion.aspx",
        DeclarationDocument::Acknowledgement => "ReimpresionAcuse.aspx",
        DeclarationDocument::Payment => "ConsultaDeclaracionesPagadas.aspx",
    };
    join(LEGACY_PROVISIONAL_BASE_URL, &format!("/Paginas/{page}"))
}

/// One grid row; `link_id` is the element whose postback loads the PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub link_id: String,
    pub declaration: Declaration,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SearchState {
    /// Neither results nor SAT's empty-state message is on the page yet.
    Pending,
    Empty,
    Rows(Vec<Row>),
}

/// Reads the search outcome from the full page HTML.
pub(crate) fn parse_search_state(
    html: &str,
    document: DeclarationDocument,
    fiscal_year: i32,
) -> SearchState {
    let page = Html::parse_document(html);
    let Some(grid) = page.select(&selector(&format!("table#{GRID_ID}"))).next() else {
        let text = normalize_text(page.root_element().text()).to_lowercase();
        return if text.contains(EMPTY_TEXT) {
            SearchState::Empty
        } else {
            SearchState::Pending
        };
    };
    let rows = grid
        .select(&selector("tr"))
        .filter_map(|row| {
            let cells: Vec<_> = row.select(&selector("td")).collect();
            let link = cells.first()?.select(&selector("a[id]")).next()?;
            let text = |index: usize| {
                cells
                    .get(index)
                    .map(|cell| normalize_text(cell.text()))
                    .unwrap_or_default()
            };
            let operation_number = normalize_text(link.text()).parse().ok()?;
            Some(Row {
                link_id: link.value().id()?.to_owned(),
                declaration: Declaration {
                    kind: DeclarationKind::Provisional,
                    source: DeclarationSource::LegacyProvisional,
                    document,
                    operation_number,
                    fiscal_year,
                    declaration_type: text(1),
                    complementary_type: text(2),
                    capture_line: text(3),
                    filed_on: parse_sat_date(&text(4)),
                    period: text(5),
                    periodicity: String::new(),
                    part: None,
                    concept: None,
                    obligations: Vec::new(),
                },
            })
        })
        .collect();
    SearchState::Rows(rows)
}

/// Absolute `Pdf.aspx` URL from the `iframe#frameDyP` `src` attribute.
pub(crate) fn pdf_url(frame_src: &str) -> Option<Url> {
    let src = frame_src.split('#').next()?.trim();
    if !src.contains("Pdf.aspx?p=") {
        return None;
    }
    join(LEGACY_PROVISIONAL_BASE_URL, "/Paginas/")
        .ok()?
        .join(src)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: &str = r#"<html><body><div id="upDYP">
      <table class="table" id="MainContent_wucConsultasDeclaracion_gvDeclaraciones"><tbody>
        <tr><th>No. de Operación</th><th>Tipo de Declaración</th><th>Tipo de Complementaria</th>
            <th>Línea de Captura</th><th>Fecha Presentación</th><th>Período</th></tr>
        <tr><td><a onclick="consultaPDF = true;" id="MainContent_wucConsultasDeclaracion_gvDeclaraciones_lbtnNumOp_0"
              href="javascript:__doPostBack('ctl00$MainContent$wucConsultasDeclaracion$gvDeclaraciones$ctl02$lbtnNumOp','')">512310488</a></td>
            <td>Complementaria</td><td>Modificación de Obligaciones</td><td>04230ETJ790037703234</td>
            <td>19/01/2023</td><td>Diciembre</td></tr>
        <tr><td><a id="MainContent_wucConsultasDeclaracion_gvDeclaraciones_lbtnNumOp_1" href="javascript:void(0)">508482453</a></td>
            <td>Normal</td><td>&nbsp;</td><td>&nbsp;</td><td>21/12/2022</td><td>Noviembre</td></tr>
      </tbody></table></div></body></html>"#;

    #[test]
    fn grid_rows_keep_the_postback_link_and_row_data() {
        let SearchState::Rows(rows) =
            parse_search_state(GRID, DeclarationDocument::Acknowledgement, 2022)
        else {
            panic!("expected rows");
        };

        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].link_id,
            "MainContent_wucConsultasDeclaracion_gvDeclaraciones_lbtnNumOp_0"
        );
        assert_eq!(rows[0].declaration.operation_number, 512310488);
        assert_eq!(
            rows[0].declaration.complementary_type,
            "Modificación de Obligaciones"
        );
        assert_eq!(rows[0].declaration.period, "Diciembre");
        assert_eq!(rows[1].declaration.capture_line, "");
        assert_eq!(
            rows[1].declaration.filed_on,
            chrono::NaiveDate::from_ymd_opt(2022, 12, 21)
        );
    }

    #[test]
    fn empty_state_is_distinguished_from_a_page_still_loading() {
        let empty = "<html><body><span>Los datos ingresados no retornan ningún resultado. Favor de verificar.</span></body></html>";

        assert_eq!(
            parse_search_state(empty, DeclarationDocument::Payment, 2021),
            SearchState::Empty
        );
        assert_eq!(
            parse_search_state(
                "<html><body>Buscar</body></html>",
                DeclarationDocument::Payment,
                2021
            ),
            SearchState::Pending
        );
    }

    #[test]
    fn frame_source_becomes_an_absolute_pdf_url() {
        assert_eq!(
            pdf_url("Pdf.aspx?p=bsI2QMcij-Ef_aD2&#toolbar=0")
                .unwrap()
                .as_str(),
            "https://ptscdecprov.clouda.sat.gob.mx/Paginas/Pdf.aspx?p=bsI2QMcij-Ef_aD2&"
        );
        assert_eq!(pdf_url(""), None);
    }
}
