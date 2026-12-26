//! Per-page limits of the public side, in memory, on top of the per-address
//! ones the routes have (`routes::booking`): many addresses together cannot
//! hammer one page's slot computation or its booking form. What must
//! survive a restart (bookings an hour, unconfirmed ones) is counted in the
//! owner's database instead (`flow::book`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Views (slot lists) of one page a minute.
pub const VIEWS_PER_MINUTE: usize = 120;
/// Booking, confirmation and manage requests of one page a minute.
pub const WRITES_PER_MINUTE: usize = 20;

const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Windows {
    seen: HashMap<(String, &'static str), VecDeque<Instant>>,
}

fn windows() -> &'static Mutex<Windows> {
    static W: OnceLock<Mutex<Windows>> = OnceLock::new();
    W.get_or_init(Mutex::default)
}

/// Count one request of `kind` for `page`: false when `max` were made in
/// the last minute (the request is not counted then).
pub fn take(page: &str, kind: &'static str, max: usize) -> bool {
    let now = Instant::now();
    let mut w = windows().lock().unwrap_or_else(|e| e.into_inner());
    if w.seen.len() > 10_000 {
        w.seen.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) < WINDOW));
    }
    let q = w.seen.entry((page.to_string(), kind)).or_default();
    while q.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
        q.pop_front();
    }
    if q.len() >= max {
        return false;
    }
    q.push_back(now);
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_is_limited_on_its_own() {
        for _ in 0..3 {
            assert!(super::take("page-a-limits-test", "w", 3));
        }
        assert!(!super::take("page-a-limits-test", "w", 3));
        assert!(super::take("page-b-limits-test", "w", 3));
    }
}
