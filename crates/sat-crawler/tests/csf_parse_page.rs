//! Parser behavior against the SAT QR validator pages. The `scrap_*.html` and `error.html`
//! fixtures come from `phpcfdi/csf-scraper` (MIT, see `fixtures/csf/LICENSE-phpcfdi-csf-scraper`).

use chrono::NaiveDate;
use sat_crawler::csf::{parse_page, CsfClientError};
use sat_parser::csf::{Identity, Rfc};
use serde_json::json;

fn date(value: &str) -> Option<NaiveDate> {
    Some(NaiveDate::parse_from_str(value, "%d-%m-%Y").unwrap())
}

fn regimen_row(regimen: &str, id: Option<&str>, alta: &str) -> serde_json::Value {
    json!({"regimen": regimen, "regimen_id": id, "fecha_alta": date(alta)})
}

const CIF: &str = "1904014102123";

#[test]
fn parses_persona_moral() {
    let rfc = Rfc::parse("DIM8701081LA").unwrap();
    let taxpayer = parse_page(include_str!("fixtures/csf/scrap_moral.html"), &rfc, CIF).unwrap();

    assert_eq!(
        serde_json::to_value(&taxpayer).unwrap(),
        json!({
            "rfc": "DIM8701081LA",
            "id_cif": CIF,
            "tipo_persona": "moral",
            "razon_social": "Mi razón social",
            "regimen_de_capital": "SA DE CV",
            "fecha_constitucion": "2019-02-21",
            "fecha_inicio_operaciones": "2019-02-21",
            "situacion_contribuyente": "ACTIVO",
            "fecha_ultimo_cambio_situacion": "2019-02-21",
            "entidad_federativa": "CIUDAD DE MEXICO",
            "municipio_delegacion": "CUAUHTEMOC",
            "colonia": "CUAUHTEMOC",
            "localidad": "",
            "tipo_vialidad": "Tipo vialidad",
            "nombre_vialidad": "PASEO DE LA REFORMA",
            "numero_exterior": "143",
            "numero_interior": "Piso 69",
            "codigo_postal": "72055",
            "correo_electronico": "example@example.com",
            "al": "CIUDAD DE MEXICO 2",
            "regimenes": [regimen_row(
                "Régimen General de Ley Personas Morales",
                Some("601"),
                "21-02-2019"
            )],
            "extra_data": {}
        })
    );
}

#[test]
fn parses_persona_fisica() {
    let rfc = Rfc::parse("COSC8001137NA").unwrap();
    let taxpayer = parse_page(include_str!("fixtures/csf/scrap_fisica.html"), &rfc, CIF).unwrap();

    assert_eq!(
        taxpayer.identity,
        Identity::Fisica {
            curp: "CURP".to_owned(),
            nombre: "JUAN".to_owned(),
            apellido_paterno: "PEREZ".to_owned(),
            apellido_materno: "RODRIGUEZ".to_owned(),
            fecha_nacimiento: date("01-05-1973"),
        }
    );
    assert_eq!(taxpayer.fecha_inicio_operaciones, date("03-11-2004"));
    assert_eq!(taxpayer.situacion_contribuyente, "ACTIVO");
    assert_eq!(taxpayer.fecha_ultimo_cambio_situacion, date("03-11-2004"));
    assert_eq!(taxpayer.municipio_delegacion, "IZTAPALAPA");
    assert_eq!(taxpayer.numero_interior, "");
    assert_eq!(taxpayer.correo_electronico, "");
    assert_eq!(taxpayer.al, "CIUDAD DE MEXICO 3");
    assert_eq!(
        serde_json::to_value(&taxpayer.regimenes).unwrap(),
        json!([regimen_row(
            "Régimen de Incorporación Fiscal",
            Some("621"),
            "01-01-2014"
        )])
    );
    assert!(taxpayer.extra_data.is_empty());
}

