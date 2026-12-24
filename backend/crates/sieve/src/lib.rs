//! Mail filter rules as Sieve scripts, split out of the server crate
//! (rav-email-server) so they build on their own: the rule types (`rules`),
//! the parser and editor of a Sieve script (`script`), the generator of a
//! script from Rave's rules (`generator`), and the modified UTF-7 of IMAP
//! folder names and the tag keywords they use. The server re-exports each at
//! its old path (`crate::sieve::script`, `crate::db::filters::FilterRule`,
//! `crate::imap_utf7`, `crate::tag_keywords`). See docs/mail.md.

pub mod generator;
pub mod imap_utf7;
pub mod rules;
pub mod script;
pub mod tag_keywords;
