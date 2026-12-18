//! `CrawlerType::DownloadInvoicesByUuid`: fetches exactly the invoices a caller names by
//! Folio Fiscal, using the "Folio Fiscal" filter of the portal's issued
//! (`ConsultaEmisor.aspx`) and received (`ConsultaReceptor.aspx`) consultation pages.
//!
//! The ids of the Folio Fiscal controls could not be checked against the live portal when
//! this was written, so every failure reports what the page really contained (see
//! `missing_controls_message`) and an empty result logs the page's visible text.

use super::download_invoices::{
    download_current_page_invoices, setup_browser_and_login, validate_download,
};
use super::steps::login_portal::dismiss_dialogs;
use crate::config::InvoiceLookup;
use crate::constants::{ISSUED_INVOICES_URL, RECEIVED_INVOICES_URL};
use crate::events::{InvoiceEvent, InvoiceEventHandler};
use crate::observer::{CrawlEvent, CrawlPhase, CrawlProgress, InvoiceDirection, RetryAction};
use crate::{Crawler, CrawlerResponse};
use chromiumoxide::Page;
use serde::Deserialize;
use std::error::Error;
use std::future::Future;
use std::time::Duration;
use tokio::time::{sleep, Instant};

const RADIO_SELECTOR: &str = "#ctl00_MainContent_RdoFolioFiscal";
const UUID_SELECTOR: &str = "#ctl00_MainContent_TxtUUID";
const SEARCH_SELECTOR: &str = "#ctl00_MainContent_BtnBusqueda";
const RESULT_TABLE_SELECTOR: &str = "#ctl00_MainContent_tblResult";
/// UpdatePanel that wraps the search form; only used to find text to log.
const SEARCH_PANEL_SELECTOR: &str = "#ctl00_MainContent_UpnlBusqueda";

const POLL_INTERVAL: Duration = Duration::from_millis(250);
/// How long a freshly opened consultation page gets to show the search form.
const FORM_TIMEOUT: Duration = Duration::from_secs(20);
/// A postback starts on the next timer tick after a click: it counts as absent only when
/// none was seen for this long.
const POSTBACK_SETTLE: Duration = Duration::from_millis(1500);
const POSTBACK_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a search gets to list a row before the lookup counts the page as empty.
const RESULT_TIMEOUT: Duration = Duration::from_secs(20);
/// Length of the page text logged when a search lists nothing.
const DIAGNOSTIC_TEXT_CHARS: usize = 300;

const SESSION_EXPIRED: &str =
    "SAT session expired: the portal shows its sign-in form instead of the invoice search";

/// Pages to search for a lookup, in order. Without a requested direction the received page
/// goes first, the most common case for a taxpayer's pending invoices.
fn directions_to_try(requested: Option<InvoiceDirection>) -> &'static [InvoiceDirection] {
    match requested {
        Some(InvoiceDirection::Issued) => &[InvoiceDirection::Issued],
        Some(InvoiceDirection::Received) => &[InvoiceDirection::Received],
        None => &[InvoiceDirection::Received, InvoiceDirection::Issued],
    }
}

fn direction_url(direction: InvoiceDirection) -> &'static str {
    match direction {
        InvoiceDirection::Issued => ISSUED_INVOICES_URL,
        InvoiceDirection::Received => RECEIVED_INVOICES_URL,
    }
}

fn direction_name(direction: InvoiceDirection) -> &'static str {
    match direction {
        InvoiceDirection::Issued => "issued",
        InvoiceDirection::Received => "received",
    }
}

/// What the page looks like right now; one script reads everything polling needs.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageProbe {
    url: String,
    complete: bool,
    radio: bool,
    field: bool,
    button: bool,
    login_form: bool,
    /// An ASP.NET async postback is in flight (`PageRequestManager`).
    busy: bool,
    /// Invoice rows in the result table: visible rows with all their cells.
    rows: usize,
    /// Server error of the last async postback, recorded by `watch_postback_errors`.
    postback_error: String,
    input_ids: Vec<String>,
}

impl PageProbe {
    /// The portal's sign-in form instead of the search page.
    fn on_login_page(&self) -> bool {
        self.login_form && !self.radio && !self.button
    }
}

