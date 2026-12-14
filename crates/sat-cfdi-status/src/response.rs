use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;

use crate::CfdiStatusError;

/// SAT's answer about one CFDI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CfdiStatus {
    /// `CodigoEstatus` as SAT wrote it (`S - Comprobante obtenido satisfactoriamente.`,
    /// `N - 601: La expresión impresa proporcionada no es válida.`, …).
    pub code: String,
    pub state: CfdiState,
    /// Whether and how the CFDI can be cancelled. `None` when it was not found (SAT then fills
    /// the other fields with values that mean nothing) or SAT left it empty.
    pub cancellability: Option<Cancellability>,
    /// The state of a cancellation request. `None` when there is none or it was not found.
    pub cancellation: Option<CancellationStatus>,
    /// Whether the issuer is on SAT's EFOS list. `None` when it was not found or SAT left it
    /// empty.
    pub efos: Option<EfosStatus>,
}

/// `Estado`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CfdiState {
    /// `Vigente`.
    Active,
    /// `Cancelado`.
    Cancelled,
    /// `No Encontrado`: SAT has no CFDI with this UUID, RFCs and total.
    NotFound,
}

/// `EsCancelable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cancellability {
    /// `Cancelable sin aceptación`.
    WithoutAcceptance,
    /// `Cancelable con aceptación`: the receiver must accept the cancellation.
    WithAcceptance,
    /// `No cancelable`.
    NotCancellable,
    /// Text SAT added after this crate was written, kept verbatim.
    Other(String),
}

/// `EstatusCancelacion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CancellationStatus {
    /// `En proceso`: waiting for the receiver to accept or reject (72 hours).
    InProgress,
    /// `Cancelado sin aceptación`.
    CancelledWithoutAcceptance,
    /// `Cancelado con aceptación`.
    CancelledWithAcceptance,
    /// `Plazo vencido`: the receiver did not answer in time, so it was cancelled.
    DeadlinePassed,
    /// `Solicitud rechazada`: the receiver rejected the cancellation; the CFDI stays live.
    Rejected,
    /// Text SAT added after this crate was written, kept verbatim.
    Other(String),
}

/// `ValidacionEFOS`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EfosStatus {
    /// `200`: the issuer is not on the EFOS list.
    NotListed,
    /// `100`: the issuer is on the EFOS list (simulated operations).
    Listed,
    /// Any other code, kept verbatim.
    Other(String),
}

#[derive(Default)]
struct Fields {
    code: Option<String>,
    state: Option<String>,
    cancellable: Option<String>,
    cancellation: Option<String>,
    efos: Option<String>,
    fault_code: Option<String>,
    fault_message: Option<String>,
}

fn read(xml: &str) -> Result<Fields, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut fields = Fields::default();
    let mut current: Option<String> = None;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(start) => {
                let name = String::from_utf8_lossy(start.local_name().as_ref()).into_owned();
                // An element present but empty (`<a:EstatusCancelacion/>` or with no text) is
                // recorded as an empty string, unlike an absent one.
                if let Some(s) = slot(&mut fields, &name) {
                    s.get_or_insert_with(String::new);
                }
                current = Some(name);
            }
            Event::Empty(empty) => {
                let name = String::from_utf8_lossy(empty.local_name().as_ref()).into_owned();
                if let Some(s) = slot(&mut fields, &name) {
                    s.get_or_insert_with(String::new);
                }
            }
            Event::Text(text) => {
                if let Some(name) = &current {
                    let value = text.unescape().map_err(|e| e.to_string())?;
                    if let Some(s) = slot(&mut fields, name) {
                        s.get_or_insert_with(String::new).push_str(&value);
                    }
                }
            }
            Event::End(_) => current = None,
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(fields)
}

fn slot<'a>(fields: &'a mut Fields, local_name: &str) -> Option<&'a mut Option<String>> {
    match local_name {
        "CodigoEstatus" => Some(&mut fields.code),
        "Estado" => Some(&mut fields.state),
        "EsCancelable" => Some(&mut fields.cancellable),
        "EstatusCancelacion" => Some(&mut fields.cancellation),
        "ValidacionEFOS" => Some(&mut fields.efos),
        "faultcode" => Some(&mut fields.fault_code),
        "faultstring" => Some(&mut fields.fault_message),
        _ => None,
    }
}

/// The SOAP fault in `xml`, if it is one.
pub(crate) fn fault(xml: &str) -> Option<CfdiStatusError> {
    let fields = read(xml).ok()?;
    if fields.fault_code.is_none() && fields.fault_message.is_none() {
        return None;
    }
    Some(CfdiStatusError::SoapFault {
        code: fields.fault_code.unwrap_or_default(),
        message: fields.fault_message.unwrap_or_default(),
    })
}

