//! Rave's mail protocols without the server around them: IMAP, SMTP and
//! LMTP as Rave speaks them, and the protocol side of fetching mail from
//! the user's other accounts.
//!
//! - [`imap`]: the client for the user's mailbox, its sessions, the
//!   connection (TLS, SSO login), FETCH parsing, COPYUID, the types.
//! - [`smtp`]: sending, its errors and the message types.
//! - [`managesieve`]: pushing the filter rules' script (ManageSieve).
//! - [`mail_transport`]: the TLS connectors and connect addresses built once
//!   at start ([`mail_transport::TransportSettings`]).
//! - [`fetch`]: other accounts' IMAP servers under the admin's policy
//!   ([`fetch::remote`]), the byte budget, Gmail labels, LMTP delivery,
//!   import plans, autoconfig; [`fetch::FetchError`] and its codes.
//! - [`net_guard`]: which addresses a server may connect to;
//!   [`extra_ca`]: `TLS_CA_CERT_PATH`.
//! - [`signals`]: the header facts of the split inbox; [`headers`]: the
//!   lines Rave adds to fetched mail.
//! - [`domain`]: a host's registrable domain (the Public Suffix List).
//! - [`error`]: how a connection failed; [`oauth`]: SSO mailbox tokens,
//!   which the server provides ([`oauth::MailOAuth`]).
//!
//! The server re-exports these at their old paths (`crate::imap::client`,
//! `crate::smtp::client`, `crate::fetch::remote`, `crate::net_guard`, …);
//! the fetch runs, workers, ledger, activity log, identities' outgoing
//! servers and routes stay there.

pub mod domain;
pub mod error;
pub mod extra_ca;
pub mod fetch;
pub mod headers;
pub mod imap;
pub mod mail_transport;
pub mod managesieve;
pub mod net_guard;
pub mod oauth;
pub mod signals;
pub mod smtp;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

use rave_db as db;
use rave_sieve::{imap_utf7, tag_keywords};
