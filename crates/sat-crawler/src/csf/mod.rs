//! Taxpayer data behind a SAT *Constancia de Situación Fiscal* (CSF), without logging in.
//!
//! Every CSF carries a QR code that opens SAT's public validator page. [`CsfClient`] requests that
//! page for an RFC and idCIF and [`parse_page`] turns it into a typed [`Taxpayer`]. The RFC and
//! idCIF can also be read from a CSF PDF with [`identifiers_from_pdf`]. No credentials or browser
//! are used and nothing is written to disk. To download the CSF PDF itself, use
//! [`CrawlerType::DownloadCsf`](crate::CrawlerType::DownloadCsf).
//!
//! The approach and field set follow `phpcfdi/csf-scraper` (MIT).

mod client;
mod error;
mod identifiers;
mod models;
mod page;
mod pdf;
mod regimen_catalog;

pub use client::{CsfClient, QR_VALIDATOR_URL};
pub use error::CsfError;
pub use identifiers::{PersonKind, Rfc};
pub use models::{Identity, Regimen, Taxpayer};
pub use page::parse_page;
pub use pdf::{identifiers_from_pdf, CsfIdentifiers};
