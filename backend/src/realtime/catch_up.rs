//! Bringing a user's cache up to date before reading it without a client
//! (#172). AI agents' `search_mail` and `list_folders` read Rave's cache and
//! search index, which only the sync worker writes, and the worker only runs
//! while a Rave window is open or the background watch holds the mailbox.
//! Mail delivered meanwhile (fetched from a connected account, sent by a
//! Sieve rule into a folder) was missing from them until a window opened.
//!
//! [`SyncWorkerManager::catch_up`] asks the server for the state of the
//! folders a read covers (IMAP STATUS: UIDVALIDITY, UIDNEXT, MESSAGES and
//! HIGHESTMODSEQ, which needs no SELECT) and compares it with what the last
//! cycle that brought the folder up to date saw ([`Seen`]): any difference
//! is news. (Before any cycle since the server started, it compares with
//! the cache the way a cycle does, [`is_behind`].) When the cache is
//! behind, it rings the user's sync worker (starting one with the given
//! login if none runs) and waits until a cycle begun after the ring has
//! brought every folder up to date, at most [`WAIT_AT_MOST`]; then, or on
//! the time limit, the caller reads the cache. The cycle goes on after a
//! time-out, so a later read finds the mail.
//!
//! Comparing with the cache itself would not do: older mail a cycle is
//! still filling in, or a deleted newest message on a server without
//! CONDSTORE, would make the cache look behind after every cycle, and every
//! read a forced cycle. Even so, a cycle begins at once for agents' reads
//! at most every [`FORCE_EVERY`] per user (as a window's keepalive does);
//! within it the worker is rung as for a keepalive and the read takes the
//! cache as it is.
//!
//! A login the mail server rejects is never tried by catch-up again: the
//! user's stored login is dropped and their agents suspended as when IDLE
//! is refused (`BackgroundWatch::login_rejected`), and reads take the cache
//! until another password is used or the user signs in again
//! ([`SyncWorkerManager::login_accepted`]). Retrying a stale password on
//! every read would earn Rave's address a ban (auth penalties, fail2ban)
//! for every user.
//!
//! Checks are debounced: a folder checked within [`CHECK_EVERY`] is not asked
//! about again, and nothing is asked while a cycle of the user's worker has
//! reconciled the folders within that time (a window or the background watch
//! keeps it current). Concurrent reads of the same folder do not wait for
//! each other: the first one checks, the rest read the cache as it is.
//! Only folders in the user's cache are checked and remembered (agents name
//! folders), and checks older than [`CHECK_EVERY`] are forgotten every
//! [`CHECK_EVERY`] at most, and all of a user's when their worker stops.

use std::time::{Duration, Instant};

use crate::db;
use crate::imap::client::{ImapCredentials, ImapError};
use crate::imap::types::FolderStatusExtended;
use crate::realtime::worker::SyncWorkerManager;

/// How long a check of a folder counts: no STATUS for it again before.
pub const CHECK_EVERY: Duration = Duration::from_secs(5);
/// The longest a read waits for the checks and the sync together.
pub const WAIT_AT_MOST: Duration = Duration::from_secs(5);
/// The longest folder name checked (an agent names the folder of
/// `get_message`; longer ones are not in the cache anyway).
const MAX_FOLDER_NAME: usize = 1024;
/// The least time between two cycles a read has begin at once, per user
/// (the keepalive gap of the worker, which these cycles skip).
pub const FORCE_EVERY: Duration = Duration::from_secs(20);

/// The time catch-up goes by. Tests stop it and move it on, so nothing
/// depends on how fast they run.
#[derive(Default)]
pub(crate) struct Clock {
    #[cfg(test)]
    stopped: std::sync::Mutex<Option<Instant>>,
}

impl Clock {
    pub(crate) fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(at) = *self.stopped.lock().unwrap_or_else(|e| e.into_inner()) {
            return at;
        }
        Instant::now()
    }

    /// Stop the clock (at now, or where it stands).
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        let mut at = self.stopped.lock().unwrap();
        at.get_or_insert_with(Instant::now);
    }

    /// Move the stopped clock on by `d` (stopping it first).
    #[cfg(test)]
    pub(crate) fn advance(&self, d: Duration) {
        let mut at = self.stopped.lock().unwrap();
        *at = Some(at.unwrap_or_else(Instant::now) + d);
    }
}

