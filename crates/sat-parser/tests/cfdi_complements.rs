//! Complements of a CFDI: which are read, which are only declared, and their versions. Every
//! value is invented.

use sat_parser::cfdi::{parse, Invoice};

const TFD: &str = r#"<tfd:TimbreFiscalDigital xmlns:tfd="http://www.sat.gob.mx/TimbreFiscalDigital" Version="1.1" UUID="AAAAAAAA-0000-4000-8000-000000000001" FechaTimbrado="2023-01-06T00:48:43" RfcProvCertif="AAA010101AAA" SelloCFD="x" NoCertificadoSAT="00001000000500000000" SelloSAT="y"/>"#;

/// A CFDI of type `P` (3.3 or 4.0) whose Complemento holds `complements`.
fn payment_cfdi(version: &str, namespaces: &str, complements: &str) -> Invoice {
    let receiver_extra = if version == "4.0" {
        r#" DomicilioFiscalReceptor="01000" RegimenFiscalReceptor="601""#
    } else {
        ""
    };
    let export = if version == "4.0" {
        r#" Exportacion="01""#
    } else {
        ""
    };
    let use_code = if version == "4.0" { "CP01" } else { "P01" };
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<cfdi:Comprobante xmlns:cfdi="http://www.sat.gob.mx/cfd/{major}" {namespaces} Version="{version}" Serie="T" Folio="1" Fecha="2023-01-05T00:40:41" Moneda="XXX" SubTotal="0" Total="0" TipoDeComprobante="P"{export} LugarExpedicion="01000" NoCertificado="00001000000500000001" Certificado="c" Sello="s">
<cfdi:Emisor Rfc="AAA010101AAA" Nombre="EMISOR DE PRUEBA" RegimenFiscal="601"/>
<cfdi:Receptor Rfc="BBB010101BBB" Nombre="RECEPTOR DE PRUEBA" UsoCFDI="{use_code}"{receiver_extra}/>
<cfdi:Conceptos><cfdi:Concepto Cantidad="1" ClaveUnidad="ACT" ClaveProdServ="84111506" Descripcion="Pago" ValorUnitario="0" Importe="0"/></cfdi:Conceptos>
<cfdi:Complemento>{complements}{TFD}</cfdi:Complemento>
</cfdi:Comprobante>"#,
        major = if version == "4.0" { "4" } else { "3" },
    );
    parse(&xml).unwrap_or_else(|e| panic!("fixture does not parse: {e}"))
}

#[test]
fn reads_a_pagos_1_0_complement_with_two_related_documents() {
    let invoice = payment_cfdi(
        "3.3",
        r#"xmlns:pago10="http://www.sat.gob.mx/Pagos""#,
        r#"<pago10:Pagos Version="1.0"><pago10:Pago FechaPago="2023-01-04T03:20:44" FormaDePagoP="03" MonedaP="MXN" Monto="300.00" NumOperacion="OP1" RfcEmisorCtaOrd="XEXX010101000" NomBancoOrdExt="BANCO DE PRUEBA" CtaOrdenante="0123456789" RfcEmisorCtaBen="BBB010101BBB" CtaBeneficiario="0987654321">
<pago10:DoctoRelacionado IdDocumento="AAAAAAAA-0000-4000-8000-0000000000A1" Serie="F" Folio="10" MonedaDR="MXN" MetodoDePagoDR="PPD" NumParcialidad="1" ImpSaldoAnt="500.00" ImpPagado="200.00" ImpSaldoInsoluto="300.00"/>
<pago10:DoctoRelacionado IdDocumento="AAAAAAAA-0000-4000-8000-0000000000A2" MonedaDR="USD" TipoCambioDR="0.05" MetodoDePagoDR="PPD" NumParcialidad="2" ImpSaldoAnt="10.00" ImpPagado="5.00" ImpSaldoInsoluto="5.00"/>
</pago10:Pago></pago10:Pagos>"#,
    );

    let payments = invoice.payments().expect("Pagos 1.0 is read");
    assert_eq!(payments.version, "1.0");
    assert!(payments.totals.is_none(), "1.0 has no Totales");
    assert_eq!(payments.payments.len(), 1);
    let payment = &payments.payments[0];
    assert_eq!(payment.payment_date, "2023-01-04T03:20:44");
    assert_eq!(payment.amount, "300.00");
    assert_eq!(payment.operation_number.as_deref(), Some("OP1"));
    assert_eq!(payment.bank_name.as_deref(), Some("BANCO DE PRUEBA"));
    assert_eq!(payment.related_documents.len(), 2);

    let first = &payment.related_documents[0];
    assert_eq!(first.document_id, "AAAAAAAA-0000-4000-8000-0000000000A1");
    assert_eq!(first.series.as_deref(), Some("F"));
    assert_eq!(first.fiscal_id.as_deref(), Some("10"));
    assert_eq!(first.installment_number, "1");
    assert_eq!(first.previous_balance, "500.00");
    assert_eq!(first.paid_amount, "200.00");
    assert_eq!(first.outstanding_balance, "300.00");
    assert_eq!(first.document_payment_method.as_deref(), Some("PPD"));
    assert!(first.tax_object.is_none() && first.exchange_equivalence.is_none());
    assert!(first.taxes.is_none());

    let second = &payment.related_documents[1];
    assert_eq!(second.document_currency.to_string(), "USD");
    assert_eq!(second.document_exchange_rate.as_deref(), Some("0.05"));
    assert!(second.exchange_equivalence.is_none());
}

