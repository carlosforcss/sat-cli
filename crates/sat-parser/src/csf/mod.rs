//! Constancia de Situación Fiscal (CSF): offline reading of the PDF and the taxpayer types.
//!
//! [`parse_constancia`] reads everything the CSF PDF states into a [`Constancia`];
//! [`identifiers_from_pdf`] reads only the RFC and idCIF that identify it. [`Taxpayer`],
//! [`Identity`] and [`Regimen`] model the data SAT's public QR validator publishes for that
//! RFC and idCIF; fetching and scraping that page is network code and lives in `sat-crawler`.
//! Nothing here touches the network or the disk.
//!
//! The regime catalog and the validator field set follow `phpcfdi/csf-scraper` (MIT).

mod constancia;
mod error;
mod identifiers;
mod models;
mod pdf_identifiers;
mod regimen_catalog;

pub use constancia::{
    parse_constancia, ActividadEconomica, Constancia, Domicilio, Obligacion, RegimenConstancia,
};
pub use error::CsfError;
pub use identifiers::{validate_id_cif, PersonKind, Rfc};
pub use models::{Identity, Regimen, Taxpayer};
pub use pdf_identifiers::{identifiers_from_pdf, CsfIdentifiers};
pub use regimen_catalog::regimen_id;
