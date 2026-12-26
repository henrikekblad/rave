//! The parts of Files over WebDAV that are not HTTP handlers: clients'
//! scratch files ([`scratch`]). The server's `webdav` module has the
//! handlers and re-exports these.

pub mod scratch;