fn probe_script() -> String {
    format!(
        r#"(() => {{
  const has = (selector) => document.querySelector(selector) !== null;
  const requests = typeof Sys !== 'undefined' && Sys.WebForms && Sys.WebForms.PageRequestManager
    ? Sys.WebForms.PageRequestManager.getInstance()
    : null;
  const rows = Array.from(document.querySelectorAll('{RESULT_TABLE_SELECTOR} tbody tr')).filter(
    (row) => !/display:\s*none/.test(row.getAttribute('style') || '')
      && row.querySelectorAll(':scope > td').length >= 13
  );
  return {{
    url: location.href,
    complete: document.readyState === 'complete',
    radio: has('{RADIO_SELECTOR}'),
    field: has('{UUID_SELECTOR}'),
    button: has('{SEARCH_SELECTOR}'),
    loginForm: has('input#rfc, input#password, #buttonFiel, #fileCertificate'),
    busy: requests !== null && requests.get_isInAsyncPostBack(),
    rows: rows.length,
    postbackError: window.__satCliPostbackError || '',
    inputIds: Array.from(document.querySelectorAll('input'))
      .map((input) => input.id)
      .filter((id) => id !== ''),
  }};
}})()"#
    )
}

/// Reads the page; fails while it navigates and scripts cannot run.
async fn probe(page: &Page) -> Result<PageProbe, Box<dyn Error>> {
    Ok(page.evaluate(probe_script()).await?.into_value()?)
}

/// The page address without query or fragment, which may carry session data.
fn page_without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

/// Error for a page that lacks a control the search needs. Lists the ids of the `input`
/// elements the page has (never their values), so a changed selector is visible.
fn missing_controls_message(url: &str, missing: &[&str], input_ids: &[String]) -> String {
    let ids = if input_ids.is_empty() {
        "none".to_string()
    } else {
        input_ids.join(", ")
    };
    format!(
        "SAT page {} is missing {}; input element ids on the page: {ids}",
        page_without_query(url),
        missing.join(", ")
    )
}

async fn click(page: &Page, selector: &str) -> Result<(), Box<dyn Error>> {
    // JS click to bypass Bootstrap's absolute-positioned radio hit-test offset, as the
    // date crawls do for `RdoFechas`.
    page.evaluate(format!("document.querySelector('{selector}').click()"))
        .await?;
    Ok(())
}

/// Waits until the freshly opened page shows the radio of the Folio Fiscal filter.
async fn wait_for_search_page(page: &Page) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + FORM_TIMEOUT;
    let last: Result<PageProbe, String> = loop {
        let seen = match probe(page).await {
            Ok(state) if state.complete && state.radio && !state.busy => return Ok(()),
            Ok(state) if state.on_login_page() => return Err(SESSION_EXPIRED.into()),
            Ok(state) => Ok(state),
            Err(error) => Err(error.to_string()),
        };
        if Instant::now() >= deadline {
            break seen;
        }
        sleep(POLL_INTERVAL).await;
    };
    Err(match last {
        Ok(state) if state.radio => format!(
            "SAT page {} did not finish loading within {} s",
            page_without_query(&state.url),
            FORM_TIMEOUT.as_secs()
        ),
        Ok(state) => missing_controls_message(&state.url, &[RADIO_SELECTOR], &state.input_ids),
        Err(error) => format!("could not inspect the SAT page: {error}"),
    }
    .into())
}

/// Waits for the async postback a click may start (choosing the radio swaps the filter
/// panel). Typing before it ends would lose the value.
async fn wait_for_postback(page: &Page) -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    let deadline = started + POSTBACK_TIMEOUT;
    let mut saw_busy = false;
    loop {
        if let Ok(state) = probe(page).await {
            if state.busy {
                saw_busy = true;
            } else if saw_busy || started.elapsed() >= POSTBACK_SETTLE {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "SAT page was still busy {} s after choosing the Folio Fiscal filter",
                POSTBACK_TIMEOUT.as_secs()
            )
            .into());
        }
        sleep(POLL_INTERVAL).await;
    }
}

async fn type_uuid(page: &Page, uuid: &str) -> Result<(), Box<dyn Error>> {
    let quoted = serde_json::to_string(uuid)?;
    let typed: String = page
        .evaluate(format!(
            "(() => {{ const field = document.querySelector('{UUID_SELECTOR}'); \
             field.focus(); field.value = {quoted}; return field.value; }})()"
        ))
        .await?
        .into_value()?;
    if typed != uuid {
        return Err(format!(
            "{UUID_SELECTOR} did not keep the folio fiscal (it holds {} characters instead of {})",
            typed.chars().count(),
            uuid.chars().count()
        )
        .into());
    }
    Ok(())
}