/// What [`SyncWorkerManager::catch_up`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatchUp {
    /// No login to ask the server with: the cache is read as it is.
    NoLogin,
    /// The mail server rejected the login (now, or on an earlier check
    /// with the same password): the cache is read as it is.
    LoginRejected,
    /// Checked or synced within [`CHECK_EVERY`]: nothing asked.
    Recent,
    /// The server has nothing the cache lacks.
    Current,
    /// The cache was behind and a sync cycle brought it up to date.
    Synced,
    /// The cache was behind, but a cycle began at once within
    /// [`FORCE_EVERY`]: the worker is rung without hurry, and the cache is
    /// read as it is.
    Throttled,
    /// Not done within [`WAIT_AT_MOST`]: the cache is read as it is.
    TimedOut,
    /// The cache was behind, but the user's sync worker was stopped (signed
    /// out, shut down) while it was waited for: the cache is read as it is.
    Stopped,
}

/// A folder's state in the cache, as a sync cycle compares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cached {
    pub uid_validity: u32,
    pub highest_modseq: u64,
    /// Messages cached.
    pub count: u32,
    /// The highest UID cached (0: none).
    pub max_uid: u32,
}

/// A folder's STATUS as the last cycle that brought it up to date saw it
/// (UNSEEN left out: the mod-sequence covers flags where the server has it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub uid_validity: u32,
    pub uid_next: u32,
    pub exists: u32,
    pub highest_modseq: u64,
}

impl From<&FolderStatusExtended> for Seen {
    fn from(s: &FolderStatusExtended) -> Self {
        Seen { uid_validity: s.uid_validity, uid_next: s.uid_next, exists: s.exists, highest_modseq: s.highest_modseq }
    }
}

/// Whether the server has news since the cache was last brought up to
/// date: STATUS differs from what that cycle saw (`seen`). Without such a
/// record (no cycle for the folder since the server started), by the cache
/// itself ([`is_behind`]).
pub(crate) fn has_news(seen: Option<Seen>, cached: &Cached, server: &FolderStatusExtended) -> bool {
    match seen {
        Some(seen) => seen != Seen::from(server),
        None => is_behind(cached, server),
    }
}

/// Whether the server has news the cache lacks, by the tests a sync cycle
/// makes (`run_sync_then`): another UIDVALIDITY; with CONDSTORE on both
/// sides, another HIGHESTMODSEQ or message count (new mail, flags,
/// deletions); without it, a UIDNEXT past the newest cached message (new
/// mail; flag changes and deletions on such a server wait for the next
/// cycle, as a full compare is no cheap check).
pub(crate) fn is_behind(cached: &Cached, server: &FolderStatusExtended) -> bool {
    if cached.uid_validity != 0 && server.uid_validity != cached.uid_validity {
        return true;
    }
    if server.highest_modseq > 0 && cached.highest_modseq > 0 {
        return server.highest_modseq != cached.highest_modseq || server.exists != cached.count;
    }
    server.uid_next > cached.max_uid.saturating_add(1)
}

impl SyncWorkerManager {
    /// Bring the user's cache of `folders` up to date with the server before
    /// it is read, as the module docs describe. `creds`: the user's login
    /// (`None`: nothing is asked, the cache is read as it is). Never fails:
    /// whatever goes wrong, the caller reads the cache.
    pub async fn catch_up(&self, user_hash: &str, creds: Option<ImapCredentials>, folders: &[String]) -> CatchUp {
        let Some(creds) = creds.filter(|c| !c.password.is_empty()) else {
            return CatchUp::NoLogin;
        };
        if self.rejected.get(user_hash).is_some_and(|d| *d == password_digest(&creds.password)) {
            return CatchUp::LoginRejected;
        }
        if self.user_closed(user_hash) || self.reconciled_within(user_hash, CHECK_EVERY) {
            return CatchUp::Recent;
        }
        let known = self.known_folders(user_hash, folders).await;
        let due = self.claim_checks(user_hash, &known);
        if due.is_empty() {
            return CatchUp::Recent;
        }
        match tokio::time::timeout(WAIT_AT_MOST, self.check_and_sync(user_hash, creds, &due)).await {
            Ok(done) => done,
            Err(_) => {
                tracing::debug!("Catch-up: not done in time, the cache is read as it is");
                CatchUp::TimedOut
            }
        }
    }

