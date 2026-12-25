//! What the server database says about a user that every request must know
//! without asking it: disabled by an administrator, or required to choose a
//! new password. Loaded at start (`super::load_flags`) and kept in step with
//! every change to the database. Keyed by login in lower case, since the
//! mail server compares logins that way.

use std::collections::HashSet;
use std::sync::Mutex;

#[derive(Debug, Default)]
pub struct UserFlags {
    disabled: Mutex<HashSet<String>>,
    must_change: Mutex<HashSet<String>>,
}

fn key(login: &str) -> String {
    login.trim().to_lowercase()
}

fn set(set: &Mutex<HashSet<String>>, login: &str, on: bool) {
    let mut s = set.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        s.insert(key(login));
    } else {
        s.remove(&key(login));
    }
}

impl UserFlags {
    pub fn set_disabled(&self, login: &str, on: bool) {
        set(&self.disabled, login, on);
    }

    /// Disabled: no sign-in, no session restored.
    pub fn is_disabled(&self, login: &str) -> bool {
        self.disabled.lock().unwrap_or_else(|e| e.into_inner()).contains(&key(login))
    }

    pub fn set_must_change(&self, login: &str, on: bool) {
        set(&self.must_change, login, on);
    }

    /// Must choose a new password before using anything else.
    pub fn must_change(&self, login: &str) -> bool {
        self.must_change.lock().unwrap_or_else(|e| e.into_inner()).contains(&key(login))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_ignore_case() {
        let f = UserFlags::default();
        f.set_disabled("Carol@example.com", true);
        f.set_must_change("bob@example.com", true);
        assert!(f.is_disabled("carol@EXAMPLE.com") && !f.must_change("carol@example.com"));
        assert!(f.must_change("Bob@example.com") && !f.is_disabled("bob@example.com"));
        f.set_disabled("carol@example.com", false);
        assert!(!f.is_disabled("carol@example.com"));
    }
}
