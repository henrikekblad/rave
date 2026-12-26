//! The parts of Files over WebDAV that are not HTTP handlers: the paths
//! below `/dav/files/` ([`path`]), the XML of requests and answers
//! ([`xml`]), locks and the `If` header ([`locks`]), what ownCloud added
//! ([`oc`]: modification times, checksums) and clients' scratch files
//! ([`scratch`]). The server's `webdav` module has the handlers and
//! re-exports these.

pub mod locks;
pub mod oc;
pub mod path;
pub mod scratch;
pub mod xml;

/// Text for an XML body (the server's `dav::escape` too).
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}
