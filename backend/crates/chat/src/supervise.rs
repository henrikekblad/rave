//! When a sync keeps failing against a homeserver that answers. With offline
//! mode the SDK's `SyncService` goes Offline on a sync error, checks
//! `/versions` and runs again with the same sliding-sync `pos`. A homeserver
//! that fails on that `pos` (Continuwuity 26.11.1 panicked in its v5 sync,
//! "pdu should have a shortstatehash", and answered 500 on every retry) keeps
//! it in that loop for good: no new events, no room keys. So: a few quick
//! failures in a row reset the sync sessions (a new `pos`, both the room list
//! and the encryption sync); if it still fails after a reset, the client is
//! built again.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Failures within [`WINDOW`] that count as "keeps failing".
pub const FAILURES: usize = 3;
/// How far back failures count.
pub const WINDOW: Duration = Duration::from_secs(300);
/// An Offline spell shorter than this was the server failing, not the server
/// being away (that lasts until it answers `/versions` again).
pub const QUICK: Duration = Duration::from_secs(60);
/// A failure this soon after a reset means the reset did not help.
pub const AFTER_RESET: Duration = Duration::from_secs(600);

/// What the sync's state was, as far as this cares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen {
    Running,
    Offline,
    Error,
    Other,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    /// Start the stopped service again (after an error).
    Restart,
    /// Expire both sliding-sync sessions, then start again.
    Reset,
    /// Build the client again.
    Rebuild,
}

#[derive(Default)]
pub struct Health {
    failures: VecDeque<Instant>,
    offline_since: Option<Instant>,
    last_reset: Option<Instant>,
}

impl Health {
    fn failed(&mut self, now: Instant) -> bool {
        self.failures.retain(|t| now.saturating_duration_since(*t) < WINDOW);
        self.failures.push_back(now);
        self.failures.len() >= FAILURES
    }

    fn escalate(&mut self, now: Instant) -> Action {
        self.failures.clear();
        if self.last_reset.is_some_and(|t| now.saturating_duration_since(t) < AFTER_RESET) {
            self.last_reset = None;
            Action::Rebuild
        } else {
            self.last_reset = Some(now);
            Action::Reset
        }
    }

    /// The sync's state changed to `seen` at `now`.
    pub fn on(&mut self, seen: Seen, now: Instant) -> Action {
        match seen {
            Seen::Offline => {
                self.offline_since = Some(now);
                Action::None
            }
            Seen::Running => {
                let quick = self.offline_since.take().is_some_and(|t| now.saturating_duration_since(t) < QUICK);
                if quick && self.failed(now) { self.escalate(now) } else { Action::None }
            }
            Seen::Error => {
                self.offline_since = None;
                if self.failed(now) { self.escalate(now) } else { Action::Restart }
            }
            Seen::Other => Action::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_failures_reset_then_rebuild() {
        let mut h = Health::default();
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let cycle = |h: &mut Health, at: u64| {
            assert_eq!(h.on(Seen::Offline, s(at)), Action::None);
            h.on(Seen::Running, s(at + 5))
        };
        assert_eq!(cycle(&mut h, 0), Action::None);
        assert_eq!(cycle(&mut h, 10), Action::None);
        assert_eq!(cycle(&mut h, 20), Action::Reset);
        // Still failing after the reset: build the client again.
        assert_eq!(cycle(&mut h, 30), Action::None);
        assert_eq!(cycle(&mut h, 40), Action::None);
        assert_eq!(cycle(&mut h, 50), Action::Rebuild);
    }

    #[test]
    fn a_server_that_was_away_is_no_failure() {
        let mut h = Health::default();
        let t0 = Instant::now();
        for i in 0..5 {
            let at = t0 + Duration::from_secs(i * 1000);
            h.on(Seen::Offline, at);
            assert_eq!(h.on(Seen::Running, at + QUICK + Duration::from_secs(1)), Action::None);
        }
    }

    #[test]
    fn failures_far_apart_do_not_add_up() {
        let mut h = Health::default();
        let t0 = Instant::now();
        for i in 0..6 {
            let at = t0 + WINDOW * i;
            h.on(Seen::Offline, at);
            assert_eq!(h.on(Seen::Running, at + Duration::from_secs(1)), Action::None);
        }
    }

    #[test]
    fn errors_restart_and_escalate() {
        let mut h = Health::default();
        let t0 = Instant::now();
        assert_eq!(h.on(Seen::Error, t0), Action::Restart);
        assert_eq!(h.on(Seen::Error, t0 + Duration::from_secs(10)), Action::Restart);
        assert_eq!(h.on(Seen::Error, t0 + Duration::from_secs(20)), Action::Reset);
        // A reset long ago does not make the next round a rebuild.
        let later = t0 + AFTER_RESET + WINDOW;
        h.on(Seen::Error, later);
        h.on(Seen::Error, later);
        assert_eq!(h.on(Seen::Error, later), Action::Reset);
    }
}