/// Records server errors of the next async postback in `window.__satCliPostbackError`
/// (and handles them, which silences the portal's alert), so that an error answer is not
/// mistaken for a search without results. Without ASP.NET AJAX there is nothing to watch.
async fn watch_postback_errors(page: &Page) -> Result<(), Box<dyn Error>> {
    page.evaluate(
        r#"(() => {
  if (typeof Sys === 'undefined' || !Sys.WebForms || !Sys.WebForms.PageRequestManager) return;
  window.__satCliPostbackError = '';
  Sys.WebForms.PageRequestManager.getInstance().add_endRequest((sender, args) => {
    const error = args.get_error();
    if (error) {
      window.__satCliPostbackError = (error.name + ': ' + error.message).slice(0, 200);
      args.set_errorHandled(true);
    }
  });
})()"#,
    )
    .await?;
    Ok(())
}

/// Polls the result table after a search and returns how many invoice rows it lists. An
/// empty result is not an error: it is `0`, once the postback ended without rows or
/// `RESULT_TIMEOUT` passed.
async fn wait_for_results(page: &Page) -> Result<usize, Box<dyn Error>> {
    let deadline = Instant::now() + RESULT_TIMEOUT;
    let mut saw_busy = false;
    let mut idle_without_rows = 0;
    loop {
        sleep(POLL_INTERVAL).await;
        if let Ok(state) = probe(page).await {
            if state.on_login_page() {
                return Err(SESSION_EXPIRED.into());
            }
            if !state.postback_error.is_empty() {
                return Err(format!(
                    "SAT answered the search with an error: {}",
                    state.postback_error
                )
                .into());
            }
            if state.busy {
                saw_busy = true;
                idle_without_rows = 0;
            } else if state.rows > 0 {
                return Ok(state.rows);
            } else if saw_busy {
                // The postback we saw is over and the table is still empty. Two idle polls
                // in a row guard against reading the page between its updates.
                idle_without_rows += 1;
                if idle_without_rows >= 2 {
                    return Ok(0);
                }
            }
        }
        if Instant::now() >= deadline {
            tracing::warn!(
                timeout_secs = RESULT_TIMEOUT.as_secs(),
                "no invoice row appeared before the timeout"
            );
            return Ok(0);
        }
    }
}

#[derive(Debug, Deserialize)]
struct ResultText {
    table: bool,
    text: String,
}

/// Logs what the page shows when a search listed nothing: a changed selector or a portal
/// message then shows in the logs instead of looking like a missing invoice.
async fn warn_empty_result(page: &Page, direction: InvoiceDirection, uuid: &str) {
    let script = format!(
        r#"(() => {{
  const clean = (text) => (text || '').replace(/\s+/g, ' ').trim();
  const table = document.querySelector('{RESULT_TABLE_SELECTOR}');
  if (table) {{
    return {{ table: true, text: clean(table.parentElement.innerText).slice(0, {DIAGNOSTIC_TEXT_CHARS}) }};
  }}
  const panel = document.querySelector('{SEARCH_PANEL_SELECTOR}');
  const area = panel && panel.parentElement ? panel.parentElement : document.body;
  return {{ table: false, text: clean(area.innerText).slice(-{DIAGNOSTIC_TEXT_CHARS}) }};
}})()"#
    );
    let shown = match page.evaluate(script).await {
        Ok(value) => value.into_value::<ResultText>().ok(),
        Err(_) => None,
    };
    match shown {
        Some(ResultText { table, text }) => tracing::warn!(
            direction = direction_name(direction),
            %uuid,
            result_table_present = table,
            visible_text = %text,
            "SAT listed no invoice rows for the folio fiscal; if the invoice exists, the page may have changed"
        ),
        None => tracing::warn!(
            direction = direction_name(direction),
            %uuid,
            "SAT listed no invoice rows for the folio fiscal and the page text could not be read"
        ),
    }
}

