//! Other accounts: rave-fetch (`crates/fetch`, docs/development.md "Backend
//! layout"), at its old path, with the server's side of it ([`Host`]:
//! the background watch's login, waking the user's sync after a delivery),
//! which `main` installs before `init`.

use std::sync::Arc;

pub use rave_fetch::*;

use crate::imap::client::ImapCredentials;

/// What fetching needs of the server.
pub struct Host;

impl rave_fetch::host::FetchHost for Host {
    fn background_login(&self, user_hash: &str) -> Option<ImapCredentials> {
        crate::realtime::background::global().and_then(|w| w.creds(user_hash))
    }

    /// Uses the background watch's login; with none, rings a worker only if
    /// one runs.
    fn delivered(&self, user_hash: &str) {
        match crate::realtime::background::global() {
            Some(watch) => watch.wake_sync(user_hash),
            None => crate::realtime::worker::ring_after_append(user_hash),
        }
    }
}

/// Install [`Host`] (`hosts::install_all`, before `init`; a second call is ignored).
pub fn install_host() {
    rave_fetch::host::install(Arc::new(Host));
}

/// Delivered mail wakes the user's sync worker (through [`Host`]).
#[cfg(test)]
mod tests;