pub(crate) fn parse(xml: &str) -> Result<CfdiStatus, CfdiStatusError> {
    let fields = read(xml).map_err(CfdiStatusError::MalformedResponse)?;
    let code = fields
        .code
        .ok_or_else(|| CfdiStatusError::MalformedResponse("no CodigoEstatus".into()))?;
    let state_text = fields
        .state
        .ok_or_else(|| CfdiStatusError::MalformedResponse(format!("no Estado ({code})")))?;
    let state = match normalise(&state_text).as_str() {
        "vigente" => CfdiState::Active,
        "cancelado" => CfdiState::Cancelled,
        "no encontrado" => CfdiState::NotFound,
        _ => {
            return Err(CfdiStatusError::MalformedResponse(format!(
                "unknown Estado {state_text:?} ({code})"
            )))
        }
    };
    if state == CfdiState::NotFound {
        return Ok(CfdiStatus {
            code,
            state,
            cancellability: None,
            cancellation: None,
            efos: None,
        });
    }
    Ok(CfdiStatus {
        code,
        state,
        cancellability: non_empty(fields.cancellable).map(|v| match normalise(&v).as_str() {
            "cancelable sin aceptación" => Cancellability::WithoutAcceptance,
            "cancelable con aceptación" => Cancellability::WithAcceptance,
            "no cancelable" => Cancellability::NotCancellable,
            _ => Cancellability::Other(v),
        }),
        cancellation: non_empty(fields.cancellation).map(|v| match normalise(&v).as_str() {
            "en proceso" => CancellationStatus::InProgress,
            "cancelado sin aceptación" => CancellationStatus::CancelledWithoutAcceptance,
            "cancelado con aceptación" => CancellationStatus::CancelledWithAcceptance,
            "plazo vencido" => CancellationStatus::DeadlinePassed,
            "solicitud rechazada" => CancellationStatus::Rejected,
            _ => CancellationStatus::Other(v),
        }),
        efos: non_empty(fields.efos).map(|v| match v.as_str() {
            "200" => EfosStatus::NotListed,
            "100" => EfosStatus::Listed,
            _ => EfosStatus::Other(v),
        }),
    })
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn normalise(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_live_cfdi() {
        let status = parse(include_str!("../tests/fixtures/active.xml")).unwrap();
        assert_eq!(
            status,
            CfdiStatus {
                code: "S - Comprobante obtenido satisfactoriamente.".into(),
                state: CfdiState::Active,
                cancellability: Some(Cancellability::WithAcceptance),
                cancellation: None,
                efos: Some(EfosStatus::NotListed),
            }
        );
    }

    #[test]
    fn reads_a_cancelled_cfdi() {
        let status = parse(include_str!("../tests/fixtures/cancelled.xml")).unwrap();
        assert_eq!(status.state, CfdiState::Cancelled);
        assert_eq!(
            status.cancellability,
            Some(Cancellability::WithoutAcceptance)
        );
        assert_eq!(
            status.cancellation,
            Some(CancellationStatus::CancelledWithoutAcceptance)
        );
    }

    #[test]
    fn a_cfdi_not_found_drops_the_meaningless_fields_sat_still_sends() {
        let status = parse(include_str!("../tests/fixtures/not_found.xml")).unwrap();
        assert_eq!(status.state, CfdiState::NotFound);
        assert!(status.code.starts_with("N - 601"));
        assert_eq!(status.cancellability, None);
        assert_eq!(status.cancellation, None);
        assert_eq!(status.efos, None);
    }

    fn envelope(state: &str, cancellable: &str, cancellation: &str, efos: &str) -> String {
        format!(
            "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>\
             <ConsultaResponse xmlns=\"http://tempuri.org/\"><ConsultaResult xmlns:a=\"x\">\
             <a:CodigoEstatus>S - ok</a:CodigoEstatus><a:EsCancelable>{cancellable}</a:EsCancelable>\
             <a:Estado>{state}</a:Estado><a:EstatusCancelacion>{cancellation}</a:EstatusCancelacion>\
             <a:ValidacionEFOS>{efos}</a:ValidacionEFOS></ConsultaResult></ConsultaResponse>\
             </s:Body></s:Envelope>"
        )
    }

    #[test]
    fn reads_every_documented_value_and_keeps_new_ones_verbatim() {
        let s = parse(&envelope("Vigente", "No cancelable", "En proceso", "100")).unwrap();
        assert_eq!(s.cancellability, Some(Cancellability::NotCancellable));
        assert_eq!(s.cancellation, Some(CancellationStatus::InProgress));
        assert_eq!(s.efos, Some(EfosStatus::Listed));
        for (text, expected) in [
            (
                "Cancelado con aceptación",
                CancellationStatus::CancelledWithAcceptance,
            ),
            ("Plazo vencido", CancellationStatus::DeadlinePassed),
            ("Solicitud rechazada", CancellationStatus::Rejected),
            ("Algo nuevo", CancellationStatus::Other("Algo nuevo".into())),
        ] {
            let s = parse(&envelope("Vigente", "", text, "")).unwrap();
            assert_eq!(s.cancellation, Some(expected));
            assert_eq!(s.cancellability, None);
            assert_eq!(s.efos, None);
        }
        let s = parse(&envelope("Vigente", "Otra cosa", "", "300")).unwrap();
        assert_eq!(
            s.cancellability,
            Some(Cancellability::Other("Otra cosa".into()))
        );
        assert_eq!(s.efos, Some(EfosStatus::Other("300".into())));
    }

    #[test]
    fn an_unknown_state_or_missing_fields_are_malformed() {
        assert!(matches!(
            parse(&envelope("Quizá", "", "", "")),
            Err(CfdiStatusError::MalformedResponse(_))
        ));
        assert!(matches!(
            parse("<html><body>Service Unavailable</body></html>"),
            Err(CfdiStatusError::MalformedResponse(_))
        ));
        assert!(matches!(
            parse("<a><b></a>"),
            Err(CfdiStatusError::MalformedResponse(_))
        ));
    }

    #[test]
    fn reads_a_soap_fault() {
        let xml = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>\
                   <s:Fault><faultcode>s:Client</faultcode><faultstring xml:lang=\"es-MX\">Bad\
                   </faultstring></s:Fault></s:Body></s:Envelope>";
        match fault(xml) {
            Some(CfdiStatusError::SoapFault { code, message }) => {
                assert_eq!(code, "s:Client");
                assert_eq!(message, "Bad");
            }
            other => panic!("{other:?}"),
        }
        assert!(fault(include_str!("../tests/fixtures/active.xml")).is_none());
    }
}