    /// Those of `folders` in the user's cache (once each): a folder the
    /// cache does not know is not synced by a cycle either, and is not
    /// remembered as checked.
    async fn known_folders(&self, user_hash: &str, folders: &[String]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for f in folders {
            if f.len() <= MAX_FOLDER_NAME && !names.contains(f) {
                names.push(f.clone());
            }
        }
        if names.is_empty() {
            return names;
        }
        db::pool::with_user_db(&self.db_pool_manager, user_hash, move |conn| {
            let mut known = Vec::with_capacity(names.len());
            for name in names {
                if db::folders::get_folder(conn, &name)?.is_some() {
                    known.push(name);
                }
            }
            Ok::<_, db::DbError>(known)
        })
        .await
        .unwrap_or_default()
    }

    /// Forget checks older than [`CHECK_EVERY`], at most once in that time.
    fn prune_checks(&self, now: Instant) {
        {
            let mut pruned = self.checks_pruned.lock().unwrap_or_else(|e| e.into_inner());
            if pruned.is_some_and(|at| now.saturating_duration_since(at) < CHECK_EVERY) {
                return;
            }
            *pruned = Some(now);
        }
        self.checked.retain(|_, at| now.saturating_duration_since(*at) < CHECK_EVERY);
    }

    /// The user's worker stopped (signed out, deleted): forget their checks.
    pub(super) fn forget_checks(&self, user_hash: &str) {
        self.checked.retain(|(user, _), _| user != user_hash);
    }

    /// How many checks are remembered, of every user.
    #[cfg(test)]
    pub(crate) fn checks_remembered(&self) -> usize {
        self.checked.len()
    }

    /// The folders not checked within [`CHECK_EVERY`], marked as checked now
    /// (before asking, so concurrent reads do not ask too).
    fn claim_checks(&self, user_hash: &str, folders: &[String]) -> Vec<String> {
        let now = self.clock.now();
        self.prune_checks(now);
        let mut due = Vec::new();
        for folder in folders {
            if due.contains(folder) {
                continue;
            }
            // The entry's lock is held from the look to the mark.
            let claimed = match self.checked.entry((user_hash.to_string(), folder.clone())) {
                dashmap::mapref::entry::Entry::Occupied(mut at) if now.saturating_duration_since(*at.get()) >= CHECK_EVERY => {
                    at.insert(now);
                    true
                }
                dashmap::mapref::entry::Entry::Occupied(_) => false,
                dashmap::mapref::entry::Entry::Vacant(at) => {
                    at.insert(now);
                    true
                }
            };
            if claimed {
                due.push(folder.clone());
            }
        }
        due
    }

    /// The server rejected `password`: catch-up does not try it again, and
    /// the stored login goes the way IDLE's does when it is refused.
    async fn login_rejected(&self, user_hash: &str, password: &str) {
        tracing::warn!("Catch-up: the mail server rejected the login; not asked again until another one is used");
        self.rejected.insert(user_hash.to_string(), password_digest(password));
        if let Some(watch) = crate::realtime::background::global() {
            watch.login_rejected(user_hash, password).await;
        }
    }

    /// The user signed in to Rave (their mail login works): catch-up may
    /// use a login it saw rejected again.
    pub fn login_accepted(&self, user_hash: &str) {
        self.rejected.remove(user_hash);
    }

    /// Whether a cycle may begin at once for a read now (none did within
    /// [`FORCE_EVERY`]); if so, marked as begun.
    fn claim_forced(&self, user_hash: &str) -> bool {
        let now = self.clock.now();
        let passes = self.passes_of(user_hash);
        let mut at = passes.forced_at.lock().unwrap_or_else(|e| e.into_inner());
        if at.is_some_and(|at| now.saturating_duration_since(at) < FORCE_EVERY) {
            return false;
        }
        *at = Some(now);
        true
    }

