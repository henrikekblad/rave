//! Payment details read from invoices (docs/files.md, "Payment details").
//! The readers (QR codes, payment slips and lines, the text) are in the
//! rave-doc-fields crate (`rave_doc_fields::payment`, re-exported here);
//! the server's side is here: [`apply`] writes them, never over a value the
//! user set; [`found`] keeps what was found per file for its details'
//! *Payment* section; [`run`] reads a file's text and QR codes for them.

pub use rave_doc_fields::payment::*;

pub mod apply;
pub mod found;
pub mod run;
#[cfg(test)]
mod tests;
