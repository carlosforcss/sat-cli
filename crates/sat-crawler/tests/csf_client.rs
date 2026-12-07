use sat_crawler::csf::{CsfClient, CsfClientError};
use sat_parser::csf::{CsfError, Identity};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PAGE: &str = "/app/qr/faces/pages/mobile/validadorqr.jsf";

fn client(server: &MockServer) -> CsfClient {
    CsfClient::with_endpoint(&format!("{}{PAGE}", server.uri())).unwrap()
}

#[tokio::test]
async fn requests_the_qr_validator_with_sat_query_shape() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGE))
        .and(query_param("D1", "10"))
        .and(query_param("D2", "1"))
        .and(query_param("D3", "1904014102123_DIM8701081LA"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(include_str!("fixtures/csf/scrap_moral.html")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let taxpayer = client(&server)
        .fetch(" dim8701081la ", "1904014102123")
        .await
        .unwrap();

    assert_eq!(taxpayer.rfc, "DIM8701081LA");
    assert_eq!(taxpayer.id_cif, "1904014102123");
    assert!(matches!(taxpayer.identity, Identity::Moral { .. }));
}

#[tokio::test]
async fn invalid_input_fails_before_any_request() {
    let server = MockServer::start().await;
    let client = client(&server);

    assert!(matches!(
        client.fetch("bad-rfc", "1904014102123").await,
        Err(CsfClientError::Document(CsfError::InvalidRfc(_)))
    ));
    assert!(matches!(
        client.fetch("DIM8701081LA", "12&D3=x").await,
        Err(CsfClientError::Document(CsfError::InvalidIdCif(_)))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn not_found_page_and_http_failures_are_distinct_errors() {
    let server = MockServer::start().await;
    Mock::given(query_param("D3", "1_COSC8001137NA"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/csf/error.html")),
        )
        .mount(&server)
        .await;
    Mock::given(query_param("D3", "2_COSC8001137NA"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let client = client(&server);

    assert!(matches!(
        client.fetch("COSC8001137NA", "1").await,
        Err(CsfClientError::NotFound(_))
    ));
    assert!(matches!(
        client.fetch("COSC8001137NA", "2").await,
        Err(CsfClientError::HttpStatus(503))
    ));
}

#[tokio::test]
async fn transport_errors_do_not_leak_the_taxpayer_data() {
    let released_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client =
        CsfClient::with_endpoint(&format!("http://127.0.0.1:{released_port}{PAGE}")).unwrap();
    let error = client
        .fetch("COSC8001137NA", "1904014102123")
        .await
        .unwrap_err();
    let message = error.to_string();
    assert!(matches!(error, CsfClientError::Request(_)), "{message}");
    assert!(!message.contains("COSC8001137NA"), "{message}");
    assert!(!message.contains("1904014102123"), "{message}");
}

#[test]
fn rejects_an_unparseable_endpoint() {
    assert!(matches!(
        CsfClient::with_endpoint("not a url"),
        Err(CsfClientError::InvalidEndpoint(_))
    ));
}

#[tokio::test]
async fn pdf_without_text_never_reaches_sat() {
    let server = MockServer::start().await;
    assert!(matches!(
        client(&server).fetch_from_pdf(b"not a pdf").await,
        Err(CsfClientError::Document(CsfError::Pdf(_)))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}
