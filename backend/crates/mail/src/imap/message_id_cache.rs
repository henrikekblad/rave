//! What [`RealImapClient`](super::client::RealImapClient) remembers for
//! looking up messages by Message-ID on a server that cannot search headers
//! (Stalwart, whose default search index has none): that the server cannot,
//! and each folder's Message-IDs it fetched to compare itself. Without it,
//! every lookup fetched the Message-IDs of the whole folder, and callers
//! look up hundreds in a row (a connected account's run, muting a thread).
//!
//! A folder's Message-IDs hold while its UIDVALIDITY, UIDNEXT and EXISTS are
//! what they were: any message added (also by Rave) raises UIDNEXT, any
//! removed lowers EXISTS. When only new messages came (UIDNEXT up, EXISTS up
//! by as many as came), just those are fetched; anything else fetches the
//! folder again.
//!
//! Bounds: a folder unused for [`IDLE`] is dropped, at most
//! [`FOLDERS_PER_LOGIN`] folders per login are kept (the least recently
//! used goes), and all folders together hold at most [`MAX_IDS`]
//! Message-IDs (some tens of MB at most); a larger folder is not kept and is
//! fetched at every lookup as before.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long "this server cannot search headers" is believed, so that an
/// administrator turning header indexing on is noticed within the hour.
pub const VERDICT_TTL: Duration = Duration::from_secs(60 * 60);
/// A folder's Message-IDs unused for this long are dropped.
pub const IDLE: Duration = Duration::from_secs(30 * 60);
/// Folders kept per login.
pub const FOLDERS_PER_LOGIN: usize = 8;
/// Message-IDs kept over all folders and logins.
pub const MAX_IDS: usize = 200_000;

/// A folder as EXAMINE reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderState {
    pub uid_validity: u32,
    pub uid_next: u32,
    pub exists: u32,
}

/// Which folder of which login on which server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FolderKey {
    /// `host:port`, lowercase: the header-search verdict is the server's.
    pub server: String,
    /// The login, lowercase.
    pub login: String,
    pub folder: String,
}

/// What the cache knows of a Message-ID in a folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Cached {
    /// The folder is unchanged: these are its UIDs (none: not there).
    Found(Vec<u32>),
    /// Only messages from this UID on are new: fetch them and [`MessageIdCache::add_new`].
    NewFrom(u32),
    /// Nothing usable: fetch the folder and [`MessageIdCache::store`].
    Unknown,
}

struct Entry {
    state: FolderState,
    /// Bare Message-ID (see `bare_message_id`) → UIDs.
    ids: HashMap<String, Vec<u32>>,
    used: Instant,
}

#[derive(Default)]
pub struct MessageIdCache {
    /// Server (`host:port`) → when it was found unable to search headers.
    no_header_search: Mutex<HashMap<String, Instant>>,
    folders: Mutex<HashMap<FolderKey, Entry>>,
}

impl MessageIdCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `server` was found unable to search headers within [`VERDICT_TTL`].
    pub fn cannot_search_headers(&self, server: &str) -> bool {
        let mut map = self.no_header_search.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(server) {
            Some(at) if at.elapsed() < VERDICT_TTL => true,
            Some(_) => {
                map.remove(server);
                false
            }
            None => false,
        }
    }

    pub fn mark_cannot_search_headers(&self, server: &str) {
        self.no_header_search.lock().unwrap_or_else(|e| e.into_inner()).insert(server.to_string(), Instant::now());
    }

    /// Whether the folder's Message-IDs are kept (whatever its state now).
    pub fn has_folder(&self, key: &FolderKey) -> bool {
        let folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        folders.get(key).is_some_and(|e| e.used.elapsed() < IDLE)
    }

    /// What is known of `wanted` (a bare Message-ID) in the folder, now in `state`.
    pub fn find(&self, key: &FolderKey, state: FolderState, wanted: &str) -> Cached {
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = folders.get_mut(key) else { return Cached::Unknown };
        let old = entry.state;
        let answer = if entry.used.elapsed() >= IDLE {
            Cached::Unknown
        } else if old == state {
            Cached::Found(entry.ids.get(wanted).cloned().unwrap_or_default())
        } else if old.uid_validity == state.uid_validity && state.uid_next > old.uid_next && state.exists > old.exists {
            Cached::NewFrom(old.uid_next)
        } else {
            Cached::Unknown
        };
        if answer == Cached::Unknown {
            folders.remove(key);
        } else {
            entry.used = Instant::now();
        }
        answer
    }

    /// Adds the messages fetched from UID `from` on (each fetched one with
    /// its Message-ID, if it has one; only UIDs from `from` on) to the folder
    /// kept at the state that answered [`Cached::NewFrom`]`(from)`, and
    /// answers for `wanted`. `None` when that no longer holds (another lookup
    /// changed it meanwhile, or messages were also removed so EXISTS does not
    /// add up): fetch the folder and [`store`](Self::store) it.
    pub fn add_new(&self, key: &FolderKey, state: FolderState, from: u32, fetched: Vec<(u32, Option<String>)>, wanted: &str) -> Option<Vec<u32>> {
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        let entry = folders.get_mut(key)?;
        if entry.state.uid_next != from || entry.state.uid_validity != state.uid_validity || entry.state.exists as usize + fetched.len() != state.exists as usize {
            folders.remove(key);
            return None;
        }
        for (uid, id) in fetched {
            if let Some(id) = id {
                entry.ids.entry(id).or_default().push(uid);
            }
        }
        entry.state = state;
        entry.used = Instant::now();
        let answer = entry.ids.get(wanted).cloned().unwrap_or_default();
        trim(&mut folders, &key.login);
        Some(answer)
    }

    /// Keeps the folder's Message-IDs (every message in it, with its
    /// Message-ID if it has one) at `state`, within the bounds.
    pub fn store(&self, key: FolderKey, state: FolderState, fetched: Vec<(u32, Option<String>)>) {
        let mut ids: HashMap<String, Vec<u32>> = HashMap::new();
        for (uid, id) in fetched {
            if let Some(id) = id {
                ids.entry(id).or_default().push(uid);
            }
        }
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        folders.remove(&key);
        if ids.len() > MAX_IDS {
            return;
        }
        let login = key.login.clone();
        folders.insert(key, Entry { state, ids, used: Instant::now() });
        trim(&mut folders, &login);
    }
}

