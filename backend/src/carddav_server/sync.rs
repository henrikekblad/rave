//! Sync tokens without a change log: a token is a fingerprint of an address
//! book's state (each card's name and ETag), and the server keeps, in
//! memory, the states it handed tokens out for. A token whose state is kept
//! gives the changes since as the difference (cards added, changed and
//! removed: no tombstones needed). One that is not (the server restarted,
//! or it was evicted) is refused with `DAV:valid-sync-token` and the client
//! syncs again from the start (RFC 6578 §3.2), comparing ETags: it fetches
//! only what differs.
//!
//! The same fingerprint is the collection's `getctag`. States are kept per
//! user and book ([`PER_BOOK`]) and in all ([`MAX_ENTRIES`] cards).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use sha2::{Digest, Sha256};

/// A book's state: each card's ETag by name.
pub type State = BTreeMap<String, String>;

/// What sync tokens start with (then `<collection>/<fingerprint>`).
pub const TOKEN_PREFIX: &str = "https://rave/carddav-sync/";
/// States kept per user and address book.
pub const PER_BOOK: usize = 6;
/// Cards kept in all states together (about 100 bytes each).
pub const MAX_ENTRIES: usize = 300_000;

/// A state's fingerprint.
pub fn fingerprint(state: &State) -> String {
    let mut h = Sha256::new();
    for (name, etag) in state {
        h.update(name.as_bytes());
        h.update([0u8]);
        h.update(etag.as_bytes());
        h.update(*b"\n");
    }
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The token of a state of collection `coll`.
pub fn token(coll: &str, fp: &str) -> String {
    format!("{TOKEN_PREFIX}{coll}/{fp}")
}

/// The fingerprint in a token of collection `coll` (`None`: not one of its tokens).
pub fn parse_token<'a>(token: &'a str, coll: &str) -> Option<&'a str> {
    let (c, fp) = token.strip_prefix(TOKEN_PREFIX)?.rsplit_once('/')?;
    (c == coll && fp.len() == 24 && fp.bytes().all(|b| b.is_ascii_hexdigit())).then_some(fp)
}

type Key = (String, String, String);

#[derive(Default)]
struct Inner {
    states: std::collections::HashMap<Key, Arc<State>>,
    order: VecDeque<Key>,
    entries: usize,
}

impl Inner {
    fn remove(&mut self, at: usize) {
        if let Some(k) = self.order.remove(at)
            && let Some(s) = self.states.remove(&k)
        {
            self.entries -= s.len();
        }
    }
}

/// The states tokens were handed out for.
#[derive(Default)]
pub struct Snapshots {
    inner: Mutex<Inner>,
}

impl Snapshots {
    /// Keep `state` of `user`'s book `coll`; returns its fingerprint.
    pub fn keep(&self, user: &str, coll: &str, state: &State) -> String {
        let fp = fingerprint(state);
        let key = (user.to_string(), coll.to_string(), fp.clone());
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = g.order.iter().position(|k| *k == key) {
            // Seen again: the newest.
            if let Some(k) = g.order.remove(at) {
                g.order.push_back(k);
            }
            return fp;
        }
        g.entries += state.len();
        g.states.insert(key.clone(), Arc::new(state.clone()));
        g.order.push_back(key);
        // This book's oldest beyond PER_BOOK, then the oldest of all beyond MAX_ENTRIES.
        let mine: Vec<usize> = g.order.iter().enumerate().filter(|(_, k)| k.0 == user && k.1 == coll).map(|(i, _)| i).collect();
        if mine.len() > PER_BOOK {
            let drop = mine.len() - PER_BOOK;
            for at in mine.into_iter().take(drop).rev() {
                g.remove(at);
            }
        }
        while g.entries > MAX_ENTRIES && g.order.len() > 1 {
            g.remove(0);
        }
        fp
    }

    /// The state a token was handed out for, if it is still kept.
    pub fn get(&self, user: &str, coll: &str, fp: &str) -> Option<Arc<State>> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.states.get(&(user.to_string(), coll.to_string(), fp.to_string())).cloned()
    }
}

/// The server's.
pub fn global() -> &'static Snapshots {
    static S: OnceLock<Snapshots> = OnceLock::new();
    S.get_or_init(Snapshots::default)
}

/// The changes from `old` to `now`: names added or changed (in name order),
/// and names gone.
pub fn diff(old: &State, now: &State) -> (Vec<String>, Vec<String>) {
    let changed = now.iter().filter(|(n, e)| old.get(*n) != Some(*e)).map(|(n, _)| n.clone()).collect();
    let gone = old.keys().filter(|n| !now.contains_key(*n)).cloned().collect();
    (changed, gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(pairs: &[(&str, &str)]) -> State {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn tokens_and_diffs() {
        let s = st(&[("a.vcf", "1"), ("b.vcf", "2")]);
        let fp = fingerprint(&s);
        assert_eq!(fp.len(), 24);
        assert_eq!(fingerprint(&st(&[("b.vcf", "2"), ("a.vcf", "1")])), fp, "order does not matter");
        assert_ne!(fingerprint(&st(&[("a.vcf", "1"), ("b.vcf", "3")])), fp);
        let t = token("contacts", &fp);
        assert_eq!(parse_token(&t, "contacts"), Some(fp.as_str()));
        assert_eq!(parse_token(&t, "book-1"), None);
        assert_eq!(parse_token("https://rave/sync/contacts/5", "contacts"), None);
        let now = st(&[("a.vcf", "1"), ("b.vcf", "9"), ("c.vcf", "3")]);
        let old = st(&[("a.vcf", "1"), ("b.vcf", "2"), ("d.vcf", "4")]);
        assert_eq!(diff(&old, &now), (vec!["b.vcf".to_string(), "c.vcf".to_string()], vec!["d.vcf".to_string()]));
    }

    #[test]
    fn states_are_kept_per_book_and_evicted() {
        let snaps = Snapshots::default();
        let mut fps = Vec::new();
        for i in 0..(PER_BOOK + 2) {
            fps.push(snaps.keep("u", "contacts", &st(&[("a.vcf", &i.to_string())])));
        }
        assert!(snaps.get("u", "contacts", &fps[0]).is_none() && snaps.get("u", "contacts", &fps[1]).is_none(), "the oldest went");
        assert!(snaps.get("u", "contacts", &fps[2]).is_some() && snaps.get("u", "contacts", fps.last().unwrap()).is_some());
        assert!(snaps.get("v", "contacts", &fps[2]).is_none(), "another user's");
        // Kept again: no second copy, and it is the newest now.
        let again = snaps.keep("u", "contacts", &st(&[("a.vcf", "2")]));
        assert_eq!(again, fps[2]);
        snaps.keep("u", "contacts", &st(&[("x.vcf", "1")]));
        assert!(snaps.get("u", "contacts", &fps[2]).is_some(), "used lately, so not the one evicted");
    }
}
