//! Per user: logins asked for when sharing (a file or folder,
//! the server's `routes::files_share`; a calendar, rave-calendar-app's
//! `calendar::sharing`) that could not be
//! shared with. Past [`MISSES`] in [`WINDOW`] every lookup is refused for a
//! while, so a user cannot test which logins exist on the server; sharing
//! with people who are there is never counted.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub const MISSES: usize = 10;
pub const WINDOW: Duration = Duration::from_secs(10 * 60);

static RECENT: LazyLock<Mutex<HashMap<String, Vec<Instant>>>> = LazyLock::new(Default::default);

/// Whether `user` may look a login up now.
pub fn allowed(user: &str) -> bool {
    let mut map = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    map.get_mut(user).is_none_or(|times| {
        times.retain(|t| t.elapsed() < WINDOW);
        times.len() < MISSES
    })
}

/// `user` asked for a login that could not be shared with.
pub fn note(user: &str) {
    let mut map = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, times| {
        times.retain(|t| t.elapsed() < WINDOW);
        !times.is_empty()
    });
    map.entry(user.to_string()).or_default().push(Instant::now());
}
