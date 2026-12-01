use crate::config::{ConfigError, CrawlerConfig, CrawlerFilters};
use crate::crawls;
use crate::events::{SharedCsfEventHandler, SharedInvoiceEventHandler};
use crate::logger;
use chromiumoxide::{Browser, BrowserConfig, Handler};
use serde::Serialize;
use std::error::Error;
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
    ValidateCredentials,
    DownloadCsf,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CrawlerError {
    #[error(transparent)]
    InvalidConfig(#[from] ConfigError),
    #[error("invoice downloads require an InvoiceEventHandler")]
    MissingInvoiceEventHandler,
    #[error("CSF downloads require a CsfEventHandler")]
    MissingCsfEventHandler,
    #[error("crawler execution failed: {0}")]
    Execution(String),
}

pub struct Crawler {
    pub(crate) crawler_type: CrawlerType,
    pub(crate) config: CrawlerConfig,
    pub(crate) logger: logger::Logger,
    pub(crate) event_handler: Option<SharedInvoiceEventHandler>,
    pub(crate) csf_event_handler: Option<SharedCsfEventHandler>,
    pub(crate) filters: CrawlerFilters,
}

impl Crawler {
    pub fn new(crawler_type: CrawlerType, config: CrawlerConfig) -> Self {
        Self {
            crawler_type,
            config,
            logger: logger::Logger::new(),
            event_handler: None,
            csf_event_handler: None,
            filters: CrawlerFilters::default(),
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

    pub async fn run(&self) -> Result<CrawlerResponse, CrawlerError> {
        self.config.validate()?;
        self.filters.validate()?;

        match self.crawler_type {
            CrawlerType::DownloadInvoices
            | CrawlerType::DownloadIssuedInvoices
            | CrawlerType::DownloadReceivedInvoices
                if self.event_handler.is_none() =>
            {
                return Err(CrawlerError::MissingInvoiceEventHandler);
            }
            CrawlerType::DownloadCsf if self.csf_event_handler.is_none() => {
                return Err(CrawlerError::MissingCsfEventHandler);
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
            CrawlerType::DownloadCsf => crawls::run_download_csf_crawler(self).await,
        };

        response.map_err(|error| CrawlerError::Execution(error.to_string()))
    }

    pub(crate) async fn build_browser(&self) -> Result<(Browser, Handler), Box<dyn Error>> {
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

    #[tokio::test]
    async fn invoice_download_rejects_missing_handler_before_starting_browser() {
        let config = CrawlerConfig::new(Credentials::ciec("RFC123", "secret"), Default::default());

        let result = Crawler::new(CrawlerType::DownloadInvoices, config)
            .run()
            .await;

        assert_eq!(result, Err(CrawlerError::MissingInvoiceEventHandler));
    }
}
