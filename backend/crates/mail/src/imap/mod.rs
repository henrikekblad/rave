//! IMAP: the client for the user's own mailbox ([`client`], its sessions
//! kept per login in [`session_cache`]), the connection and its TLS and
//! SSO login ([`connection`]), what Message-ID lookups remember on a server
//! that cannot search headers ([`message_id_cache`]), the server's namespaces ([`namespace`]), the parsing of FETCH answers ([`parse`],
//! [`attachment_parts`]), reading a fetched body without a parser panic taking
//! the worker down ([`mime_guard`]), COPYUID ([`copyuid`]) and the types.

pub mod attachment_parts;
pub mod client;
pub mod connection;
pub mod copyuid;
pub mod error;
pub mod message_id_cache;
pub mod mime_guard;
pub mod namespace;
pub mod parse;
pub mod session_cache;
pub mod types;
