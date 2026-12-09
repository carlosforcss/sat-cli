use crate::{CrawlerType, DeclarationDocument, DeclarationSource, Invoice};
use chrono::NaiveDate;
use std::sync::Arc;
use std::time::Duration;

/// A stable, user-facing description of crawler execution.
///
/// Detailed developer diagnostics remain available through `tracing`.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum CrawlEvent {
    Started {
        operation: CrawlerType,
    },
    PhaseChanged {
        phase: CrawlPhase,
    },
    RetryScheduled {
        action: RetryAction,
        /// One-based ordinal of the next attempt.
        attempt: u32,
        max_attempts: u32,
        delay: Duration,
    },
    Progress {
        progress: CrawlProgress,
    },
    Completed {
        operation: CrawlerType,
    },
    Failed {
        operation: CrawlerType,
        error: String,
    },
}

#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrawlPhase {
    Validating,
    LaunchingBrowser,
    Authenticating,
    QueryingIssuedInvoices,
    QueryingReceivedInvoices,
    DownloadingInvoices,
    RequestingCsf,
    QueryingDeclarations { source: DeclarationSource },
}

#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryAction {
    Authenticate,
    AuthenticateCsf,
    FilterIssuedInvoices,
    DownloadIssuedInvoicePage,
    FilterReceivedInvoices,
    DownloadReceivedInvoicePage,
    AuthenticateDeclarations,
    QueryDeclarations,
}

#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum CrawlProgress {
    DateRangeStarted {
        direction: InvoiceDirection,
        start: NaiveDate,
        end: NaiveDate,
    },
    /// `CrawlerType::DownloadInvoicesByUuid` starts looking for one invoice.
    ///
    /// `current` is one-based and counts the deduplicated lookups (`total`) in the order
    /// they are attempted. `uuid` is the normalised (upper-case) Folio Fiscal and `direction`
    /// the one requested, `None` meaning both pages are tried.
    LookupStarted {
        current: u64,
        total: u64,
        uuid: String,
        direction: Option<InvoiceDirection>,
    },
    PageStarted {
        current: u64,
        total: u64,
    },
    InvoicesFound {
        page: u64,
        count: usize,
    },
    InvoiceDiscovered {
        invoice: Box<Invoice>,
    },
    /// SAT listed `count` documents of one kind for one fiscal year.
    DeclarationsFound {
        source: DeclarationSource,
        document: DeclarationDocument,
        fiscal_year: i32,
        count: usize,
    },
    /// SAT refused to list one kind of document for one fiscal year (for example
    /// `ErrorConsulta`) on every attempt. The query is skipped and the run continues;
    /// `message` is SAT's answer.
    DeclarationsQueryRejected {
        source: DeclarationSource,
        document: DeclarationDocument,
        fiscal_year: i32,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceDirection {
    Issued,
    Received,
}

/// Receives semantic crawler status events.
///
/// Implementations should return quickly. Applications that need asynchronous
/// processing should forward events to a channel from this callback.
pub trait CrawlObserver: Send + Sync {
    fn on_event(&self, event: CrawlEvent);
}

impl<F> CrawlObserver for F
where
    F: Fn(CrawlEvent) + Send + Sync,
{
    fn on_event(&self, event: CrawlEvent) {
        self(event);
    }
}

pub type SharedCrawlObserver = Arc<dyn CrawlObserver>;
