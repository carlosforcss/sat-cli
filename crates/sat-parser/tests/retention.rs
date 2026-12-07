use chrono::NaiveDateTime;
use sat_parser::cfdi::retention::{parse_retention, Retention, RetentionNationality};
use sat_parser::cfdi::{CfdiError, RetentionKey, RetentionPaymentType};

fn fixture(name: &str) -> Retention {
    let path = format!(
        "{}/tests/fixtures/retentions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    parse_retention(&std::fs::read(path).unwrap()).unwrap()
}

fn datetime(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S").unwrap()
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn parses_v2_national_digital_platform_with_isr_and_iva() {
    let retention = fixture("v2_nacional_plataformas.xml");

    assert_eq!(retention.version, "2.0");
    assert_eq!(retention.uuid, "0F1E2D3C-4B5A-4968-8776-A5B4C3D2E1F0");
    assert_eq!(retention.stamped_at, Some(datetime("2025-02-03T10:16:30")));
    assert_eq!(retention.internal_folio.as_deref(), Some("PT-0001"));
    assert_eq!(retention.issued_at, datetime("2025-02-03T10:15:00"));
    assert_eq!(retention.issued_place.as_deref(), Some("01000"));
    assert_eq!(retention.key, "26");
    assert_eq!(
        RetentionKey::from_code(&retention.key),
        RetentionKey::DigitalPlatformServices
    );
    assert_eq!(retention.related, None);
    assert_eq!(retention.issuer.rfc, "EKU9003173C9");
    assert_eq!(retention.issuer.tax_regime.as_deref(), Some("601"));
    assert_eq!(retention.issuer.curp, None);
    assert_eq!(
        retention.receiver.nationality,
        RetentionNationality::Nacional
    );
    assert_eq!(retention.receiver.rfc.as_deref(), Some("XAXX010101000"));
    assert_eq!(retention.receiver.postal_code.as_deref(), Some("06000"));
    assert_eq!(retention.receiver.foreign_tax_id, None);
    assert_eq!(
        (
            retention.period.start_month,
            retention.period.end_month,
            retention.period.year
        ),
        (1, 1, 2025)
    );
    assert_eq!(retention.totals.operation_amount, "1000.00");
    assert_eq!(retention.totals.withheld_amount, "101.00");
    let taxes = &retention.totals.withheld_taxes;
    assert_eq!(taxes.len(), 2);
    assert_eq!(taxes[0].tax.as_deref(), Some("001"));
    assert_eq!(taxes[0].amount, "21.00");
    assert_eq!(
        RetentionPaymentType::from_code(&taxes[0].payment_type),
        RetentionPaymentType::ProvisionalIsr
    );
    assert_eq!(taxes[1].tax.as_deref(), Some("002"));
    assert_eq!(taxes[1].base.as_deref(), Some("1000.00"));

    assert_eq!(retention.complements.len(), 1);
    let complement = &retention.complements[0];
    assert_eq!(complement.name, "ServiciosPlataformasTecnologicas");
    assert_eq!(
        complement.namespace,
        "http://www.sat.gob.mx/esquemas/retencionpago/1/PlataformasTecnologicas10"
    );
    assert_eq!(complement.version.as_deref(), Some("1.0"));
    assert_eq!(complement.fields[0], ("Periodicidad".into(), "04".into()));
    assert_eq!(field(&complement.fields, "Version"), None);
    assert_eq!(field(&complement.fields, "schemaLocation"), None);
    assert_eq!(
        field(
            &complement.fields,
            "Servicios.DetallesDelServicio.ComisionDelServicio.Importe"
        ),
        Some("150.00")
    );
    assert_eq!(
        field(
            &complement.fields,
            "Servicios.DetallesDelServicio.FechaServ"
        ),
        Some("2025-01-15")
    );
}

#[test]
fn parses_v2_foreign_receiver_with_payments_abroad() {
    let retention = fixture("v2_extranjero_pagos.xml");

    assert_eq!(
        retention.receiver.nationality,
        RetentionNationality::Extranjero
    );
    assert_eq!(retention.receiver.rfc, None);
    assert_eq!(
        retention.receiver.name.as_deref(),
        Some("FOREIGN TEST COMPANY & CO")
    );
    assert_eq!(
        retention.receiver.foreign_tax_id.as_deref(),
        Some("FOREIGN-TAX-0001")
    );
    assert_eq!(retention.internal_folio, None);
    assert_eq!(retention.key_description, None);
    assert_eq!(retention.period.end_month, 12);
    let complement = &retention.complements[0];
    assert_eq!(complement.name, "Pagosaextranjeros");
    assert_eq!(
        complement.fields,
        [
            ("EsBenefEfectDelCobro".to_owned(), "NO".to_owned()),
            (
                "NoBeneficiario.PaisDeResidParaEfecFisc".to_owned(),
                "US".to_owned()
            ),
            ("NoBeneficiario.ConceptoPago".to_owned(), "2".to_owned()),
            (
                "NoBeneficiario.DescripcionConcepto".to_owned(),
                "Regalías de prueba".to_owned()
            ),
        ]
    );
}

#[test]
fn parses_v2_dividends_with_related_retention() {
    let retention = fixture("v2_dividendos.xml");

    assert_eq!(retention.key, "14");
    let related = retention.related.as_ref().unwrap();
    assert_eq!(related.relation_type, "04");
    assert_eq!(related.uuid, "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE");
    assert_eq!(retention.period.start_month, 1);
    assert_eq!(retention.totals.bimonthly_profit.as_deref(), Some("0.00"));
    assert_eq!(retention.totals.corresponding_isr.as_deref(), Some("0.00"));
    let complement = &retention.complements[0];
    assert_eq!(complement.name, "Dividendos");
    assert_eq!(
        field(&complement.fields, "DividOUtil.CveTipDivOUtil"),
        Some("01")
    );
    assert_eq!(
        field(&complement.fields, "Remanente.ProporcionRem"),
        Some("0.50")
    );
}

/// Shape seen in a real SAT download: BOM, attributes out of schema order, `xsi:schemaLocation`
/// on the root and the stamp, no `ImpRetenidos`, and the Intereses Hipotecarios complement.
#[test]
fn parses_v2_mortgage_interest_without_withheld_taxes() {
    let retention = fixture("v2_intereses_hipotecarios.xml");

    assert_eq!(retention.version, "2.0");
    assert_eq!(retention.key, "23");
    assert_eq!(
        RetentionKey::from_code(&retention.key),
        RetentionKey::MortgageInterest
    );
    assert_eq!(retention.uuid, "4D5E6F7A-8B9C-4D0E-9F1A-2B3C4D5E6F7A");
    assert_eq!(retention.issued_at, datetime("2025-01-20T08:30:00"));
    assert_eq!(retention.totals.exempt_amount, "12345.67");
    assert_eq!(retention.totals.withheld_amount, "0.00");
    assert!(retention.totals.withheld_taxes.is_empty());
    assert_eq!(retention.complements.len(), 1);
    let complement = &retention.complements[0];
    assert_eq!(complement.name, "Intereseshipotecarios");
    assert_eq!(
        complement.namespace,
        "http://www.sat.gob.mx/esquemas/retencionpago/1/intereseshipotecarios"
    );
    assert_eq!(complement.fields.len(), 7);
    assert_eq!(
        complement.fields[0],
        ("CreditoDeInstFinanc".to_owned(), "SI".to_owned())
    );
    assert_eq!(
        field(&complement.fields, "MontTotIntRealPagDeduc"),
        Some("12345.67")
    );
}

#[test]
fn parses_v1_interest_with_offset_and_legacy_codes() {
    let retention = fixture("v1_intereses.xml");

    assert_eq!(retention.version, "1.0");
    assert_eq!(retention.uuid, "3C4D5E6F-7A8B-4C9D-8E0F-1A2B3C4D5E6F");
    assert_eq!(retention.issued_at, datetime("2022-01-28T18:45:12"));
    assert_eq!(retention.issued_place, None);
    assert_eq!(retention.issuer.rfc, "EKU9003173C9");
    assert_eq!(retention.issuer.tax_regime, None);
    assert_eq!(
        retention.receiver.curp.as_deref(),
        Some("XEXX010101HNEXXXA4")
    );
    assert_eq!(retention.period.year, 2021);
    assert_eq!(retention.totals.exempt_amount, "0");
    assert_eq!(retention.totals.bimonthly_profit, None);
    let tax = &retention.totals.withheld_taxes[0];
    assert_eq!(tax.tax.as_deref(), Some("001"));
    assert_eq!(tax.amount, "1.45");
    assert_eq!(tax.payment_type, "Pago provisional");
    assert_eq!(
        RetentionPaymentType::from_code(&tax.payment_type).label(),
        Some("Pago provisional")
    );
    let complement = &retention.complements[0];
    assert_eq!(complement.name, "Intereses");
    assert_eq!(field(&complement.fields, "MontIntReal"), Some("12.50"));
}

#[test]
fn serializes_snake_case_json_and_round_trips() {
    let retention = fixture("v2_nacional_plataformas.xml");
    let json = serde_json::to_value(&retention).unwrap();

    assert_eq!(json["issued_at"], "2025-02-03T10:15:00");
    assert_eq!(json["receiver"]["nationality"], "Nacional");
    assert_eq!(
        json["totals"]["withheld_taxes"][1]["payment_type"],
        serde_json::json!("01")
    );
    assert_eq!(
        json["complements"][0]["fields"][0],
        serde_json::json!(["Periodicidad", "04"])
    );
    let back: Retention = serde_json::from_value(json).unwrap();
    assert_eq!(back, retention);
}

#[test]
fn rejects_other_roots_and_versions() {
    let invoice = br#"<?xml version="1.0"?><cfdi:Comprobante xmlns:cfdi="http://www.sat.gob.mx/cfd/4" Version="4.0"/>"#;
    assert!(matches!(
        parse_retention(invoice),
        Err(CfdiError::NotRetention { root }) if root == "Comprobante"
    ));

    let unknown_namespace =
        br#"<r:Retenciones xmlns:r="http://www.sat.gob.mx/esquemas/retencionpago/3" Version="3.0"/>"#;
    assert!(matches!(
        parse_retention(unknown_namespace),
        Err(CfdiError::UnsupportedRetention(_))
    ));

    let mismatched_version =
        br#"<r:Retenciones xmlns:r="http://www.sat.gob.mx/esquemas/retencionpago/2" Version="1.0"/>"#;
    assert!(matches!(
        parse_retention(mismatched_version),
        Err(CfdiError::UnsupportedRetention(_))
    ));

    assert!(matches!(
        parse_retention(b"\xEF\xBB\xBF <!DOCTYPE html><html><body>error</body></html>"),
        Err(CfdiError::NotCfdi)
    ));
}

#[test]
fn rejects_malformed_documents() {
    let path = format!(
        "{}/tests/fixtures/retentions/v2_dividendos.xml",
        env!("CARGO_MANIFEST_DIR")
    );
    let xml = std::fs::read_to_string(path).unwrap();

    let truncated = &xml[..xml.len() / 2];
    assert!(parse_retention(truncated.as_bytes()).is_err());

    let mismatched = xml.replace("</retenciones:Totales>", "</retenciones:Total>");
    assert!(matches!(
        parse_retention(mismatched.as_bytes()),
        Err(CfdiError::Xml(_))
    ));

    let unstamped = xml.replace("tfd:TimbreFiscalDigital", "tfd:OtroNodo");
    assert!(matches!(
        parse_retention(unstamped.as_bytes()),
        Err(CfdiError::InvalidRetention(message)) if message.contains("TimbreFiscalDigital")
    ));

    let no_amount = xml.replace(" MontoTotRet=\"200.00\"", "");
    assert!(matches!(
        parse_retention(no_amount.as_bytes()),
        Err(CfdiError::InvalidRetention(message)) if message.contains("MontoTotRet")
    ));

    let bad_month = xml.replace("MesFin=\"12\"", "MesFin=\"13\"");
    assert!(matches!(
        parse_retention(bad_month.as_bytes()),
        Err(CfdiError::InvalidRetention(message)) if message.contains("MesFin")
    ));

    let bad_date = xml.replace("2025-03-10T09:00:00", "10/03/2025");
    assert!(matches!(
        parse_retention(bad_date.as_bytes()),
        Err(CfdiError::InvalidRetention(message)) if message.contains("FechaExp")
    ));

    assert!(matches!(
        parse_retention(&[0x3c, 0xff, 0xfe]),
        Err(CfdiError::Xml(_)) | Err(CfdiError::InvalidRetention(_))
    ));
}