/// Drops idle folders, then the least recently used of `login`'s beyond
/// [`FOLDERS_PER_LOGIN`], then the least recently used of all while more
/// than [`MAX_IDS`] Message-IDs are kept.
fn trim(folders: &mut HashMap<FolderKey, Entry>, login: &str) {
    folders.retain(|_, e| e.used.elapsed() < IDLE);
    let oldest = |folders: &HashMap<FolderKey, Entry>, of_login: bool| {
        folders.iter().filter(|(k, _)| !of_login || k.login == login).min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone())
    };
    while folders.keys().filter(|k| k.login == login).count() > FOLDERS_PER_LOGIN {
        let Some(k) = oldest(&*folders, true) else { break };
        folders.remove(&k);
    }
    while folders.values().map(|e| e.ids.len()).sum::<usize>() > MAX_IDS {
        let Some(k) = oldest(&*folders, false) else { break };
        folders.remove(&k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(login: &str, folder: &str) -> FolderKey {
        FolderKey { server: "mail.example.com:993".into(), login: login.into(), folder: folder.into() }
    }

    const STATE: FolderState = FolderState { uid_validity: 7, uid_next: 10, exists: 2 };

    #[test]
    fn an_unchanged_folder_answers_and_a_changed_one_does_not() {
        let cache = MessageIdCache::new();
        let k = key("alice@example.com", "INBOX");
        assert_eq!(cache.find(&k, STATE, "a@example.com"), Cached::Unknown);
        cache.store(k.clone(), STATE, vec![(4, Some("a@example.com".into())), (9, None)]);
        assert_eq!(cache.find(&k, STATE, "a@example.com"), Cached::Found(vec![4]));
        assert_eq!(cache.find(&k, STATE, "b@example.com"), Cached::Found(vec![]));
        // One message removed: fetched again.
        assert_eq!(cache.find(&k, FolderState { exists: 1, ..STATE }, "a@example.com"), Cached::Unknown);
        assert!(!cache.has_folder(&k));
    }

    #[test]
    fn new_messages_are_added_when_the_count_adds_up() {
        let cache = MessageIdCache::new();
        let k = key("alice@example.com", "INBOX");
        cache.store(k.clone(), STATE, vec![(4, Some("a@example.com".into())), (9, None)]);
        let now = FolderState { uid_next: 12, exists: 3, ..STATE };
        assert_eq!(cache.find(&k, now, "c@example.com"), Cached::NewFrom(10));
        assert_eq!(cache.add_new(&k, now, 10, vec![(11, Some("c@example.com".into()))], "c@example.com"), Some(vec![11]));
        assert_eq!(cache.find(&k, now, "a@example.com"), Cached::Found(vec![4]));
        // Two came but one went: EXISTS is up by one with two fetched.
        let later = FolderState { uid_next: 14, exists: 4, ..STATE };
        assert_eq!(cache.find(&k, later, "a@example.com"), Cached::NewFrom(12));
        assert_eq!(cache.add_new(&k, later, 12, vec![(12, None), (13, None)], "a@example.com"), None);
        assert!(!cache.has_folder(&k));
    }

    #[test]
    fn a_login_keeps_its_most_recent_folders() {
        let cache = MessageIdCache::new();
        for i in 0..=FOLDERS_PER_LOGIN {
            cache.store(key("alice@example.com", &format!("F{i}")), STATE, vec![]);
        }
        cache.store(key("bob@example.com", "INBOX"), STATE, vec![]);
        assert!(!cache.has_folder(&key("alice@example.com", "F0")));
        assert!(cache.has_folder(&key("alice@example.com", &format!("F{FOLDERS_PER_LOGIN}"))));
        assert!(cache.has_folder(&key("bob@example.com", "INBOX")));
    }

    #[test]
    fn the_verdict_is_per_server() {
        let cache = MessageIdCache::new();
        cache.mark_cannot_search_headers("mail.example.com:993");
        assert!(cache.cannot_search_headers("mail.example.com:993"));
        assert!(!cache.cannot_search_headers("imap.example.com:993"));
    }
}
