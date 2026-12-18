use crate::crawls::steps::login_portal::{
    current_host, dismiss_dialogs, element_exists, ensure_session, navigate,
};
use crate::declarations::apps::{applications, Application};
use crate::declarations::json_portal::JsonApp;
use crate::declarations::{
    annual, fetch_pdf, get_html, json_portal, legacy, portal_client, PortalError,
};
use crate::events::{
    Declaration, DeclarationDocument, DeclarationEvent, DeclarationSource, Obligation,
    SharedDeclarationEventHandler,
};
use crate::observer::{CrawlEvent, CrawlPhase, CrawlProgress, RetryAction};
use crate::{Crawler, CrawlerResponse};
use chromiumoxide::cdp::browser_protocol::network::GetCookiesParams;
use chromiumoxide::{Browser, Page};
use chrono::Datelike;
use reqwest::Url;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::time::Duration;
use tokio::time::{sleep, Instant};

/// Attempts per (source, document, year); a session expiry re-authenticates first.
const MAX_ATTEMPTS: u32 = 3;
const RETRY_DELAY: Duration = Duration::from_secs(3);
const LEGACY_SEARCH_TIMEOUT: Duration = Duration::from_secs(90);
const LEGACY_PDF_TIMEOUT: Duration = Duration::from_secs(90);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const SESSION_PROBES: u32 = 5;
const SESSION_PROBE_DELAY: Duration = Duration::from_secs(2);

type DocumentKey = (DeclarationSource, DeclarationDocument, u64, Option<u8>);

pub async fn run_download_declarations_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    let handler = crawler
        .declaration_event_handler
        .clone()
        .ok_or("declaration downloads require a DeclarationEventHandler")?;
    let filters = &crawler.declaration_filters;
    let (start_year, end_year) = filters.year_range(chrono::Local::now().year());

    let browser = crawler.build_browser().await?;
    let result = download_declarations(crawler, &browser, handler, start_year, end_year).await;
    browser.close().await;
    result
}

async fn download_declarations(
    crawler: &Crawler,
    browser: &Browser,
    handler: SharedDeclarationEventHandler,
    start_year: i32,
    end_year: i32,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    let filters = &crawler.declaration_filters;
    let page = browser.new_page("about:blank").await?;
    dismiss_dialogs(&page).await?;

    let mut run = DeclarationRun {
        crawler,
        page,
        handler,
        documents: unique(&filters.documents),
        delivered: HashSet::new(),
        obligations: HashMap::new(),
        tally: Tally::default(),
    };
    for kind in unique(&filters.kinds) {
        for &app in applications(kind) {
            run.crawl_application(app, start_year, end_year).await?;
        }
    }

    Ok(run.tally.response(start_year, end_year)?)
}

/// One (application, document, fiscal year) query SAT refused on every attempt.
#[derive(Debug)]
struct RejectedQuery {
    source: DeclarationSource,
    document: DeclarationDocument,
    fiscal_year: i32,
    /// SAT's answer, e.g. `ErrorConsulta`.
    message: String,
}

/// What a run did: its message and whether it failed.
#[derive(Debug, Default)]
struct Tally {
    downloaded: usize,
    skipped: usize,
    failed: usize,
    /// SAT returned at least one listing.
    answered: bool,
    /// Skipped queries; a run where SAT refused every query fails.
    rejected: Vec<RejectedQuery>,
}

