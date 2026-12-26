//! Payment details read from invoices (docs/files.md, "Payment details").
//! The readers are in rave-doc-fields, writing and keeping them in rave-files
//! (`rave_files::docs::payment`: `apply`, `found`), both re-exported here;
//! [`run`] reads a file's text and QR codes for them.

pub use rave_files::docs::payment::*;

pub mod run;
#[cfg(test)]
mod tests;
