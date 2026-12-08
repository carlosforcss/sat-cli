use crate::config::{
    normalize_lookups, ConfigError, CrawlerConfig, CrawlerFilters, DeclarationFilters,
    InvoiceLookup, LoginType,
};
use crate::crawls;
use crate::events::{
    SharedCsfEventHandler, SharedDeclarationEventHandler, SharedInvoiceEventHandler,
};
use crate::observer::{CrawlEvent, CrawlObserver, CrawlPhase, RetryAction, SharedCrawlObserver};
use crate::utils;
use chromiumoxide::{Browser, BrowserConfig, Handler};
use serde::Serialize;
use std::error::Error;
use std::future::Future;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CrawlerResponse {
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrawlerType {
    DownloadInvoices,
    DownloadIssuedInvoices,
    DownloadReceivedInvoices,
    /// Fetches exactly the invoices named by `Crawler::with_lookups`, searching the portal
    /// by Folio Fiscal instead of by date. Requires an `InvoiceEventHandler`.
    DownloadInvoicesByUuid,
    ValidateCredentials,
    DownloadCsf,
    DownloadDeclarations,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CrawlerError {
    #[error(transparent)]
    InvalidConfig(#[from] ConfigError),
    #[error("invoice downloads require an InvoiceEventHandler")]
    MissingInvoiceEventHandler,
    #[error("CSF downloads require a CsfEventHandler")]
    MissingCsfEventHandler,
    #[error("declaration downloads require a DeclarationEventHandler")]
    MissingDeclarationEventHandler,
    #[error("crawler execution failed: {0}")]
    Execution(String),
}

pub struct Crawler {
    pub(crate) crawler_type: CrawlerType,
    pub(crate) config: CrawlerConfig,
    pub(crate) event_handler: Option<SharedInvoiceEventHandler>,
    pub(crate) csf_event_handler: Option<SharedCsfEventHandler>,
    pub(crate) declaration_event_handler: Option<SharedDeclarationEventHandler>,
    pub(crate) observer: Option<SharedCrawlObserver>,
    pub(crate) filters: CrawlerFilters,
    pub(crate) lookups: Vec<InvoiceLookup>,
    pub(crate) declaration_filters: DeclarationFilters,
}

impl Crawler {
    pub fn new(crawler_type: CrawlerType, config: CrawlerConfig) -> Self {
        Self {
            crawler_type,
            config,
            event_handler: None,
            csf_event_handler: None,
            declaration_event_handler: None,
            observer: None,
            filters: CrawlerFilters::default(),
            lookups: Vec::new(),
            declaration_filters: DeclarationFilters::default(),
        }
    }

    pub fn with_event_handler(mut self, handler: SharedInvoiceEventHandler) -> Self {
        self.event_handler = Some(handler);
        self
    }

    pub fn with_csf_event_handler(mut self, handler: SharedCsfEventHandler) -> Self {
        self.csf_event_handler = Some(handler);
        self
    }

    pub fn with_filters(mut self, filters: CrawlerFilters) -> Self {
        self.filters = filters;
        self
    }

    /// Invoices `CrawlerType::DownloadInvoicesByUuid` fetches. Validated when the crawl
    /// runs: at least one lookup, every UUID canonical (see `InvoiceLookup`).
    pub fn with_lookups(mut self, lookups: Vec<InvoiceLookup>) -> Self {
        self.lookups = lookups;
        self
    }

    pub fn with_declaration_event_handler(
        mut self,
        handler: SharedDeclarationEventHandler,
    ) -> Self {
        self.declaration_event_handler = Some(handler);
        self
    }

    pub fn with_declaration_filters(mut self, filters: DeclarationFilters) -> Self {
        self.declaration_filters = filters;
        self
    }

    pub fn with_observer<O>(mut self, observer: O) -> Self
    where
        O: CrawlObserver + 'static,
    {
        self.observer = Some(Arc::new(observer));
        self
    }

    pub fn with_shared_observer(mut self, observer: SharedCrawlObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    pub async fn run(&self) -> Result<CrawlerResponse, CrawlerError> {
        self.emit(|| CrawlEvent::Started {
            operation: self.crawler_type,
        });
        let result = self.run_inner().await;
        match &result {
            Ok(_) => self.emit(|| CrawlEvent::Completed {
                operation: self.crawler_type,
            }),
            Err(error) => self.emit(|| CrawlEvent::Failed {
                operation: self.crawler_type,
                error: error.to_string(),
            }),
        }
        result
    }

    async fn run_inner(&self) -> Result<CrawlerResponse, CrawlerError> {
        self.emit(|| CrawlEvent::PhaseChanged {
            phase: CrawlPhase::Validating,
        });
        self.config.validate()?;
        self.filters.validate()?;
        if self.crawler_type == CrawlerType::DownloadInvoicesByUuid {
            self.normalized_lookups()?;
        }
        if self.crawler_type == CrawlerType::DownloadDeclarations {
            self.declaration_filters.validate()?;
            if self.config.credentials.login_type != LoginType::Fiel {
                return Err(ConfigError::DeclarationsRequireFiel.into());
            }
        }

        match self.crawler_type {
            CrawlerType::DownloadInvoices
            | CrawlerType::DownloadIssuedInvoices
            | CrawlerType::DownloadReceivedInvoices
            | CrawlerType::DownloadInvoicesByUuid
                if self.event_handler.is_none() =>
            {
                return Err(CrawlerError::MissingInvoiceEventHandler);
            }
            CrawlerType::DownloadCsf if self.csf_event_handler.is_none() => {
                return Err(CrawlerError::MissingCsfEventHandler);
            }
            CrawlerType::DownloadDeclarations if self.declaration_event_handler.is_none() => {
                return Err(CrawlerError::MissingDeclarationEventHandler);
            }
            _ => {}
        }

        let response = match self.crawler_type {
            CrawlerType::ValidateCredentials => {
                crawls::run_validate_credentials_crawler(self).await
            }
            CrawlerType::DownloadInvoices => crawls::run_download_invoices_crawler(self).await,
            CrawlerType::DownloadIssuedInvoices => {
                crawls::run_download_issued_invoices_crawler(self).await
            }
            CrawlerType::DownloadReceivedInvoices => {
                crawls::run_download_received_invoices_crawler(self).await
            }
            CrawlerType::DownloadInvoicesByUuid => {
                crawls::run_download_invoices_by_uuid_crawler(self).await
            }
            CrawlerType::DownloadCsf => crawls::run_download_csf_crawler(self).await,
            CrawlerType::DownloadDeclarations => {
                crawls::run_download_declarations_crawler(self).await
            }
        };

        response.map_err(|error| CrawlerError::Execution(error.to_string()))
    }

    /// The lookups as the by-UUID crawl runs them: validated, upper-cased, deduplicated.
    pub(crate) fn normalized_lookups(&self) -> Result<Vec<InvoiceLookup>, ConfigError> {
        normalize_lookups(&self.lookups)
    }

    pub(crate) fn emit<F>(&self, event: F)
    where
        F: FnOnce() -> CrawlEvent,
    {
        if let Some(observer) = &self.observer {
            observer.on_event(event());
        }
    }

    pub(crate) async fn retry<Fut, T, E, F>(
        &self,
        action: RetryAction,
        operation: F,
        max_retries: u32,
        delay_ms: u64,
    ) -> Result<T, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, E>>,
        E: std::fmt::Debug,
    {
        utils::retry(
            operation,
            max_retries,
            delay_ms,
            |attempt, max_attempts, delay, error| {
                tracing::warn!(
                    ?action,
                    attempt,
                    max_attempts,
                    delay_ms = delay.as_millis(),
                    ?error,
                    "operation failed; retrying"
                );
                self.emit(|| CrawlEvent::RetryScheduled {
                    action,
                    attempt,
                    max_attempts,
                    delay,
                });
            },
        )
        .await
    }

    pub(crate) async fn build_browser(&self) -> Result<(Browser, Handler), Box<dyn Error>> {
        self.emit(|| CrawlEvent::PhaseChanged {
            phase: CrawlPhase::LaunchingBrowser,
        });
        tracing::info!("launching Chromium");
        let dir = tempfile::tempdir()?;
        let mut builder = BrowserConfig::builder().user_data_dir(dir.path());

        if !self.config.options.headless {
            builder = builder.with_head();
        }
        if !self.config.options.sandbox {
            builder = builder.no_sandbox();
        }

        let browser_config = builder.build()?;
        let (browser, handler) = Browser::launch(browser_config).await?;
        Ok((browser, handler))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Credentials;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    #[tokio::test]
    async fn rejected_run_emits_started_validating_and_failed() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let event_sink = Arc::clone(&events);
        let config = CrawlerConfig::new(Credentials::ciec("RFC123", "secret"), Default::default());

        let result = Crawler::new(CrawlerType::DownloadInvoices, config)
            .with_observer(move |event: CrawlEvent| {
                event_sink.lock().expect("event mutex poisoned").push(event);
            })
            .run()
            .await;

        assert_eq!(result, Err(CrawlerError::MissingInvoiceEventHandler));
        let events = events.lock().expect("event mutex poisoned");
        assert!(matches!(
            events.as_slice(),
            [
                CrawlEvent::Started {
                    operation: CrawlerType::DownloadInvoices
                },
                CrawlEvent::PhaseChanged {
                    phase: CrawlPhase::Validating
                },
                CrawlEvent::Failed {
                    operation: CrawlerType::DownloadInvoices,
                    ..
                }
            ]
        ));
    }

    #[tokio::test]
    async fn declaration_downloads_require_fiel_and_a_handler_before_launching_chromium() {
        struct Handler;
        #[async_trait::async_trait]
        impl crate::DeclarationEventHandler for Handler {
            async fn on_declaration_event(&self, _: crate::DeclarationEvent) {}
        }

        let ciec = CrawlerConfig::new(Credentials::ciec("RFC123", "secret"), Default::default());
        let result = Crawler::new(CrawlerType::DownloadDeclarations, ciec)
            .with_declaration_event_handler(Arc::new(Handler))
            .run()
            .await;
        assert_eq!(
            result,
            Err(CrawlerError::InvalidConfig(
                ConfigError::DeclarationsRequireFiel
            ))
        );

        let fiel = CrawlerConfig::new(
            Credentials::fiel("RFC123", "secret", b"cer".to_vec(), b"key".to_vec()),
            Default::default(),
        );
        let result = Crawler::new(CrawlerType::DownloadDeclarations, fiel)
            .run()
            .await;
        assert_eq!(result, Err(CrawlerError::MissingDeclarationEventHandler));
    }

    #[tokio::test]
    async fn retry_events_report_next_attempt_and_limit() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let event_sink = Arc::clone(&events);
        let attempts = AtomicU32::new(0);
        let crawler = Crawler::new(
            CrawlerType::ValidateCredentials,
            CrawlerConfig::new(Credentials::ciec("RFC123", "secret"), Default::default()),
        )
        .with_observer(move |event: CrawlEvent| {
            event_sink.lock().expect("event mutex poisoned").push(event);
        });

        let result = crawler
            .retry(
                RetryAction::Authenticate,
                || {
                    let attempt = attempts.fetch_add(1, Ordering::SeqCst) + 1;
                    async move {
                        if attempt < 3 {
                            Err(attempt)
                        } else {
                            Ok(attempt)
                        }
                    }
                },
                2,
                0,
            )
            .await;

        assert_eq!(result, Ok(3));
        let events = events.lock().expect("event mutex poisoned");
        assert!(matches!(
            events.as_slice(),
            [
                CrawlEvent::RetryScheduled {
                    action: RetryAction::Authenticate,
                    attempt: 2,
                    max_attempts: 3,
                    ..
                },
                CrawlEvent::RetryScheduled {
                    action: RetryAction::Authenticate,
                    attempt: 3,
                    max_attempts: 3,
                    ..
                }
            ]
        ));
    }

    #[tokio::test]
    async fn uuid_downloads_check_lookups_and_handler_before_launching_chromium() {
        struct Handler;
        #[async_trait::async_trait]
        impl crate::InvoiceEventHandler for Handler {
            async fn on_invoice_event(&self, _: crate::InvoiceEvent) {}
        }

        let config =
            || CrawlerConfig::new(Credentials::ciec("RFC123", "secret"), Default::default());
        let lookup = |uuid: &str| InvoiceLookup {
            uuid: uuid.to_string(),
            direction: None,
        };

        let none = Crawler::new(CrawlerType::DownloadInvoicesByUuid, config())
            .with_event_handler(Arc::new(Handler))
            .run()
            .await;
        assert_eq!(
            none,
            Err(CrawlerError::InvalidConfig(ConfigError::NoLookups))
        );

        let invalid = Crawler::new(CrawlerType::DownloadInvoicesByUuid, config())
            .with_event_handler(Arc::new(Handler))
            .with_lookups(vec![lookup("not-a-uuid")])
            .run()
            .await;
        assert_eq!(
            invalid,
            Err(CrawlerError::InvalidConfig(ConfigError::InvalidLookupUuid(
                "not-a-uuid".to_string()
            )))
        );

        let no_handler = Crawler::new(CrawlerType::DownloadInvoicesByUuid, config())
            .with_lookups(vec![lookup("11111111-1111-4111-8111-111111111111")])
            .run()
            .await;
        assert_eq!(no_handler, Err(CrawlerError::MissingInvoiceEventHandler));
    }
}
