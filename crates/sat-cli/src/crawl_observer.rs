use sat_crawler::{
    CrawlEvent, CrawlObserver, CrawlPhase, CrawlProgress, InvoiceDirection, RetryAction,
};

pub struct CliCrawlObserver;

impl CrawlObserver for CliCrawlObserver {
    fn on_event(&self, event: CrawlEvent) {
        match event {
            CrawlEvent::Started { operation } => {
                eprintln!("[STATUS] Starting {operation:?}");
            }
            CrawlEvent::PhaseChanged {
                phase: CrawlPhase::QueryingDeclarations { source },
            } => {
                eprintln!("[STATUS] Querying {source:?} declarations");
            }
            CrawlEvent::PhaseChanged { phase } => {
                eprintln!("[STATUS] {}", phase_label(phase));
            }
            CrawlEvent::RetryScheduled {
                action,
                attempt,
                max_attempts,
                delay,
            } => {
                eprintln!(
                    "[STATUS] Retrying {} (attempt {attempt}/{max_attempts}) in {} ms",
                    retry_label(action),
                    delay.as_millis()
                );
            }
            CrawlEvent::Progress { progress } => report_progress(progress),
            CrawlEvent::Completed { operation } => {
                eprintln!("[STATUS] Completed {operation:?}");
            }
            CrawlEvent::Failed { operation, error } => {
                eprintln!("[STATUS] {operation:?} failed: {error}");
            }
            _ => {}
        }
    }
}

fn phase_label(phase: CrawlPhase) -> &'static str {
    match phase {
        CrawlPhase::Validating => "Validating crawler configuration",
        CrawlPhase::LaunchingBrowser => "Launching Chromium",
        CrawlPhase::Authenticating => "Authenticating with SAT",
        CrawlPhase::QueryingIssuedInvoices => "Querying issued invoices",
        CrawlPhase::QueryingReceivedInvoices => "Querying received invoices",
        CrawlPhase::DownloadingInvoices => "Downloading invoice documents",
        CrawlPhase::RequestingCsf => "Requesting the CSF document",
        _ => "Crawler phase changed",
    }
}

fn retry_label(action: RetryAction) -> &'static str {
    match action {
        RetryAction::Authenticate => "SAT authentication",
        RetryAction::AuthenticateCsf => "CSF authentication",
        RetryAction::FilterIssuedInvoices => "issued-invoice query",
        RetryAction::DownloadIssuedInvoicePage => "issued-invoice page download",
        RetryAction::FilterReceivedInvoices => "received-invoice query",
        RetryAction::DownloadReceivedInvoicePage => "received-invoice page download",
        RetryAction::AuthenticateDeclarations => "declaration application authentication",
        RetryAction::QueryDeclarations => "declaration query",
        _ => "crawler operation",
    }
}

fn report_progress(progress: CrawlProgress) {
    match progress {
        CrawlProgress::DateRangeStarted {
            direction,
            start,
            end,
        } => {
            eprintln!(
                "[STATUS] Processing {} invoices from {start} through {end}",
                direction_label(direction)
            );
        }
        CrawlProgress::LookupStarted {
            current,
            total,
            uuid,
            direction,
        } => {
            let searched = direction.map_or("received, then issued", direction_label);
            eprintln!("[STATUS] Looking up invoice {uuid} ({current}/{total}, {searched})");
        }
        CrawlProgress::PageStarted { current, total } => {
            eprintln!("[STATUS] Processing result page {current}/{total}");
        }
        CrawlProgress::InvoicesFound { page, count } => {
            eprintln!("[STATUS] Found {count} invoice rows on page {page}");
        }
        CrawlProgress::InvoiceDiscovered { invoice } => {
            eprintln!(
                "[STATUS] Invoice {} ({}, {})",
                invoice.uuid, invoice.invoice_type, invoice.invoice_status
            );
        }
        CrawlProgress::DeclarationsFound {
            source,
            document,
            fiscal_year,
            count,
        } => {
            eprintln!("[STATUS] {source:?} {fiscal_year}: {count} {document:?} document(s)");
        }
        CrawlProgress::DeclarationsQueryRejected {
            source,
            document,
            fiscal_year,
            message,
        } => {
            eprintln!(
                "[WARN] {source:?} {fiscal_year}: SAT rejected the {document:?} query ({message}); skipped"
            );
        }
        _ => {}
    }
}

fn direction_label(direction: InvoiceDirection) -> &'static str {
    match direction {
        InvoiceDirection::Issued => "issued",
        InvoiceDirection::Received => "received",
    }
}
