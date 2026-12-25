//! Plain text of mail bodies (the preview line, the text of HTML-only mail),
//! split out of the server crate (rav-email-server) as a leaf both the
//! attachment readers (rave-decode) and the databases (rave-db) use. The
//! server re-exports `snippet` at its old path, `crate::snippet`.

pub mod snippet;
