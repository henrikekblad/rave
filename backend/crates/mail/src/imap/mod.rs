//! IMAP: the client for the user's own mailbox ([`client`], its sessions
//! kept per login in [`session_cache`]), the connection and its TLS and
//! SSO login ([`connection`]), the parsing of FETCH answers ([`parse`],
//! [`attachment_parts`]), COPYUID ([`copyuid`]) and the types.

pub mod attachment_parts;
pub mod client;
pub mod connection;
pub mod copyuid;
pub mod error;
pub mod parse;
pub mod session_cache;
pub mod types;