impl Tally {
    fn response(&self, start_year: i32, end_year: i32) -> Result<CrawlerResponse, String> {
        let rejected = self
            .rejected
            .iter()
            .map(|query| {
                format!(
                    "{:?} {:?} {} ({})",
                    query.source, query.document, query.fiscal_year, query.message
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        if !self.answered && !self.rejected.is_empty() {
            return Err(format!("SAT rejected every declaration query: {rejected}"));
        }
        let mut message = format!(
            "Declarations for fiscal years {start_year}-{end_year}: {} PDFs delivered, {} skipped, {} failed",
            self.downloaded, self.skipped, self.failed
        );
        if !self.rejected.is_empty() {
            message.push_str(&format!(
                "; {} queries rejected by SAT and skipped: {rejected}",
                self.rejected.len()
            ));
        }
        Ok(CrawlerResponse { message })
    }
}

fn unique<T: Copy + PartialEq>(items: &[T]) -> Vec<T> {
    let mut seen = Vec::with_capacity(items.len());
    for item in items {
        if !seen.contains(item) {
            seen.push(*item);
        }
    }
    seen
}

fn key(declaration: &Declaration) -> DocumentKey {
    (
        declaration.source,
        declaration.document,
        declaration.operation_number,
        declaration.part,
    )
}

struct DeclarationRun<'a> {
    crawler: &'a Crawler,
    page: Page,
    handler: SharedDeclarationEventHandler,
    documents: Vec<DeclarationDocument>,
    /// Documents already handed to the handler, so a retried year never repeats them.
    delivered: HashSet<DocumentKey>,
    /// Obligations per operation number, fetched once per (application, fiscal year).
    obligations: HashMap<(DeclarationSource, i32), HashMap<u64, Vec<Obligation>>>,
    tally: Tally,
}

impl DeclarationRun<'_> {
    async fn crawl_application(
        &mut self,
        app: Application,
        start_year: i32,
        end_year: i32,
    ) -> Result<(), Box<dyn Error>> {
        let source = app.source();
        let start_year = start_year.max(app.first_year());
        if start_year > end_year {
            return Ok(());
        }
        self.crawler.emit(|| CrawlEvent::PhaseChanged {
            phase: CrawlPhase::QueryingDeclarations { source },
        });
        let mut client = self.connect(app).await?;
        for document in self.documents.clone() {
            for year in (start_year..=end_year).rev() {
                let mut attempt = 1;
                loop {
                    let result = match app {
                        Application::Json(json) => {
                            self.json_year(&client, json, document, year).await
                        }
                        Application::Annual => self.annual_year(&client, document, year).await,
                        Application::LegacyProvisional => self.legacy_year(document, year).await,
                    };
                    match result {
                        Ok(()) => break,
                        Err(error) if attempt < MAX_ATTEMPTS => {
                            tracing::warn!(?source, ?document, year, %error, "declaration query failed");
                            attempt += 1;
                            self.crawler.emit(|| CrawlEvent::RetryScheduled {
                                action: RetryAction::QueryDeclarations,
                                attempt,
                                max_attempts: MAX_ATTEMPTS,
                                delay: RETRY_DELAY,
                            });
                            sleep(RETRY_DELAY).await;
                            if matches!(
                                error,
                                PortalError::SessionExpired | PortalError::Redirected(_)
                            ) {
                                client = self.connect(app).await?;
                            }
                        }
                        Err(PortalError::Rejected(message)) => {
                            self.rejected(source, document, year, message);
                            break;
                        }
                        Err(error) => {
                            return Err(format!(
                                "{source:?} {document:?} for fiscal year {year}: {error}"
                            )
                            .into())
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Signs in to the application and returns an HTTP client with its cookies.
    ///
    /// Right after the IdP redirect the WS-Fed `FedAuth` cookies may not be in the
    /// browser yet, so the client is probed against an authenticated page; while it is
    /// rejected the application is reopened in the browser and cookies are read again.
    async fn connect(&self, app: Application) -> Result<reqwest::Client, Box<dyn Error>> {
        let source = app.source();
        let entry = app.entry_url();
        let probe = app.probe_url()?;
        for attempt in 1..=SESSION_PROBES {
            ensure_session(&self.page, self.crawler, &entry).await?;
            // Cookies for the application URL, independent of what the page shows.
            let cookies = self
                .page
                .execute(GetCookiesParams::builder().url(entry.clone()).build())
                .await?
                .result
                .cookies;
            let client = portal_client(&entry, &cookies)?;
            match get_html(&client, probe.clone()).await {
                Ok(_) => return Ok(client),
                Err(error @ (PortalError::SessionExpired | PortalError::Redirected(_))) => {
                    tracing::debug!(
                        ?source,
                        attempt,
                        cookies = ?cookies.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
                        %error,
                        "session cookies not accepted yet"
                    );
                    sleep(SESSION_PROBE_DELAY).await;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(format!("{source:?}: SAT did not accept the browser session cookies").into())
    }

    /// Records a query SAT refused on every attempt; the run goes on without it.
    fn rejected(
        &mut self,
        source: DeclarationSource,
        document: DeclarationDocument,
        fiscal_year: i32,
        message: String,
    ) {
        tracing::warn!(
            ?source,
            ?document,
            fiscal_year,
            message,
            "SAT rejected the declaration query; skipped"
        );
        self.crawler.emit(|| CrawlEvent::Progress {
            progress: CrawlProgress::DeclarationsQueryRejected {
                source,
                document,
                fiscal_year,
                message: message.clone(),
            },
        });
        self.tally.rejected.push(RejectedQuery {
            source,
            document,
            fiscal_year,
            message,
        });
    }

    /// SAT answered one listing.
    fn found(
        &mut self,
        source: DeclarationSource,
        document: DeclarationDocument,
        year: i32,
        count: usize,
    ) {
        self.tally.answered = true;
        self.crawler.emit(|| CrawlEvent::Progress {
            progress: CrawlProgress::DeclarationsFound {
                source,
                document,
                fiscal_year: year,
                count,
            },
        });
    }

    async fn json_year(
        &mut self,
        client: &reqwest::Client,
        app: &JsonApp,
        document: DeclarationDocument,
        year: i32,
    ) -> Result<(), PortalError> {
        let Some(consult) = app.consult_url(document)? else {
            return Ok(());
        };
        let html = get_html(client, consult).await?;
        let token = json_portal::page_token(&html)?;
        let concepts = if app.concepts {
            json_portal::concepts(&html)?
                .into_iter()
                .map(Some)
                .collect()
        } else {
            vec![None]
        };

        let mut listings = Vec::new();
        for concept in &concepts {
            let rows = app
                .search(
                    client,
                    &token,
                    json_portal::document_code(document),
                    year,
                    concept.as_ref(),
                    &[],
                )
                .await?;
            for row in &rows {
                listings.push(app.listing(document, year, row, concept.as_ref())?);
            }
        }
        if app.obligations && !listings.is_empty() {
            let by_operation = match self.obligations.entry((app.source, year)) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(app.obligations(client, &token, year).await?),
            };
            for (declaration, _) in &mut listings {
                declaration.obligations = by_operation
                    .get(&declaration.operation_number)
                    .cloned()
                    .unwrap_or_default();
            }
        }
        self.found(app.source, document, year, listings.len());
        for (declaration, url) in listings {
            if self.should_download(&declaration).await {
                self.download(client, declaration, url).await?;
            }
        }
        Ok(())
    }

    async fn annual_year(
        &mut self,
        client: &reqwest::Client,
        document: DeclarationDocument,
        year: i32,
    ) -> Result<(), PortalError> {
        let html = get_html(client, annual::consult_url(document)?).await?;
        let form = annual::search_form(&html)?;
        let listings = annual::search(client, &form, document, year).await?;
        self.found(DeclarationSource::Annual, document, year, listings.len());
        for (declaration, url) in listings {
            if self.should_download(&declaration).await {
                self.download(client, declaration, url).await?;
            }
        }
        Ok(())
    }

    async fn legacy_year(
        &mut self,
        document: DeclarationDocument,
        year: i32,
    ) -> Result<(), PortalError> {
        let page_url = legacy::page_url(document)?;
        self.open_legacy_page(&page_url).await?;

        let offered: bool = self
            .evaluate(&format!(
                "(() => {{ const s = document.getElementById('{}'); \
                   if (!s || ![...s.options].some(o => o.value === '{year}')) return false; \
                   s.value = '{year}'; \
                   document.getElementById('{}').click(); return true; }})()",
                legacy::YEAR_SELECT_ID,
                legacy::SEARCH_BUTTON_ID,
            ))
            .await?;
        if !offered {
            self.found(DeclarationSource::LegacyProvisional, document, year, 0);
            return Ok(());
        }

        let rows = self.wait_for_legacy_results(document, year).await?;
        self.found(
            DeclarationSource::LegacyProvisional,
            document,
            year,
            rows.len(),
        );
        for row in rows {
            if !self.should_download(&row.declaration).await {
                continue;
            }
            match self.legacy_pdf_url(&row.link_id).await {
                Ok(url) => {
                    let client = self.browser_client(&url).await?;
                    self.download(&client, row.declaration, url).await?
                }
                Err(PortalError::SessionExpired) => {
                    self.delivered.remove(&key(&row.declaration));
                    return Err(PortalError::SessionExpired);
                }
                Err(error) => self.fail(row.declaration, error).await,
            }
        }
        Ok(())
    }

    /// Client carrying the browser's current cookies for `url`. `Pdf.aspx` tokens live
    /// in the browser's ASP.NET session, which the connect-time client does not share.
    async fn browser_client(&self, url: &Url) -> Result<reqwest::Client, PortalError> {
        let cookies = self
            .page
            .execute(GetCookiesParams::builder().url(url.as_str()).build())
            .await
            .map_err(|error| PortalError::Unexpected(error.to_string()))?
            .result
            .cookies;
        portal_client(&Application::LegacyProvisional.entry_url(), &cookies)
    }

    /// Opens a legacy consult page and waits for its search button. Dismissing the
    /// RIF prompt can redirect to `ConfigDeclaracion.aspx`, so the path is re-checked.
    async fn open_legacy_page(&self, page_url: &Url) -> Result<(), PortalError> {
        for _ in 0..3 {
            navigate(&self.page, page_url.as_str())
                .await
                .map_err(|error| PortalError::Unexpected(error.to_string()))?;
            let deadline = Instant::now() + LEGACY_SEARCH_TIMEOUT;
            while Instant::now() < deadline {
                self.ensure_not_on_login().await?;
                let on_page = self
                    .page
                    .url()
                    .await
                    .ok()
                    .flatten()
                    .and_then(|url| Url::parse(&url).ok())
                    .is_some_and(|url| url.path() == page_url.path());
                if !on_page {
                    break;
                }
                if element_exists(&self.page, legacy::SEARCH_BUTTON_ID).await {
                    return Ok(());
                }
                sleep(POLL_INTERVAL).await;
            }
            sleep(POLL_INTERVAL).await;
        }
        Err(PortalError::Unexpected(format!(
            "legacy consult page {} did not load",
            page_url.path()
        )))
    }

    async fn wait_for_legacy_results(
        &self,
        document: DeclarationDocument,
        year: i32,
    ) -> Result<Vec<legacy::Row>, PortalError> {
        let deadline = Instant::now() + LEGACY_SEARCH_TIMEOUT;
        while Instant::now() < deadline {
            sleep(POLL_INTERVAL).await;
            self.ensure_not_on_login().await?;
            let Ok(html) = self.page.content().await else {
                continue;
            };
            match legacy::parse_search_state(&html, document, year) {
                legacy::SearchState::Pending => {}
                legacy::SearchState::Empty => return Ok(Vec::new()),
                legacy::SearchState::Rows(rows) => return Ok(rows),
            }
        }
        Err(PortalError::Unexpected(
            "legacy search returned neither results nor an empty-state message".into(),
        ))
    }

    /// Clicks an operation link and reads the `Pdf.aspx` URL the postback loads.
    async fn legacy_pdf_url(&self, link_id: &str) -> Result<Url, PortalError> {
        let clicked: bool = self
            .evaluate(&format!(
                "(() => {{ const f = document.getElementById('{frame}'); \
                   const a = document.getElementById('{link_id}'); \
                   if (!f || !a) return false; \
                   f.removeAttribute('src'); a.click(); return true; }})()",
                frame = legacy::FRAME_ID,
            ))
            .await?;
        if !clicked {
            return Err(PortalError::Unexpected(format!(
                "legacy grid link {link_id} not found"
            )));
        }
        let deadline = Instant::now() + LEGACY_PDF_TIMEOUT;
        while Instant::now() < deadline {
            sleep(POLL_INTERVAL).await;
            self.ensure_not_on_login().await?;
            let src: Option<String> = self
                .evaluate(&format!(
                    "(() => {{ const f = document.getElementById('{}'); \
                       return f ? f.getAttribute('src') : null; }})()",
                    legacy::FRAME_ID
                ))
                .await
                .unwrap_or(None);
            if let Some(url) = src.as_deref().and_then(legacy::pdf_url) {
                return Ok(url);
            }
        }
        Err(PortalError::Unexpected(
            "legacy PDF viewer did not load".into(),
        ))
    }

    async fn ensure_not_on_login(&self) -> Result<(), PortalError> {
        match current_host(&self.page).await {
            Some(host) if host.starts_with("login") => Err(PortalError::SessionExpired),
            _ => Ok(()),
        }
    }

    async fn evaluate<T: serde::de::DeserializeOwned>(
        &self,
        script: &str,
    ) -> Result<T, PortalError> {
        self.page
            .evaluate(script)
            .await
            .map_err(|error| PortalError::Unexpected(error.to_string()))?
            .into_value()
            .map_err(|error| PortalError::Unexpected(error.to_string()))
    }

    /// Records the document and asks the handler; emits `Skipped` when declined.
    async fn should_download(&mut self, declaration: &Declaration) -> bool {
        if !self.delivered.insert(key(declaration)) {
            return false;
        }
        if self.handler.should_download(declaration).await {
            return true;
        }
        self.tally.skipped += 1;
        self.handler
            .on_declaration_event(DeclarationEvent::Skipped {
                declaration: declaration.clone(),
            })
            .await;
        false
    }

    /// Downloads one PDF. A session expiry propagates (and un-records the document so
    /// the retried year fetches it); other failures become `DownloadFailed` events.
    async fn download(
        &mut self,
        client: &reqwest::Client,
        declaration: Declaration,
        url: Url,
    ) -> Result<(), PortalError> {
        match fetch_pdf(client, url).await {
            Ok(content) => {
                self.tally.downloaded += 1;
                self.handler
                    .on_declaration_event(DeclarationEvent::PdfDownloaded {
                        declaration,
                        content,
                    })
                    .await;
                Ok(())
            }
            Err(PortalError::SessionExpired) => {
                self.delivered.remove(&key(&declaration));
                Err(PortalError::SessionExpired)
            }
            Err(error) => {
                self.fail(declaration, error).await;
                Ok(())
            }
        }
    }

    async fn fail(&mut self, declaration: Declaration, error: PortalError) {
        tracing::warn!(
            source = ?declaration.source,
            document = ?declaration.document,
            operation = declaration.operation_number,
            %error,
            "declaration download failed"
        );
        self.tally.failed += 1;
        self.handler
            .on_declaration_event(DeclarationEvent::DownloadFailed {
                declaration,
                error: error.to_string(),
            })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(fiscal_year: i32) -> RejectedQuery {
        RejectedQuery {
            source: DeclarationSource::DigitalPlatforms,
            document: DeclarationDocument::Payment,
            fiscal_year,
            message: "ErrorConsulta".into(),
        }
    }

    #[test]
    fn a_rejected_query_is_counted_and_the_run_completes() {
        let tally = Tally {
            downloaded: 4,
            skipped: 308,
            failed: 4,
            answered: true,
            rejected: vec![rejected(2026)],
        };
        assert_eq!(
            tally.response(2020, 2026).unwrap().message,
            "Declarations for fiscal years 2020-2026: 4 PDFs delivered, 308 skipped, 4 failed; \
             1 queries rejected by SAT and skipped: DigitalPlatforms Payment 2026 (ErrorConsulta)"
        );
    }

    #[test]
    fn a_run_without_rejections_keeps_its_message() {
        let tally = Tally {
            downloaded: 2,
            answered: true,
            ..Tally::default()
        };
        assert_eq!(
            tally.response(2025, 2026).unwrap().message,
            "Declarations for fiscal years 2025-2026: 2 PDFs delivered, 0 skipped, 0 failed"
        );
    }

    #[test]
    fn a_run_where_sat_rejected_every_query_fails() {
        let tally = Tally {
            rejected: vec![rejected(2026), rejected(2025)],
            ..Tally::default()
        };
        assert_eq!(
            tally.response(2025, 2026).unwrap_err(),
            "SAT rejected every declaration query: DigitalPlatforms Payment 2026 (ErrorConsulta), \
             DigitalPlatforms Payment 2025 (ErrorConsulta)"
        );
    }

    #[test]
    fn a_run_with_nothing_to_query_completes() {
        assert!(Tally::default().response(2026, 2026).is_ok());
    }
}
