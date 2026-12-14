use sat_cfdi_status::{CfdiState, CfdiStatusClient, CfdiStatusError, CfdiStatusQuery};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERVICE: &str = "/ConsultaCFDIService.svc";
const UUID: &str = "CEE4BE01-ADFA-4DEB-8421-ADD60F0BEDAC";

fn client(server: &MockServer) -> CfdiStatusClient {
    CfdiStatusClient::with_endpoint(&format!("{}{SERVICE}", server.uri())).unwrap()
}

fn query() -> CfdiStatusQuery {
    CfdiStatusQuery::new("POT9207213D6", "DIM8701081LA", "2010.01", UUID).unwrap()
}

#[tokio::test]
async fn posts_the_printed_expression_as_sat_expects() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERVICE))
        .and(header("SOAPAction", "http://tempuri.org/IConsultaCFDIService/Consulta"))
        .and(header("Content-Type", "text/xml; charset=utf-8"))
        .and(body_string_contains(format!(
            "<tem:expresionImpresa>?re=POT9207213D6&amp;rr=DIM8701081LA&amp;tt=2010.01&amp;id={UUID}</tem:expresionImpresa>"
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/active.xml")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let status = client(&server).query(&query()).await.unwrap();
    assert_eq!(status.state, CfdiState::Active);
}

#[tokio::test]
async fn not_found_is_an_answer_not_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/not_found.xml")),
        )
        .mount(&server)
        .await;

    let status = client(&server).query(&query()).await.unwrap();
    assert_eq!(status.state, CfdiState::NotFound);
}

#[tokio::test]
async fn faults_http_errors_and_garbage_are_distinct_errors() {
    let server = MockServer::start().await;
    let fault =
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
                 <faultcode>s:Server</faultcode><faultstring>Error interno</faultstring></s:Fault>\
                 </s:Body></s:Envelope>";
    Mock::given(body_string_contains("tt=1&amp;"))
        .respond_with(ResponseTemplate::new(500).set_body_string(fault))
        .mount(&server)
        .await;
    Mock::given(body_string_contains("tt=2&amp;"))
        .respond_with(ResponseTemplate::new(503).set_body_string("Service Unavailable"))
        .mount(&server)
        .await;
    Mock::given(body_string_contains("tt=3&amp;"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>maintenance</html>"))
        .mount(&server)
        .await;
    let client = client(&server);
    let with_total =
        |t: &str| CfdiStatusQuery::new("POT9207213D6", "DIM8701081LA", t, UUID).unwrap();

    assert!(matches!(
        client.query(&with_total("1")).await,
        Err(CfdiStatusError::SoapFault { code, message }) if code == "s:Server" && message == "Error interno"
    ));
    assert!(matches!(
        client.query(&with_total("2")).await,
        Err(CfdiStatusError::HttpStatus(503))
    ));
    assert!(matches!(
        client.query(&with_total("3")).await,
        Err(CfdiStatusError::MalformedResponse(_))
    ));
}

#[tokio::test]
async fn an_unreachable_service_is_a_request_error() {
    let client =
        CfdiStatusClient::with_endpoint("http://127.0.0.1:9/ConsultaCFDIService.svc").unwrap();
    assert!(matches!(
        client.query(&query()).await,
        Err(CfdiStatusError::Request(_))
    ));
    assert!(matches!(
        CfdiStatusClient::with_endpoint("not a url"),
        Err(CfdiStatusError::InvalidEndpoint(_))
    ));
}