#[test]
fn still_reads_a_pagos_2_0_complement() {
    let invoice = payment_cfdi(
        "4.0",
        r#"xmlns:pago20="http://www.sat.gob.mx/Pagos20""#,
        r#"<pago20:Pagos Version="2.0"><pago20:Totales MontoTotalPagos="200.00"/><pago20:Pago FechaPago="2023-01-04T03:20:44" FormaDePagoP="03" MonedaP="MXN" TipoCambioP="1" Monto="200.00">
<pago20:DoctoRelacionado IdDocumento="AAAAAAAA-0000-4000-8000-0000000000A1" MonedaDR="MXN" EquivalenciaDR="1" NumParcialidad="1" ImpSaldoAnt="500.00" ImpPagado="200.00" ImpSaldoInsoluto="300.00" ObjetoImpDR="01"/>
</pago20:Pago></pago20:Pagos>"#,
    );

    let payments = invoice.payments().expect("Pagos 2.0 is read");
    assert_eq!(payments.version, "2.0");
    assert_eq!(
        payments.totals.as_ref().unwrap().total_payments_amount,
        "200.00"
    );
    let doc = &payments.payments[0].related_documents[0];
    assert_eq!(doc.exchange_equivalence.as_deref(), Some("1"));
    assert_eq!(doc.tax_object.as_ref().unwrap().to_string(), "01");
    assert!(doc.document_exchange_rate.is_none() && doc.document_payment_method.is_none());
}

#[test]
fn lists_every_complement_with_its_version_and_whether_it_was_read() {
    let invoice = payment_cfdi(
        "3.3",
        r#"xmlns:pago10="http://www.sat.gob.mx/Pagos" xmlns:donat="http://www.sat.gob.mx/donat""#,
        r#"<pago10:Pagos Version="1.0"><pago10:Pago FechaPago="2023-01-04T03:20:44" FormaDePagoP="03" MonedaP="MXN" Monto="1.00"><pago10:DoctoRelacionado IdDocumento="AAAAAAAA-0000-4000-8000-0000000000A1" MonedaDR="MXN" NumParcialidad="1" ImpSaldoAnt="1.00" ImpPagado="1.00" ImpSaldoInsoluto="0.00"/></pago10:Pago></pago10:Pagos>
<donat:Donatarias version="1.1" noAutorizacion="1" fechaAutorizacion="2020-01-01" leyenda="x"/>"#,
    );

    let declared: Vec<_> = invoice
        .complement
        .as_ref()
        .unwrap()
        .declared
        .iter()
        .map(|c| (c.name.as_str(), c.version.as_deref(), c.read))
        .collect();
    assert_eq!(
        declared,
        [
            ("Pagos", Some("1.0"), true),
            ("Donatarias", Some("1.1"), false),
            ("TimbreFiscalDigital", Some("1.1"), true),
        ]
    );
    assert_eq!(
        invoice.complement.unwrap().declared[1].namespace,
        "http://www.sat.gob.mx/donat"
    );
}

#[test]
fn records_the_version_of_a_payroll_complement() {
    let invoice = payment_cfdi(
        "3.3",
        r#"xmlns:nomina12="http://www.sat.gob.mx/nomina12""#,
        r#"<nomina12:Nomina Version="1.2" TipoNomina="O" FechaPago="2023-01-15" FechaInicialPago="2023-01-01" FechaFinalPago="2023-01-15" NumDiasPagados="15"><nomina12:Receptor Curp="XEXX010101HNEXXXA4" TipoContrato="01" TipoRegimen="02" NumEmpleado="1" PeriodicidadPago="04" ClaveEntFed="JAL"/></nomina12:Nomina>"#,
    );

    let complement = invoice.complement.unwrap();
    assert_eq!(complement.payroll.as_ref().unwrap().version, "1.2");
    let payroll = complement
        .declared
        .iter()
        .find(|c| c.name == "Nomina")
        .unwrap();
    assert_eq!(payroll.version.as_deref(), Some("1.2"));
    assert!(payroll.read);
}

#[test]
fn a_complement_without_a_version_attribute_is_declared_with_no_version() {
    let invoice = payment_cfdi(
        "3.3",
        r#"xmlns:x="http://example.invalid/unknown""#,
        r#"<x:Thing a="1"/>"#,
    );
    let thing = &invoice.complement.unwrap().declared[0];
    assert_eq!(
        (thing.name.as_str(), thing.version.clone(), thing.read),
        ("Thing", None, false)
    );
}
