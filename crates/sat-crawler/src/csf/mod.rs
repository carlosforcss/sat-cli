//! Taxpayer data behind a SAT *Constancia de Situación Fiscal* (CSF), without logging in.
//!
//! Every CSF carries a QR code that opens SAT's public validator page. [`CsfClient`] requests that
//! page for an RFC and idCIF and [`parse_page`] turns it into a typed
//! [`Taxpayer`](sat_parser::csf::Taxpayer). The RFC and idCIF can also be read from a CSF PDF with
//! [`identifiers_from_pdf`](sat_parser::csf::identifiers_from_pdf), and the whole PDF with
//! [`parse_constancia`](sat_parser::csf::parse_constancia): both, like the `Taxpayer` types, live
//! in `sat-parser`. No credentials or browser are used and nothing is written to disk. To download
//! the CSF PDF itself, use [`CrawlerType::DownloadCsf`](crate::CrawlerType::DownloadCsf).
//!
//! The validator approach and field set follow `phpcfdi/csf-scraper` (MIT).

mod client;
mod error;
mod page;

pub use client::{CsfClient, QR_VALIDATOR_URL};
pub use error::CsfClientError;
pub use page::parse_page;
