//! Document fields (design "documents", part 5): what Paperless-ngx keeps
//! per document, on Files' files. The routes are the server's `routes::files_docs`,
//! the agents' tools its `mcp::tools::files_docs`.
//!
//! The rows, the rules and the payment details kept are in the rave-files
//! crate (`rave_files::docs`: [`store`], [`rules`], [`Doc`], …), re-exported
//! here; [`auto`] (the date and the rules, once per new file, after its text
//! is read) and [`payment::run`] (reading a file's QR codes in the OCR
//! worker) are rave-files-app's.

pub use rave_files::docs::*;

pub mod auto;
pub mod payment;
#[cfg(test)]
mod tests;
