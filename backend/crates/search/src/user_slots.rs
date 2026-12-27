//! Slots per user for slow work (#241, from the server's
//! `files::mail_thumbs`): the mail attachments' thumbnails take
//! [`UserGate`]s there, and the video transcodes' probes one here
//! ([`crate::video_transcode`]).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// A number of slots per user for work that should not run all at once
/// (a grid of a hundred pictures is not a hundred fetches). A user's entry
/// goes when nobody holds or waits for one of their slots.
pub struct UserGate {
    per_user: usize,
    users: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Semaphore>>>>,
}

impl UserGate {
    pub const fn new(per_user: usize) -> Self {
        Self { per_user, users: LazyLock::new(Default::default) }
    }

    /// Wait for one of `user`'s slots.
    pub async fn slot(&'static self, user: &str) -> FetchSlot {
        let gate = {
            let mut map = self.users.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(user.to_string()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(self.per_user))).clone()
        };
        // The semaphore is never closed.
        let permit = gate.acquire_owned().await.ok();
        FetchSlot { gate: self, user: user.to_string(), permit }
    }

    /// Nobody holds or waits for a slot (every user's entry is gone).
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_idle(&self) -> bool {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// `user` holds or waits for a slot.
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_user(&self, user: &str) -> bool {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).contains_key(user)
    }
}

/// One slot of a [`UserGate`], given back when dropped.
pub struct FetchSlot {
    gate: &'static UserGate,
    user: String,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Drop for FetchSlot {
    fn drop(&mut self) {
        drop(self.permit.take());
        let mut map = self.gate.users.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&self.user).is_some_and(|s| Arc::strong_count(s) == 1) {
            map.remove(&self.user);
        }
    }
}