/// Opens the consultation page of `direction`, searches `uuid` with the Folio Fiscal filter
/// and returns how many invoice rows the result lists.
async fn search_by_uuid(
    page: &Page,
    direction: InvoiceDirection,
    uuid: &str,
) -> Result<usize, Box<dyn Error>> {
    tracing::info!(
        %uuid,
        direction = direction_name(direction),
        "searching invoice by folio fiscal"
    );
    page.goto(direction_url(direction)).await?;
    page.wait_for_navigation().await?;
    wait_for_search_page(page).await?;

    click(page, RADIO_SELECTOR).await?;
    wait_for_postback(page).await?;

    let state = probe(page).await?;
    if state.on_login_page() {
        return Err(SESSION_EXPIRED.into());
    }
    let mut missing = Vec::new();
    if !state.field {
        missing.push(UUID_SELECTOR);
    }
    if !state.button {
        missing.push(SEARCH_SELECTOR);
    }
    if !missing.is_empty() {
        return Err(missing_controls_message(&state.url, &missing, &state.input_ids).into());
    }

    type_uuid(page, uuid).await?;
    watch_postback_errors(page).await?;
    click(page, SEARCH_SELECTOR).await?;
    let rows = wait_for_results(page).await?;
    if rows == 0 {
        warn_empty_result(page, direction, uuid).await;
    }
    Ok(rows)
}

