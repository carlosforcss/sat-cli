//! Shared PDF layer: opening SAT PDFs, their positioned text, and label matching.
//!
//! Every PDF parser in this crate starts here. [`PdfError`] is the only public item; the layout
//! and text helpers are crate-internal building blocks.

mod layout;
mod open;
mod text;

pub(crate) use layout::{lines_from_pdf, words_in, Glyph, Line, Word};
pub(crate) use open::text_from_pdf;
pub use open::PdfError;
pub(crate) use text::{fold_glyphs, fold_str};

#[cfg(test)]
pub(crate) use layout::lines_from_fixture;
#[cfg(test)]
pub(crate) use open::minimal_pdf_rows;
