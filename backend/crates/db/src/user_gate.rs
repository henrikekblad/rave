//! Which users are shut down (see `super::shutdown`), consulted by everything
//! that starts per-user work on its own, so a racing request or timer cannot
//! revive a user while (or after) they are shut down.

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Workers are not started for the user; their data may still be read.
    Closed,
    /// Their data directory is being removed: nothing may open or create it.
    Deleting,
    /// Removed. As `Deleting` until they sign in again.
    Deleted,
}

/// One per process, held by `DbPoolManager` (every manager that starts
/// per-user work already has that) and shared with the search engine and the
/// image proxy, which write under the user's directory too.
#[derive(Debug, Default)]
pub struct UserGate {
    users: Mutex<HashMap<String, State>>,
}

impl UserGate {
    fn state(&self, user_hash: &str) -> Option<State> {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).get(user_hash).copied()
    }

    /// Stop starting workers for the user (a deletion in progress stays one).
    pub fn close(&self, user_hash: &str) {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).entry(user_hash.to_string()).or_insert(State::Closed);
    }

    /// A deletion starts. False if one is already running.
    pub fn begin_delete(&self, user_hash: &str) -> bool {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if users.get(user_hash) == Some(&State::Deleting) {
            return false;
        }
        users.insert(user_hash.to_string(), State::Deleting);
        true
    }

    /// The deletion finished (or failed): files stay off limits until the
    /// user signs in again.
    pub fn end_delete(&self, user_hash: &str) {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).insert(user_hash.to_string(), State::Deleted);
    }

    /// The deletion (or move) failed and the directory is still there:
    /// back to closed, so the user can sign in again (a `Deleted` state over
    /// a directory that exists would refuse every sign-in until a restart).
    pub fn abort_delete(&self, user_hash: &str) {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).insert(user_hash.to_string(), State::Closed);
    }

    /// Sign-in found the user's directory on disk although it was marked
    /// deleted (a deletion or move that failed after the mark): closed
    /// again, so its database can be read. A deletion running now is left
    /// alone.
    pub fn recover(&self, user_hash: &str) {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if users.get(user_hash) == Some(&State::Deleted) {
            users.insert(user_hash.to_string(), State::Closed);
        }
    }

    /// The user signed in: open them again. False while their data is being
    /// deleted (the sign-in must wait).
    pub fn reopen(&self, user_hash: &str) -> bool {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if users.get(user_hash) == Some(&State::Deleting) {
            return false;
        }
        users.remove(user_hash);
        true
    }

    /// Shut down: no workers, IDLE, fetching or background watch for the user.
    pub fn is_closed(&self, user_hash: &str) -> bool {
        self.state(user_hash).is_some()
    }

    /// Being deleted or deleted: their directory must not be opened or created.
    pub fn is_deleted(&self, user_hash: &str) -> bool {
        matches!(self.state(user_hash), Some(State::Deleting | State::Deleted))
    }

    /// A deletion is running right now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_deleting(&self, user_hash: &str) -> bool {
        self.state(user_hash) == Some(State::Deleting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let gate = UserGate::default();
        assert!(!gate.is_closed("ab"));
        gate.close("ab");
        assert!(gate.is_closed("ab") && !gate.is_deleted("ab"));
        assert!(gate.begin_delete("ab"));
        assert!(!gate.begin_delete("ab"), "one deletion at a time");
        gate.close("ab");
        assert!(gate.is_deleting("ab"), "closing does not end a deletion");
        assert!(!gate.reopen("ab"), "no sign-in during a deletion");
        gate.end_delete("ab");
        assert!(gate.is_deleted("ab") && !gate.is_deleting("ab"));
        assert!(gate.reopen("ab"));
        assert!(!gate.is_closed("ab"));
        assert!(!gate.is_closed("cd"));

        // A failed deletion goes back to closed, as does sign-in finding the directory.
        assert!(gate.begin_delete("ef"));
        gate.recover("ef");
        assert!(gate.is_deleting("ef"), "not while it runs");
        gate.abort_delete("ef");
        assert!(gate.is_closed("ef") && !gate.is_deleted("ef"));
        gate.end_delete("gh");
        gate.recover("gh");
        assert!(gate.is_closed("gh") && !gate.is_deleted("gh"));
    }
}
