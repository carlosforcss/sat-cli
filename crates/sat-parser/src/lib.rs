//! Parsers for SAT documents: CFDI and retention XML, Constancia de Situación Fiscal PDFs, and
//! the shared PDF layer they build on.
//!
//! The crate is pure: no network, no async and nothing written to disk.
//!
//! - [`cfdi`]: CFDI and CFDI de Retenciones XML into typed models.
//! - [`csf`]: Constancia de Situación Fiscal PDF and the taxpayer types.
//! - [`pdf`]: opening SAT PDFs and reading their positioned text.

pub mod cfdi;
pub mod csf;
pub mod pdf;
