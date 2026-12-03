//! HTTP clients and parsers for SAT's declaration applications.
//!
//! The browser only authenticates (and drives the legacy WebForms grid); listings and
//! PDFs are fetched with the session cookies. See `docs/declarations.md`.

pub(crate) mod annual;
pub(crate) mod apps;
pub(crate) mod json_portal;
pub(crate) mod legacy;

use chromiumoxide::cdp::browser_protocol::network::Cookie;
use reqwest::cookie::Jar;
use reqwest::Url;
use scraper::{Html, Selector};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

/// Paid-declaration PDFs took ~32 s to generate during research.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Debug, Error)]
pub(crate) enum PortalError {
    /// SAT redirected to its login page: the application session expired.
    #[error("SAT session expired")]
    SessionExpired,
    #[error("request to SAT failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("SAT returned HTTP {0}")]
    Status(u16),
    #[error("SAT returned a non-PDF response ({bytes} bytes): {message}")]
    NotPdf { bytes: usize, message: String },
    #[error("SAT rejected the query: {0}")]
    Rejected(String),
    /// Redirect inside the application (path only; queries can carry tokens).
    #[error("SAT redirected to {0}")]
    Redirected(String),
    #[error("unexpected SAT response: {0}")]
    Unexpected(String),
}

/// HTTP client carrying the browser session cookies of one application.
///
/// Redirects are not followed so an expired session surfaces as
/// [`PortalError::SessionExpired`] instead of a login page.
pub(crate) fn portal_client(
    base_url: &str,
    cookies: &[Cookie],
) -> Result<reqwest::Client, PortalError> {
    let url = Url::parse(base_url).map_err(|error| PortalError::Unexpected(error.to_string()))?;
    let jar = Jar::default();
    for cookie in cookies {
        jar.add_cookie_str(
            &format!("{}={}; Path={}", cookie.name, cookie.value, cookie.path),
            &url,
        );
    }
    Ok(reqwest::Client::builder()
        .cookie_provider(Arc::new(jar))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
        .build()?)
}

/// Maps redirects to SAT's login hosts to `SessionExpired`, other redirects to
/// `Redirected`, and other non-success codes to `Status`.
pub(crate) fn check_status(response: reqwest::Response) -> Result<reqwest::Response, PortalError> {
    let status = response.status();
    if status.is_redirection() {
        let target = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|location| location.to_str().ok())
            .and_then(|location| response.url().join(location).ok());
        let to_login = target
            .as_ref()
            .and_then(Url::host_str)
            .is_some_and(|host| host.starts_with("login"));
        if to_login {
            return Err(PortalError::SessionExpired);
        }
        return Err(PortalError::Redirected(
            target.map_or_else(String::new, |url| url.path().to_owned()),
        ));
    }
    if !status.is_success() {
        return Err(PortalError::Status(status.as_u16()));
    }
    Ok(response)
}

pub(crate) async fn get_html(client: &reqwest::Client, url: Url) -> Result<String, PortalError> {
    Ok(check_status(client.get(url).send().await?)?.text().await?)
}

pub(crate) async fn fetch_pdf(client: &reqwest::Client, url: Url) -> Result<Vec<u8>, PortalError> {
    let bytes = check_status(client.get(url).send().await?)?.bytes().await?;
    if !bytes.starts_with(b"%PDF") {
        return Err(PortalError::NotPdf {
            bytes: bytes.len(),
            message: page_message(&String::from_utf8_lossy(&bytes)),
        });
    }
    Ok(bytes.to_vec())
}

/// Visible text of an error page (scripts excluded), shortened for error messages.
fn page_message(html: &str) -> String {
    let document = Html::parse_document(html);
    let Some(body) = document.select(&selector("body")).next() else {
        return String::new();
    };
    let visible = body.descendants().filter_map(|node| {
        let text = node.value().as_text()?;
        let in_script = node.ancestors().any(|ancestor| {
            ancestor
                .value()
                .as_element()
                .is_some_and(|element| matches!(element.name(), "script" | "style"))
        });
        (!in_script).then_some(&**text)
    });
    normalize_text(visible).chars().take(200).collect()
}

/// SAT shows dates as `dd/mm/yyyy`.
pub(crate) fn parse_sat_date(value: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(value.trim(), "%d/%m/%Y").ok()
}

/// Collapses runs of whitespace and trims.
pub(crate) fn normalize_text<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector is valid")
}

/// Value of the first `input[name=__RequestVerificationToken]` inside `container`.
pub(crate) fn anti_forgery_token(html: &str, container: &str) -> Result<String, PortalError> {
    let document = Html::parse_document(html);
    document
        .select(&selector(&format!(
            "{container} input[name='__RequestVerificationToken']"
        )))
        .find_map(|input| input.value().attr("value"))
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| PortalError::Unexpected("anti-forgery token not found".into()))
}

/// `{base_url}{path}`. Concatenates instead of resolving so a base with a virtual
/// directory (`…/PlaTec`) keeps it for absolute paths like `/Consulta/Buscar`.
pub(crate) fn join(base_url: &str, path: &str) -> Result<Url, PortalError> {
    Url::parse(&format!("{}{path}", base_url.trim_end_matches('/')))
        .map_err(|error| PortalError::Unexpected(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_pdf_errors_carry_the_visible_sat_message_without_scripts() {
        let html = r#"<html><head><title>x</title></head><body>
            <span class="TITULO">Mensaje de Error</span>
            <span>La línea de captura no tiene pagos asociados</span>
            <script>parent.document.getElementById('btnCerrarModal').click();</script>
        </body></html>"#;

        assert_eq!(
            page_message(html),
            "Mensaje de Error La línea de captura no tiene pagos asociados"
        );
    }

    #[test]
    fn anti_forgery_token_is_read_from_the_requested_form_only() {
        let html = r#"<form id="other"><input name="__RequestVerificationToken" value="wrong"></form>
            <form id="__AjaxAntiForgeryForm"><input name="__RequestVerificationToken" type="hidden" value="right"></form>"#;

        assert_eq!(
            anti_forgery_token(html, "#__AjaxAntiForgeryForm").unwrap(),
            "right"
        );
        assert!(matches!(
            anti_forgery_token("<form></form>", "#__AjaxAntiForgeryForm"),
            Err(PortalError::Unexpected(_))
        ));
    }
}