/// Searches one page for `uuid` and processes the matching row. `true` when the page
/// listed the invoice.
async fn search_direction(
    crawler: &Crawler,
    page: &Page,
    direction: InvoiceDirection,
    uuid: &str,
) -> Result<bool, Box<dyn Error>> {
    let (phase, search_action, page_action) = match direction {
        InvoiceDirection::Issued => (
            CrawlPhase::QueryingIssuedInvoices,
            RetryAction::FilterIssuedInvoices,
            RetryAction::DownloadIssuedInvoicePage,
        ),
        InvoiceDirection::Received => (
            CrawlPhase::QueryingReceivedInvoices,
            RetryAction::FilterReceivedInvoices,
            RetryAction::DownloadReceivedInvoicePage,
        ),
    };
    crawler.emit(|| CrawlEvent::PhaseChanged { phase });

    let rows = crawler
        .retry(
            search_action,
            || search_by_uuid(page, direction, uuid),
            3,
            500,
        )
        .await?;
    if rows == 0 {
        return Ok(false);
    }
    let processed = crawler
        .retry(
            page_action,
            || download_current_page_invoices(crawler, page, Some(uuid)),
            3,
            500,
        )
        .await?;
    if processed == 0 {
        tracing::warn!(
            %uuid,
            direction = direction_name(direction),
            rows,
            "SAT listed rows but none of them is the requested folio fiscal"
        );
    }
    Ok(processed > 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LookupOutcome {
    /// A page listed the invoice (whether or not the handler wanted its files).
    Found,
    /// Every page tried answered and none listed the invoice.
    NotFound,
    /// A page could not be searched, and no page listed the invoice.
    Failed(String),
}

/// Tries the pages of one lookup in order and stops at the first that lists the invoice.
async fn find_invoice(crawler: &Crawler, page: &Page, lookup: &InvoiceLookup) -> LookupOutcome {
    let mut first_error = None;
    for &direction in directions_to_try(lookup.direction) {
        match search_direction(crawler, page, direction, &lookup.uuid).await {
            Ok(true) => return LookupOutcome::Found,
            Ok(false) => {}
            Err(error) => {
                tracing::error!(
                    uuid = %lookup.uuid,
                    direction = direction_name(direction),
                    %error,
                    "invoice lookup failed"
                );
                first_error.get_or_insert_with(|| {
                    format!(
                        "{} ({} page): {error}",
                        lookup.uuid,
                        direction_name(direction)
                    )
                });
            }
        }
    }
    match first_error {
        Some(error) => LookupOutcome::Failed(error),
        None => LookupOutcome::NotFound,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct LookupTally {
    requested: usize,
    found: usize,
    not_found: usize,
    failed: usize,
    not_attempted: usize,
    first_failure: Option<String>,
}

impl LookupTally {
    fn message(&self) -> String {
        let mut message = format!(
            "Invoice lookups: {} requested, {} found, {} not found, {} failed, {} skipped (not attempted)",
            self.requested, self.found, self.not_found, self.failed, self.not_attempted
        );
        if self.not_attempted > 0 {
            message.push_str("; stopped early: the event handler asked to stop");
        }
        if let Some(failure) = &self.first_failure {
            message.push_str("; first failure: ");
            message.push_str(failure);
        }
        message
    }

    /// The crawl's result. A run where every attempted lookup failed, which a changed
    /// portal page or a dead session produces, is an error rather than a quiet success.
    fn into_response(self) -> Result<CrawlerResponse, String> {
        if self.failed > 0 && self.found + self.not_found == 0 {
            return Err(format!(
                "every attempted invoice lookup failed. {}",
                self.message()
            ));
        }
        Ok(CrawlerResponse {
            message: self.message(),
        })
    }
}

/// Runs the lookups in order. Before each one the handler may end the crawl through
/// `keep_going`; the rest are then counted as not attempted. A lookup nobody found gets
/// its `NotFound` event here.
async fn run_lookups<F, Fut>(
    crawler: &Crawler,
    handler: &dyn InvoiceEventHandler,
    lookups: &[InvoiceLookup],
    mut find: F,
) -> LookupTally
where
    F: FnMut(InvoiceLookup) -> Fut,
    Fut: Future<Output = LookupOutcome>,
{
    let total = lookups.len();
    let mut tally = LookupTally {
        requested: total,
        ..Default::default()
    };
    for (index, lookup) in lookups.iter().enumerate() {
        if !handler.keep_going().await {
            tally.not_attempted = total - index;
            tracing::info!(
                not_attempted = tally.not_attempted,
                "the event handler asked to stop; ending the invoice lookups"
            );
            break;
        }
        crawler.emit(|| CrawlEvent::Progress {
            progress: CrawlProgress::LookupStarted {
                current: index as u64 + 1,
                total: total as u64,
                uuid: lookup.uuid.clone(),
                direction: lookup.direction,
            },
        });
        match find(lookup.clone()).await {
            LookupOutcome::Found => tally.found += 1,
            LookupOutcome::NotFound => {
                tally.not_found += 1;
                tracing::info!(uuid = %lookup.uuid, "invoice not found on the SAT portal");
                handler
                    .on_invoice_event(InvoiceEvent::NotFound {
                        uuid: lookup.uuid.clone(),
                        direction: lookup.direction,
                    })
                    .await;
            }
            LookupOutcome::Failed(error) => {
                tally.failed += 1;
                tally.first_failure.get_or_insert(error);
            }
        }
    }
    tally
}

pub async fn run_download_invoices_by_uuid_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    tracing::info!("Starting download invoices by UUID crawler");
    let lookups = crawler.normalized_lookups()?;
    let handler = crawler
        .event_handler
        .as_deref()
        .ok_or("invoice lookups require an InvoiceEventHandler")?;
    let (browser, page, http_client) = setup_browser_and_login(crawler).await?;
    let result = look_up(crawler, handler, &lookups, &page, &http_client).await;
    browser.close().await;
    result
}

async fn look_up(
    crawler: &Crawler,
    handler: &dyn InvoiceEventHandler,
    lookups: &[InvoiceLookup],
    page: &Page,
    http_client: &reqwest::Client,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    // A SAT alert would block the page; dismissing it also logs its text.
    dismiss_dialogs(page).await?;
    if let Err(error) = validate_download(http_client).await {
        tracing::error!(%error, "invoice download validation failed");
    }

    let tally = run_lookups(crawler, handler, lookups, move |lookup| async move {
        find_invoice(crawler, page, &lookup).await
    })
    .await;
    tracing::info!(
        requested = tally.requested,
        found = tally.found,
        not_found = tally.not_found,
        failed = tally.failed,
        not_attempted = tally.not_attempted,
        "invoice lookups finished"
    );
    Ok(tally.into_response()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CrawlerConfig, CrawlerType};
    use async_trait::async_trait;
    use parking_lot::Mutex;
    use std::future::ready;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const FIRST: &str = "11111111-1111-4111-8111-111111111111";
    const SECOND: &str = "22222222-2222-4222-8222-222222222222";
    const THIRD: &str = "33333333-3333-4333-8333-333333333333";

    fn lookup(uuid: &str, direction: Option<InvoiceDirection>) -> InvoiceLookup {
        InvoiceLookup {
            uuid: uuid.to_string(),
            direction,
        }
    }

    /// Records every invoice event and lets `keep_going` pass `allowed` times.
    struct FakeHandler {
        allowed: usize,
        asked: AtomicUsize,
        events: Mutex<Vec<InvoiceEvent>>,
    }

    impl FakeHandler {
        fn new(allowed: usize) -> Self {
            Self {
                allowed,
                asked: AtomicUsize::new(0),
                events: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl InvoiceEventHandler for FakeHandler {
        async fn keep_going(&self) -> bool {
            self.asked.fetch_add(1, Ordering::SeqCst) < self.allowed
        }

        async fn on_invoice_event(&self, event: InvoiceEvent) {
            self.events.lock().push(event);
        }
    }

    fn crawler_with_events() -> (Crawler, Arc<Mutex<Vec<CrawlEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let crawler = Crawler::new(
            CrawlerType::DownloadInvoicesByUuid,
            CrawlerConfig::default(),
        )
        .with_observer(move |event: CrawlEvent| sink.lock().push(event));
        (crawler, events)
    }

    #[test]
    fn pages_follow_the_requested_direction_or_try_received_then_issued() {
        assert_eq!(
            directions_to_try(Some(InvoiceDirection::Issued)),
            [InvoiceDirection::Issued]
        );
        assert_eq!(
            directions_to_try(Some(InvoiceDirection::Received)),
            [InvoiceDirection::Received]
        );
        assert_eq!(
            directions_to_try(None),
            [InvoiceDirection::Received, InvoiceDirection::Issued]
        );
        assert!(direction_url(InvoiceDirection::Issued).ends_with("/ConsultaEmisor.aspx"));
        assert!(direction_url(InvoiceDirection::Received).ends_with("/ConsultaReceptor.aspx"));
    }

    #[test]
    fn missing_controls_error_lists_input_ids_and_drops_the_query() {
        let ids = vec!["rfc".to_string(), "ctl00_MainContent_TxtOtro".to_string()];

        let message = missing_controls_message(
            "https://portalcfdi.example.test/ConsultaEmisor.aspx?token=secret#top",
            &[RADIO_SELECTOR, UUID_SELECTOR],
            &ids,
        );

        assert_eq!(
            message,
            "SAT page https://portalcfdi.example.test/ConsultaEmisor.aspx is missing \
             #ctl00_MainContent_RdoFolioFiscal, #ctl00_MainContent_TxtUUID; \
             input element ids on the page: rfc, ctl00_MainContent_TxtOtro"
        );
        assert!(!message.contains("secret"));
        assert!(
            missing_controls_message("https://x.test/", &[RADIO_SELECTOR], &[])
                .ends_with("input element ids on the page: none")
        );
    }

    #[test]
    fn probe_reads_the_script_result_and_spots_the_sign_in_page() {
        let json = r#"{"url":"https://portalcfdi.example.test/","complete":true,"radio":false,
            "field":false,"button":false,"loginForm":true,"busy":false,"rows":0,
            "postbackError":"","inputIds":["rfc","password"]}"#;
        let login: PageProbe = serde_json::from_str(json).unwrap();
        assert!(login.on_login_page());
        assert_eq!(login.input_ids, ["rfc", "password"]);

        let search = PageProbe {
            radio: true,
            button: true,
            ..login
        };
        assert!(!search.on_login_page());
    }

    #[test]
    fn summary_counts_every_lookup_and_flags_an_early_stop() {
        let tally = LookupTally {
            requested: 6,
            found: 3,
            not_found: 1,
            failed: 1,
            not_attempted: 1,
            first_failure: Some(format!("{FIRST} (received page): session expired")),
        };

        assert_eq!(
            tally.into_response().unwrap().message,
            format!(
                "Invoice lookups: 6 requested, 3 found, 1 not found, 1 failed, \
                 1 skipped (not attempted); stopped early: the event handler asked to stop; \
                 first failure: {FIRST} (received page): session expired"
            )
        );
        assert_eq!(
            LookupTally {
                requested: 2,
                found: 1,
                not_found: 1,
                ..Default::default()
            }
            .message(),
            "Invoice lookups: 2 requested, 1 found, 1 not found, 0 failed, 0 skipped (not attempted)"
        );
    }

    #[test]
    fn a_run_where_every_attempted_lookup_failed_is_an_error() {
        let all_failed = LookupTally {
            requested: 3,
            failed: 2,
            not_attempted: 1,
            first_failure: Some("boom".to_string()),
            ..Default::default()
        };
        let error = all_failed.into_response().unwrap_err();
        assert!(error.starts_with("every attempted invoice lookup failed."));
        assert!(error.contains("2 failed") && error.contains("boom"));

        let some_failed = LookupTally {
            requested: 2,
            not_found: 1,
            failed: 1,
            ..Default::default()
        };
        assert!(some_failed.into_response().is_ok());

        let none_attempted = LookupTally {
            requested: 2,
            not_attempted: 2,
            ..Default::default()
        };
        assert!(none_attempted.into_response().is_ok());
    }

    #[tokio::test]
    async fn lookups_run_in_order_and_only_missing_ones_emit_not_found() {
        let (crawler, crawl_events) = crawler_with_events();
        let handler = FakeHandler::new(usize::MAX);
        let lookups = [
            lookup(FIRST, None),
            lookup(SECOND, Some(InvoiceDirection::Issued)),
            lookup(THIRD, Some(InvoiceDirection::Received)),
        ];
        let mut outcomes = [
            LookupOutcome::Found,
            LookupOutcome::NotFound,
            LookupOutcome::Failed("boom".to_string()),
        ]
        .into_iter();
        let mut searched = Vec::new();

        let tally = run_lookups(&crawler, &handler, &lookups, |lookup| {
            searched.push(lookup.uuid);
            ready(outcomes.next().unwrap())
        })
        .await;

        assert_eq!(searched, [FIRST, SECOND, THIRD]);
        assert_eq!(
            tally,
            LookupTally {
                requested: 3,
                found: 1,
                not_found: 1,
                failed: 1,
                not_attempted: 0,
                first_failure: Some("boom".to_string()),
            }
        );
        let events = handler.events.lock();
        assert!(matches!(
            events.as_slice(),
            [InvoiceEvent::NotFound { uuid, direction: Some(InvoiceDirection::Issued) }]
                if uuid == SECOND
        ));
        let started: Vec<_> = crawl_events
            .lock()
            .iter()
            .filter_map(|event| match event {
                CrawlEvent::Progress {
                    progress:
                        CrawlProgress::LookupStarted {
                            current,
                            total,
                            uuid,
                            direction,
                        },
                } => Some((*current, *total, uuid.clone(), *direction)),
                _ => None,
            })
            .collect();
        assert_eq!(
            started,
            [
                (1, 3, FIRST.to_string(), None),
                (2, 3, SECOND.to_string(), Some(InvoiceDirection::Issued)),
                (3, 3, THIRD.to_string(), Some(InvoiceDirection::Received)),
            ]
        );
    }

    #[tokio::test]
    async fn keep_going_false_ends_the_crawl_and_counts_the_rest_as_not_attempted() {
        let (crawler, crawl_events) = crawler_with_events();
        let handler = FakeHandler::new(2);
        let lookups = [
            lookup(FIRST, None),
            lookup(SECOND, None),
            lookup(THIRD, None),
            lookup("44444444-4444-4444-8444-444444444444", None),
            lookup("55555555-5555-4555-8555-555555555555", None),
        ];
        let mut searched = Vec::new();

        let tally = run_lookups(&crawler, &handler, &lookups, |lookup| {
            searched.push(lookup.uuid);
            ready(LookupOutcome::Found)
        })
        .await;

        assert_eq!(searched, [FIRST, SECOND]);
        assert_eq!(handler.asked.load(Ordering::SeqCst), 3);
        assert_eq!((tally.found, tally.not_attempted), (2, 3));
        let message = tally.into_response().unwrap().message;
        assert!(message.starts_with(
            "Invoice lookups: 5 requested, 2 found, 0 not found, 0 failed, 3 skipped (not attempted)"
        ));
        // A lookup that does not run is not announced.
        let announced = crawl_events
            .lock()
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    CrawlEvent::Progress {
                        progress: CrawlProgress::LookupStarted { .. }
                    }
                )
            })
            .count();
        assert_eq!(announced, 2);
    }

    #[tokio::test]
    async fn a_handler_that_stops_at_once_attempts_nothing_and_still_succeeds() {
        let (crawler, _) = crawler_with_events();
        let handler = FakeHandler::new(0);
        let lookups = [lookup(FIRST, None), lookup(SECOND, None)];

        let tally = run_lookups(&crawler, &handler, &lookups, |_| {
            ready(LookupOutcome::Found)
        })
        .await;

        assert_eq!((tally.found, tally.not_attempted), (0, 2));
        assert!(tally
            .into_response()
            .unwrap()
            .message
            .contains("2 skipped (not attempted)"));
        assert!(handler.events.lock().is_empty());
    }
}
