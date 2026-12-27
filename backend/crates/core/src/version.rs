//! The server's version (its package's, which `scripts/release.sh` bumps;
//! the crates stay at 0.0.0), for what the crates send under Rave's name
//! (User-Agent headers). The server installs it in `hosts::install_all`.

use std::sync::OnceLock;

static VERSION: OnceLock<&'static str> = OnceLock::new();

/// Set the server's version. A second call is ignored.
pub fn install(version: &'static str) {
    let _ = VERSION.set(version);
}

/// Whether the server installed its version.
pub fn installed() -> bool {
    VERSION.get().is_some()
}

/// The server's version, `0.0.0` while none is installed (a crate's own tests).
pub fn server() -> &'static str {
    VERSION.get().copied().unwrap_or("0.0.0")
}
