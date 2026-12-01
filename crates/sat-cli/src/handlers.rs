use async_trait::async_trait;
use sat_crawler::{
    CsfEvent, CsfEventHandler, Invoice, InvoiceEvent, InvoiceEventHandler, SharedCsfEventHandler,
    SharedInvoiceEventHandler,
};
use std::path::PathBuf;
use std::sync::Arc;

pub fn invoice_handler(download_path: PathBuf) -> SharedInvoiceEventHandler {
    Arc::new(CliInvoiceHandler { download_path })
}

pub fn csf_handler(download_path: PathBuf) -> SharedCsfEventHandler {
    Arc::new(CliCsfHandler { download_path })
}

struct CliInvoiceHandler {
    download_path: PathBuf,
}

impl CliInvoiceHandler {
    fn save_file(&self, uuid: &str, extension: &str, content: &[u8]) {
        let destination = self.download_path.join(format!("{uuid}.{extension}"));
        match std::fs::write(&destination, content) {
            Ok(()) => eprintln!("[INFO] Saved {}", destination.display()),
            Err(error) => eprintln!("[ERROR] Failed to save {}: {error}", destination.display()),
        }
    }
}

#[async_trait]
impl InvoiceEventHandler for CliInvoiceHandler {
    async fn should_download(&self, invoice: &Invoice) -> bool {
        !self
            .download_path
            .join(format!("{}.xml", invoice.uuid))
            .is_file()
            || !self
                .download_path
                .join(format!("{}.pdf", invoice.uuid))
                .is_file()
    }

    async fn on_invoice_event(&self, event: InvoiceEvent) {
        match event {
            InvoiceEvent::XmlDownloaded { invoice, content } => {
                self.save_file(&invoice.uuid, "xml", &content);
            }
            InvoiceEvent::PdfDownloaded { invoice, content } => {
                self.save_file(&invoice.uuid, "pdf", &content);
            }
            InvoiceEvent::XmlDownloadFailed { invoice, error } => {
                eprintln!("[ERROR] XML download failed for {}: {error}", invoice.uuid);
            }
            InvoiceEvent::PdfDownloadFailed { invoice, error } => {
                eprintln!("[ERROR] PDF download failed for {}: {error}", invoice.uuid);
            }
            InvoiceEvent::Skipped { invoice } => {
                eprintln!("[INFO] Skipped {} (already exists)", invoice.uuid);
            }
        }
    }
}

struct CliCsfHandler {
    download_path: PathBuf,
}

#[async_trait]
impl CsfEventHandler for CliCsfHandler {
    async fn on_csf_event(&self, event: CsfEvent) {
        let CsfEvent::PdfDownloaded { content } = event;
        let destination = self.download_path.join("csf.pdf");
        match std::fs::write(&destination, content) {
            Ok(()) => println!("CSF saved to {}", destination.display()),
            Err(error) => eprintln!("[ERROR] Failed to save CSF: {error}"),
        }
    }
}