    async fn check_and_sync(&self, user_hash: &str, creds: ImapCredentials, folders: &[String]) -> CatchUp {
        let names = folders.to_vec();
        let cached = db::pool::with_user_db(&self.db_pool_manager, user_hash, move |conn| {
            let mut out = Vec::new();
            for name in names {
                // A folder the cache does not know is not synced by a cycle either.
                let Some(f) = db::folders::get_folder(conn, &name)? else { continue };
                let count = db::messages::count_messages(conn, &name).unwrap_or(0);
                let max_uid = db::messages::max_uid(conn, &name).unwrap_or(0);
                out.push((name, Cached { uid_validity: f.uid_validity, highest_modseq: f.highest_modseq, count, max_uid }));
            }
            Ok::<_, db::DbError>(out)
        })
        .await
        .unwrap_or_default();
        let passes = self.passes_if_any(user_hash);
        for (folder, cached) in cached {
            let status = match self.imap_client.folder_status_extended(&creds, &folder).await {
                Ok(s) => s,
                Err(ImapError::AuthenticationFailed) => {
                    self.login_rejected(user_hash, &creds.password).await;
                    return CatchUp::LoginRejected;
                }
                Err(e) => {
                    tracing::debug!(folder = %folder, error = %e, "Catch-up: STATUS failed");
                    continue;
                }
            };
            if has_news(passes.as_ref().and_then(|p| p.seen(&folder)), &cached, &status) {
                // One cycle brings every folder up to date: the rest need no STATUS.
                if !self.claim_forced(user_hash) {
                    tracing::debug!(folder = %folder, "Catch-up: the cache is behind, a cycle began just now");
                    let bell = self.ensure_worker(user_hash.to_string(), creds);
                    bell.notify_one();
                    return CatchUp::Throttled;
                }
                tracing::debug!(folder = %folder, "Catch-up: the cache is behind, syncing first");
                return if self.sync_now(user_hash, creds).await { CatchUp::Synced } else { CatchUp::Stopped };
            }
        }
        CatchUp::Current
    }
}

fn password_digest(password: &str) -> Vec<u8> {
    use sha2::Digest;
    sha2::Sha256::digest(password.as_bytes()).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(uid_validity: u32, exists: u32, uid_next: u32, highest_modseq: u64) -> FolderStatusExtended {
        FolderStatusExtended { uid_validity, exists, uid_next, unseen: 0, highest_modseq }
    }

    #[test]
    fn behind_as_a_sync_cycle_sees_it() {
        let plain = Cached { uid_validity: 7, highest_modseq: 0, count: 3, max_uid: 3 };
        assert!(!is_behind(&plain, &server(7, 3, 4, 0)), "nothing new");
        assert!(is_behind(&plain, &server(7, 4, 5, 0)), "new mail");
        assert!(is_behind(&plain, &server(8, 3, 4, 0)), "UIDVALIDITY changed");
        // Without CONDSTORE a deletion is no cheap news (and the mock servers
        // of other tests report no messages at all).
        assert!(!is_behind(&plain, &server(7, 0, 1, 0)));

        let condstore = Cached { uid_validity: 7, highest_modseq: 50, count: 3, max_uid: 3 };
        assert!(!is_behind(&condstore, &server(7, 3, 4, 50)));
        assert!(is_behind(&condstore, &server(7, 3, 4, 51)), "flags changed");
        assert!(is_behind(&condstore, &server(7, 2, 4, 50)), "a message went");
        // The newest message was deleted long ago: UIDNEXT stays ahead, but
        // the mod-sequence says nothing changed.
        assert!(!is_behind(&Cached { max_uid: 2, count: 2, ..condstore }, &server(7, 2, 4, 50)));
    }

    #[test]
    fn news_is_what_differs_from_the_last_cycle() {
        // With CONDSTORE, older mail still loading (3 of 5 cached): the cache
        // looks behind, but the server has nothing since the cycle.
        let loading = Cached { uid_validity: 7, highest_modseq: 50, count: 3, max_uid: 5 };
        let now = server(7, 5, 6, 50);
        assert!(is_behind(&loading, &now));
        assert!(!has_news(Some(Seen::from(&now)), &loading, &now));
        assert!(has_news(Some(Seen::from(&now)), &loading, &server(7, 5, 6, 51)), "flags changed");
        assert!(has_news(Some(Seen::from(&now)), &loading, &server(7, 6, 7, 52)), "new mail");

        // Without CONDSTORE, the newest message deleted (or every one): UIDNEXT
        // stays past the newest cached for good.
        let emptied = Cached { uid_validity: 7, highest_modseq: 0, count: 0, max_uid: 0 };
        let now = server(7, 0, 4, 0);
        assert!(is_behind(&emptied, &now));
        assert!(!has_news(Some(Seen::from(&now)), &emptied, &now));
        assert!(has_news(Some(Seen::from(&now)), &emptied, &server(7, 1, 5, 0)), "new mail");
        assert!(has_news(Some(Seen::from(&now)), &emptied, &server(8, 0, 1, 0)), "UIDVALIDITY changed");

        // No cycle yet: the cache is compared.
        assert!(has_news(None, &emptied, &now));
    }
}
