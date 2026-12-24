//! The readers of Files' document fields, split out of the server crate
//! (rav-email-server) so they build on their own: dates in a document's
//! text (`date`), payment details from invoices' text and QR codes
//! (`payment`), and numbers as people write them (`number`). Plain text in,
//! values out: no database, no files. The server re-exports them at their
//! old paths (`crate::files::docs::date`, `crate::files::docs::payment`,
//! `crate::files::docs::store::parse_decimal`). See docs/files.md.

pub mod date;
pub mod number;
pub mod payment;
