//! What fetching needs of the server, which installs it at start
//! ([`install`], before `init`): the login the background watch keeps for a
//! user (`realtime::background`), and waking the user's sync once fetched
//! mail was delivered (the background watch, else a sync worker that runs).

use std::sync::{Arc, OnceLock};

use crate::imap::client::ImapCredentials;

/// The server's side of fetching.
pub trait FetchHost: Send + Sync {
    /// The user's login kept by the background watch, when it runs for them.
    fn background_login(&self, user_hash: &str) -> Option<ImapCredentials>;
    /// Fetched mail was delivered for the user: have their sync take it in
    /// now (see [`crate::delivered`]).
    fn delivered(&self, user_hash: &str);
}

static HOST: OnceLock<Arc<dyn FetchHost>> = OnceLock::new();

/// Set the server's side. A second call is ignored.
pub fn install(h: Arc<dyn FetchHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

pub(crate) fn host() -> &'static dyn FetchHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// No server: no background watch, no sync to wake.
struct NoServer;

impl FetchHost for NoServer {
    fn background_login(&self, _: &str) -> Option<ImapCredentials> {
        None
    }

    fn delivered(&self, _: &str) {}
}