#[test]
fn pairs_each_regime_with_its_own_alta_date() {
    let rfc = Rfc::parse("COSC8001137NA").unwrap();
    let taxpayer =
        parse_page(include_str!("fixtures/csf/scrap_regimenes.html"), &rfc, CIF).unwrap();

    assert_eq!(
        serde_json::to_value(&taxpayer.regimenes).unwrap(),
        json!([
            regimen_row(
                "Régimen de Sueldos y Salarios e Ingresos Asimilados a Salarios",
                Some("605"),
                "01-01-2018"
            ),
            regimen_row(
                "Régimen Simplificado de Confianza",
                Some("626"),
                "09-02-2022"
            ),
        ])
    );
    assert_eq!(taxpayer.tipo_vialidad, "CALZADA (CALZ.)");
    assert_eq!(taxpayer.entidad_federativa, "QUERETARO");
}

#[test]
fn localidad_replaces_colonia_when_sat_shows_localidad() {
    let rfc = Rfc::parse("DIM8701081LA").unwrap();
    let taxpayer = parse_page(
        include_str!("fixtures/csf/scrap_moral_without_colonia.html"),
        &rfc,
        CIF,
    )
    .unwrap();

    assert_eq!(taxpayer.colonia, "");
    assert_eq!(taxpayer.localidad, "30210010");
    assert_eq!(taxpayer.numero_exterior, "SIN NUMERO");
    assert!(matches!(
        taxpayer.identity,
        Identity::Moral { ref razon_social, fecha_constitucion, .. }
            if razon_social == "MI RAZON" && fecha_constitucion == date("29-12-1997")
    ));
}

#[test]
fn unknown_labels_are_kept_instead_of_dropped() {
    let html = r#"<table><tbody class="ui-datatable-data ui-widget-content">
        <tr><td role="gridcell"><span>Situación del contribuyente:</span></td><td>ACTIVO</td></tr>
        <tr><td role="gridcell"><span>Nuevo dato SAT:</span></td><td> algo
            nuevo </td></tr>
        <tr><td role="gridcell"><span>Nombre:</span></td><td>NO ES MORAL</td></tr>
    </tbody></table>"#;
    let rfc = Rfc::parse("DIM8701081LA").unwrap();
    let taxpayer = parse_page(html, &rfc, CIF).unwrap();

    assert_eq!(taxpayer.situacion_contribuyente, "ACTIVO");
    assert_eq!(taxpayer.extra_data["Nuevo dato SAT:"], "algo nuevo");
    assert_eq!(taxpayer.extra_data["Nombre:"], "NO ES MORAL");
}

#[test]
fn sat_not_found_page_is_a_typed_error() {
    let rfc = Rfc::parse("COSC8001137NA").unwrap();
    let error = parse_page(include_str!("fixtures/csf/error.html"), &rfc, CIF).unwrap_err();
    let CsfClientError::NotFound(message) = error else {
        panic!("expected NotFound, got {error:?}");
    };
    assert!(message.contains("No se encontró información"), "{message}");

    // Page SAT returns today for an RFC that has no CSF issued.
    let live = r#"<div class="ui-messages ui-widget"><div class="ui-messages-info ui-corner-all">
        <span class="ui-messages-info-icon"></span><ul><li>
        <span class="ui-messages-info-summary"></span>
        <span class="ui-messages-info-detail">Al RFC: COSC8001137NA no se le ha emitido su Cédula de identificación fiscal</span>
        </li></ul></div></div>"#;
    let CsfClientError::NotFound(message) = parse_page(live, &rfc, CIF).unwrap_err() else {
        panic!("expected NotFound");
    };
    assert!(message.starts_with("Al RFC: COSC8001137NA"), "{message}");
}

#[test]
fn page_without_fiscal_data_is_rejected() {
    let rfc = Rfc::parse("COSC8001137NA").unwrap();
    for html in ["", "<html><body><h1>Service unavailable</h1></body></html>"] {
        assert!(matches!(
            parse_page(html, &rfc, CIF),
            Err(CsfClientError::UnrecognizedPage)
        ));
    }
}
