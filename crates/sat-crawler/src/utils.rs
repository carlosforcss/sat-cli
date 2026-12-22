use crate::config::CrawlerFilters;
use crate::constants::{FILTER_START_YEAR, MX_DATE_FORMAT};
use base64::{engine::general_purpose, Engine as _};
use chromiumoxide::cdp::browser_protocol::network::Cookie;
use chrono::Datelike;
use std::error::Error;
use std::future::Future;
use std::{env, fs};
use tokio::time::{sleep, Duration};
use tracing::info;
use twocaptcha::{TwoCaptcha, TwoCaptchaConfig};

pub async fn do_sleep(duration: u64) {
    sleep(Duration::from_secs(duration)).await;
}

pub fn create_tmp_file(
    image_base64: &str,
) -> Result<tempfile::NamedTempFile, Box<dyn std::error::Error>> {
    let file_content = general_purpose::STANDARD.decode(image_base64)?;
    let tmp_file = tempfile::Builder::new().suffix(".jpg").tempfile()?;
    info!(path = ?tmp_file.path(), "created temporary captcha image");
    fs::write(&tmp_file, file_content)?;
    Ok(tmp_file)
}

pub async fn solve_captcha(image_path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let twocaptcha_api_key = env::var("TWOCAPTCHA_API_KEY").map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "TWOCAPTCHA_API_KEY environment variable is not set",
        )
    })?;
    let solver = TwoCaptcha::new(twocaptcha_api_key, TwoCaptchaConfig::default());
    let result = solver.normal(image_path, None).await?;

    result
        .code
        .ok_or_else(|| "captcha provider returned no solution".into())
}

pub fn set_mx_date_format(date: chrono::NaiveDate) -> String {
    date.format(MX_DATE_FORMAT).to_string()
}

pub fn get_all_date_filters() -> Vec<(String, String)> {
    let mut filters: Vec<(String, String)> = vec![];
    let range_end = chrono::Utc::now().date_naive();
    let range_start = chrono::NaiveDate::from_ymd_opt(FILTER_START_YEAR, 1, 1).unwrap();
    let mut year = range_start.year();
    while year < range_end.year() {
        filters.push((
            set_mx_date_format(chrono::NaiveDate::from_ymd_opt(year, 1, 1).unwrap()),
            set_mx_date_format(chrono::NaiveDate::from_ymd_opt(year, 12, 31).unwrap()),
        ));
        year += 1
    }
    filters.push((
        set_mx_date_format(chrono::NaiveDate::from_ymd_opt(range_end.year(), 1, 1).unwrap()),
        set_mx_date_format(range_end),
    ));
    filters.reverse();
    filters
}

pub fn apply_date_filter(
    ranges: Vec<(String, String)>,
    filters: &CrawlerFilters,
) -> Vec<(chrono::NaiveDate, chrono::NaiveDate)> {
    let parse = |s: &str| chrono::NaiveDate::parse_from_str(s, MX_DATE_FORMAT).ok();

    ranges
        .into_iter()
        .filter_map(|(start_str, end_str)| {
            let range_start = parse(&start_str)?;
            let range_end = parse(&end_str)?;

            let effective_start = filters
                .start_date
                .map(|fs| fs.max(range_start))
                .unwrap_or(range_start);
            let effective_end = filters
                .end_date
                .map(|fe| fe.min(range_end))
                .unwrap_or(range_end);

            (effective_start <= effective_end).then_some((effective_start, effective_end))
        })
        .collect()
}

pub fn build_http_client(cookies: Vec<Cookie>) -> Result<reqwest::Client, Box<dyn Error>> {
    let cookie_header = cookies
        .iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; ");
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::COOKIE,
        reqwest::header::HeaderValue::from_str(&cookie_header)?,
    );
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_static(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        ),
    );
    // SAT portal serves an incomplete certificate chain; the browser handles it
    // via AIA but reqwest cannot resolve the missing intermediate.
    // Rustls on every platform: `rfcampc.siat.sat.gob.mx` prefers a DHE suite with a 1024-bit
    // key, which OpenSSL 3 (the native TLS on Linux) refuses as "dh key too small". Rustls
    // offers no DHE suites, so the server picks ECDHE.
    Ok(reqwest::Client::builder()
        .use_rustls_tls()
        .danger_accept_invalid_certs(true)
        .default_headers(headers)
        .build()?)
}

pub async fn retry<Fut, T, E, F, R>(
    mut operation: F,
    max_retries: u32,
    delay_ms: u64,
    mut on_retry: R,
) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
    R: FnMut(u32, u32, Duration, &E),
{
    let mut retries = 0;
    let delay = Duration::from_millis(delay_ms);
    loop {
        match operation().await {
            Ok(result) => return Ok(result),
            Err(error) if retries < max_retries => {
                retries += 1;
                on_retry(retries + 1, max_retries + 1, delay, &error);
                sleep(delay).await;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Finds `selector` and clicks it, finding it again when the page replaced the element in
/// between (SAT's login pages re-render their buttons while loading, which makes a click on the
/// node found a moment earlier fail with CDP's "Could not find node with given id").
pub(crate) async fn click_when_ready(
    page: &chromiumoxide::Page,
    selector: &str,
) -> Result<(), chromiumoxide::error::CdpError> {
    const ATTEMPTS: u32 = 10;
    let mut attempt = 1;
    loop {
        let clicked = match page.find_element(selector).await {
            Ok(element) => element.click().await.map(|_| ()),
            Err(error) => Err(error),
        };
        match clicked {
            Ok(()) => return Ok(()),
            Err(error) if attempt < ATTEMPTS => {
                tracing::debug!(selector, attempt, %error, "element not clickable yet; finding it again");
                attempt += 1;
                sleep(Duration::from_millis(300)).await;
            }
            Err(error) => return Err(error),
        }
    }
}
