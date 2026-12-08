use async_trait::async_trait;
use sat_crawler::{
    CsfEvent, CsfEventHandler, Declaration, DeclarationDocument, DeclarationEvent,
    DeclarationEventHandler, DeclarationSource, Invoice, InvoiceDirection, InvoiceEvent,
    InvoiceEventHandler, SharedCsfEventHandler, SharedDeclarationEventHandler,
    SharedInvoiceEventHandler,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn invoice_handler(download_path: PathBuf) -> SharedInvoiceEventHandler {
    Arc::new(CliInvoiceHandler { download_path })
}

pub fn csf_handler(download_path: PathBuf) -> SharedCsfEventHandler {
    Arc::new(CliCsfHandler { download_path })
}

pub fn declaration_handler(download_path: PathBuf) -> SharedDeclarationEventHandler {
    Arc::new(CliDeclarationHandler { download_path })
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
            InvoiceEvent::NotFound { uuid, direction } => {
                let searched = match direction {
                    Some(InvoiceDirection::Issued) => "issued invoices",
                    Some(InvoiceDirection::Received) => "received invoices",
                    None => "received and issued invoices",
                };
                eprintln!("[WARN] Invoice {uuid} was not found in the SAT {searched}");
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

struct CliDeclarationHandler {
    download_path: PathBuf,
}

/// `{root}/{source}/{fiscal year}/{operation}-{document}[-{part}].pdf`. SAT's own
/// file names repeat across months, so the operation number identifies the file.
fn declaration_path(root: &Path, declaration: &Declaration) -> PathBuf {
    let source = match declaration.source {
        DeclarationSource::Provisional => "provisional",
        DeclarationSource::LegacyProvisional => "legacy-provisional",
        DeclarationSource::DigitalPlatforms => "digital-platforms",
        DeclarationSource::Annual => "annual",
        DeclarationSource::Informative => "informative",
        _ => "other",
    };
    let document = match declaration.document {
        DeclarationDocument::Declaration => "declaration",
        DeclarationDocument::Acknowledgement => "acknowledgement",
        DeclarationDocument::Payment => "payment",
        _ => "document",
    };
    let part = declaration
        .part
        .map(|part| format!("-{part}"))
        .unwrap_or_default();
    root.join(source)
        .join(declaration.fiscal_year.to_string())
        .join(format!(
            "{}-{document}{part}.pdf",
            declaration.operation_number
        ))
}

fn describe(declaration: &Declaration) -> String {
    format!(
        "{:?} {:?} {} ({} {})",
        declaration.source,
        declaration.document,
        declaration.operation_number,
        declaration.period,
        declaration.fiscal_year
    )
}

#[async_trait]
impl DeclarationEventHandler for CliDeclarationHandler {
    async fn should_download(&self, declaration: &Declaration) -> bool {
        !declaration_path(&self.download_path, declaration).is_file()
    }

    async fn on_declaration_event(&self, event: DeclarationEvent) {
        match event {
            DeclarationEvent::PdfDownloaded {
                declaration,
                content,
            } => {
                let destination = declaration_path(&self.download_path, &declaration);
                let saved = destination
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&destination, content));
                match saved {
                    Ok(()) if declaration.obligations.is_empty() => {
                        eprintln!("[INFO] Saved {}", destination.display())
                    }
                    Ok(()) => eprintln!(
                        "[INFO] Saved {} (obligations: {})",
                        destination.display(),
                        declaration
                            .obligations
                            .iter()
                            .map(|obligation| obligation.code.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    Err(error) => {
                        eprintln!("[ERROR] Failed to save {}: {error}", destination.display())
                    }
                }
            }
            DeclarationEvent::DownloadFailed { declaration, error } => {
                eprintln!(
                    "[ERROR] Download failed for {}: {error}",
                    describe(&declaration)
                );
            }
            DeclarationEvent::Skipped { declaration } => {
                eprintln!("[INFO] Skipped {} (already exists)", describe(&declaration));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sat_crawler::DeclarationKind;

    fn declaration(document: DeclarationDocument, part: Option<u8>) -> Declaration {
        Declaration {
            kind: DeclarationKind::Annual,
            source: DeclarationSource::Annual,
            document,
            operation_number: 250241211224,
            fiscal_year: 2024,
            period: "Del Ejercicio".into(),
            periodicity: String::new(),
            declaration_type: "Normal".into(),
            complementary_type: String::new(),
            filed_on: None,
            capture_line: String::new(),
            part,
            concept: None,
            obligations: Vec::new(),
        }
    }

    #[tokio::test]
    async fn documents_of_one_operation_get_distinct_files_and_existing_ones_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        let handler = CliDeclarationHandler {
            download_path: root.path().to_path_buf(),
        };
        let acknowledgement = declaration(DeclarationDocument::Acknowledgement, None);
        let second_part = declaration(DeclarationDocument::Acknowledgement, Some(2));
        let form = declaration(DeclarationDocument::Declaration, None);

        handler
            .on_declaration_event(DeclarationEvent::PdfDownloaded {
                declaration: acknowledgement.clone(),
                content: b"%PDF-ack".to_vec(),
            })
            .await;

        assert_eq!(
            std::fs::read(
                root.path()
                    .join("annual/2024/250241211224-acknowledgement.pdf")
            )
            .unwrap(),
            b"%PDF-ack"
        );
        assert!(!handler.should_download(&acknowledgement).await);
        assert!(handler.should_download(&second_part).await);
        assert!(handler.should_download(&form).await);
        assert_eq!(
            declaration_path(root.path(), &second_part),
            root.path()
                .join("annual/2024/250241211224-acknowledgement-2.pdf")
        );
    }
}
