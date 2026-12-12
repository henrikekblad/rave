//! Remove imported mail at the source (#36): after "Import the whole account",
//! move the originals of imported messages to the source's trash, a batch of
//! folders at a time, only after the user saw a preview and confirmed it.
//!
//! - Which messages: the account's import rows (`import`: appended here by the
//!   import; `local`: found here by it) whose copy here is in Rave's cache,
//!   outside the Trash, at about the same size, with a Message-ID no other
//!   imported message of the account has. Everything else stays at the
//!   source and is counted as skipped in the preview: not imported (failed,
//!   too large, drafts, deleted here before), no Message-ID (its copy here
//!   cannot be checked), ambiguous (two imported messages with one ID), not
//!   here (the copy here is gone, in the Trash, or another size).
//! - Preview: per folder here (where each copy is now), the verified and the
//!   skipped messages. It reads Rave's records only and changes nothing.
//! - Batch: the user picks folders and confirms (with the number previewed;
//!   a different number now means something changed, and nothing starts).
//!   The verified messages in those folders are queued (`cleanup_queued`),
//!   and only they: mail imported later, other folders and failed imports are
//!   never touched.
//! - Each message is checked at the source right before it is moved: the
//!   folder's UIDVALIDITY as at the import, the message at that UID with the
//!   same Gmail id (X-GM-MSGID), Message-ID and size, and a copy here that is
//!   the same message (sender, Date, about the size; `matching`). One that
//!   fails a check stays at the source ("skipped": changed, ambiguous, not
//!   here) and can be chosen again later; one no longer there is "gone".
//! - How: UID MOVE to the source's `\Trash` folder (Gmail: from All Mail, so
//!   every label goes; Gmail empties its trash after 30 days). Without a
//!   trash folder nothing is moved (the batch stops with an error): imported
//!   mail is never expunged outright. The copies here stay.
//! - Progress: each message's result is written right after its chunk was
//!   moved. A batch cut off (a dropped connection, a restart) goes on where it
//!   stood: what was moved but not recorded is no longer at the source and is
//!   recorded as gone, never moved twice. Stop ends the batch; what was not
//!   moved yet stays at the source.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use super::cleanup::cleanup_folders;
use super::import::is_lockout;
use super::matching::{own_addresses, same_message};
use super::remote::{GmailMeta, RemoteSession};
use super::{codes, now, FetchError, FetchService};
use crate::db;
use crate::db::fetch_accounts::FetchAccount;
use crate::db::import_cleanup::{self as ic, outcome, state, Batch, Preview, Refused};

/// Messages checked and moved at a time.
pub const CHUNK: usize = 100;
const BACKOFF_FIRST: i64 = 60;
const BACKOFF_MAX: i64 = 30 * 60;
const LOCKOUT_WAIT: i64 = 3600;

/// How a run of a batch ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done,
    Stopped,
    Failed(FetchError),
    /// Run again at this time (Unix seconds).
    Wait(i64),
}

/// The preview and the account's batch, if any.
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct View {
    pub preview: Preview,
    pub batch: Option<Batch>,
}

async fn dbq<T: Send + 'static>(
    svc: &FetchService,
    user: &str,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, FetchError> {
    db::pool::with_user_db(&svc.db, user, f).await.map_err(|e| FetchError::new(codes::PROTOCOL, &e))
}

/// What can go at the source, by folder here; changes nothing.
pub async fn view(svc: &FetchService, user: &str, id: i64) -> Result<View, FetchError> {
    svc.load_fetchable(user, id).await?;
    dbq(svc, user, move |c| Ok(View { preview: ic::preview(c, id)?, batch: ic::get(c, id)? })).await
}

/// One run of the account's batch: connect, check and move until it is done,
/// stopped or has to wait. `failures` counts failed runs in a row.
pub async fn run_once(svc: &FetchService, user: &str, id: i64, stop: &AtomicBool, failures: &mut u32) -> Outcome {
    let e = match run(svc, user, id, stop).await {
        Ok(o) => {
            *failures = 0;
            return o;
        }
        Err(e) => e,
    };
    let at = now();
    if e.is_auth() || e.code == codes::OWN_MAILBOX || e.code == codes::INVALID {
        tracing::warn!(account = id, error = %e, "Other accounts: removing imported mail at the source stopped");
        let text = e.to_string();
        let _ = dbq(svc, user, move |c| ic::finish(c, id, state::ERROR, Some(&text), at)).await;
        return Outcome::Failed(e);
    }
    let wait = if is_lockout(&e) {
        LOCKOUT_WAIT
    } else {
        *failures += 1;
        (BACKOFF_FIRST << (*failures - 1).min(5)).min(BACKOFF_MAX)
    };
    tracing::warn!(account = id, error = %e, wait_secs = wait, "Other accounts: removing imported mail at the source waits");
    let text = e.to_string();
    let _ = dbq(svc, user, move |c| ic::set_wait(c, id, Some(at + wait), Some(&text), at)).await;
    Outcome::Wait(at + wait)
}

async fn run(svc: &FetchService, user: &str, id: i64, stop: &AtomicBool) -> Result<Outcome, FetchError> {
    let batch = dbq(svc, user, move |c| ic::get(c, id)).await?;
    if batch.is_none_or(|b| b.state != state::RUNNING) || stop.load(Ordering::Relaxed) {
        return Ok(Outcome::Stopped);
    }
    let account = svc.load_fetchable(user, id).await?;
    let login = svc.login_for(user, &account).await?;
    let mut session = svc.connector.connect(&login).await?;
    let result = go(svc, user, &account, session.as_mut(), stop).await;
    session.logout().await;
    result
}

async fn go(svc: &FetchService, user: &str, account: &FetchAccount, session: &mut dyn RemoteSession, stop: &AtomicBool) -> Result<Outcome, FetchError> {
    let id = account.id;
    let folders = session.list_folders().await?;
    let (_, trash) = cleanup_folders(&folders);
    let Some(trash) = trash else {
        let e = FetchError::new(codes::NO_TRASH, "The account has no trash folder; imported mail is not deleted outright");
        let (text, at) = (e.to_string(), now());
        dbq(svc, user, move |c| ic::finish(c, id, state::ERROR, Some(&text), at)).await?;
        return Ok(Outcome::Failed(e));
    };
    {
        let t = trash.clone();
        dbq(svc, user, move |c| ic::set_trash(c, id, &t)).await?;
    }
    let listed: HashSet<String> = folders.iter().filter(|f| !f.has("\\Noselect")).map(|f| f.name.clone()).collect();
    let gmail = session.capabilities().await?.iter().any(|c| c == "X-GM-EXT-1");
    let own = own_addresses(svc, user, account).await;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(Outcome::Stopped);
        }
        let mut rows = dbq(svc, user, move |c| ic::next(c, id, CHUNK)).await?;
        if rows.is_empty() {
            let at = now();
            dbq(svc, user, move |c| ic::finish(c, id, state::DONE, None, at)).await?;
            return Ok(Outcome::Done);
        }
        // One source folder at a time.
        let folder = rows[0].remote_folder.clone();
        rows.retain(|r| r.remote_folder == folder);
        let mut results: Vec<(i64, &'static str)> = Vec::new();
        if folder == trash || !listed.contains(&folder) {
            results.extend(rows.iter().map(|r| (r.ledger_id, outcome::CHANGED)));
        } else {
            let selected = session.select(&folder).await?;
            let (same_numbers, renumbered): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.uid_validity == selected.uid_validity);
            results.extend(renumbered.iter().map(|r| (r.ledger_id, outcome::CHANGED)));
            let uids: Vec<u32> = same_numbers.iter().map(|r| r.remote_uid).collect();
            let metas: HashMap<u32, GmailMeta> = if uids.is_empty() {
                HashMap::new()
            } else if gmail {
                session.fetch_gmail_meta(&uids, false).await?.into_iter().map(|g| (g.meta.uid, g)).collect()
            } else {
                let metas = session.fetch_meta(&uids).await?;
                metas.into_iter().map(|m| (m.uid, GmailMeta { meta: m, msgid: None, thrid: None, labels: None })).collect()
            };
            let ids: Vec<String> = same_numbers.iter().filter_map(|r| r.message_id.clone()).collect();
            let copies = dbq(svc, user, move |c| ic::copies_outside_trash(c, &ids)).await?;
            let checks: Vec<(i64, String)> = same_numbers.iter().filter_map(|r| r.message_id.clone().map(|m| (r.ledger_id, m))).collect();
            let shared: HashSet<i64> = dbq(svc, user, move |c| {
                let mut out = HashSet::new();
                for (lid, mid) in &checks {
                    if ic::id_shared(c, id, *lid, mid)? {
                        out.insert(*lid);
                    }
                }
                Ok(out)
            })
            .await?;
            let no_one = HashSet::new();
            let mut to_move: Vec<(u32, i64)> = Vec::new();
            for r in &same_numbers {
                let Some(g) = metas.get(&r.remote_uid) else {
                    results.push((r.ledger_id, outcome::GONE));
                    continue;
                };
                let changed = (gmail && r.gm_msgid.is_some() && g.msgid.map(|m| m.to_string()) != r.gm_msgid)
                    || r.message_id.is_none()
                    || g.meta.message_id != r.message_id
                    || (r.size != 0 && r.size != g.meta.size);
                if changed {
                    results.push((r.ledger_id, outcome::CHANGED));
                    continue;
                }
                if shared.contains(&r.ledger_id) {
                    results.push((r.ledger_id, outcome::AMBIGUOUS));
                    continue;
                }
                // Appended by the import from this very message: its copy needs no
                // own-address rule. Found here by the import: as cleanup checks it.
                let own_rule = if r.result == db::fetch_import::result::IMPORT { &no_one } else { &own };
                let here = r.message_id.as_ref().and_then(|m| copies.get(m)).is_some_and(|c| same_message(&g.meta, c, own_rule, false));
                if !here {
                    results.push((r.ledger_id, outcome::NOT_HERE));
                    continue;
                }
                to_move.push((r.remote_uid, r.ledger_id));
            }
            if !to_move.is_empty() {
                // Not while the account's fetch (or the import) is at a message.
                let lock = svc.account_lock(user, id);
                let _one = lock.lock().await;
                let uids: Vec<u32> = to_move.iter().map(|(u, _)| *u).collect();
                session.move_to(&uids, &trash).await?;
                results.extend(to_move.iter().map(|(_, lid)| (*lid, outcome::MOVED)));
            }
        }
        let at = now();
        dbq(svc, user, move |c| ic::record(c, id, &results, at)).await?;
    }
}

/// A running batch: stopped through `stop` + `wake`.
pub struct Task {
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
    handle: tokio::task::JoinHandle<()>,
}

impl Task {
    pub fn abort(&self) {
        self.handle.abort();
    }
}

impl FetchService {
    /// Confirm a batch: move the originals of the verified imported messages
    /// in `folders` (here) to the source's trash, in the background.
    /// `expected` is the number the preview showed for them.
    pub async fn source_cleanup_start(self: &Arc<Self>, user: &str, id: i64, folders: Vec<String>, expected: u32) -> Result<u32, FetchError> {
        self.load_fetchable(user, id).await?;
        let at = now();
        let started = dbq(self, user, move |c| ic::start(c, id, &folders, expected, at)).await?;
        let n = match started {
            Ok(n) => n,
            Err(Refused::Busy) => return Err(FetchError::new(codes::SOURCE_CLEANUP_BUSY, "Imported mail of this account is being removed at the source already")),
            Err(Refused::Nothing) => return Err(FetchError::new(codes::SOURCE_CLEANUP_NOTHING, "Nothing in those folders can be removed at the source")),
            Err(Refused::Changed { now }) => {
                return Err(FetchError::new(codes::SOURCE_CLEANUP_CHANGED, "The imported mail changed since the preview; look again").with_detail(now.to_string()));
            }
        };
        self.workers.users.lock().unwrap().insert(user.to_string());
        if let Some(old) = self.workers.source_cleanups.lock().unwrap().remove(&(user.to_string(), id)) {
            old.abort();
        }
        self.ensure_source_cleanup(user, id);
        Ok(n)
    }

    /// Stop the account's batch: what was not moved yet stays at the source.
    pub async fn source_cleanup_stop(&self, user: &str, id: i64) -> Result<(), FetchError> {
        let at = now();
        dbq(self, user, move |c| match ic::get(c, id)? {
            Some(b) if b.state == state::RUNNING => ic::finish(c, id, state::STOPPED, None, at),
            _ => Ok(()),
        })
        .await?;
        if let Some(t) = self.workers.source_cleanups.lock().unwrap().get(&(user.to_string(), id)) {
            t.stop.store(true, Ordering::Relaxed);
            t.wake.notify_one();
        }
        Ok(())
    }

    /// Keep a task running for a running batch (also after a restart).
    pub(super) fn ensure_source_cleanup(self: &Arc<Self>, user: &str, id: i64) {
        let key = (user.to_string(), id);
        let mut tasks = self.workers.source_cleanups.lock().unwrap();
        if tasks.get(&key).is_some_and(|t| !t.handle.is_finished()) {
            return;
        }
        let (stop, wake) = (Arc::new(AtomicBool::new(false)), Arc::new(Notify::new()));
        let svc = Arc::clone(self);
        let (u, s, w) = (user.to_string(), Arc::clone(&stop), Arc::clone(&wake));
        let handle = tokio::spawn(async move { svc.source_cleanup_task(u, id, s, w).await });
        tasks.insert(key, Task { stop, wake, handle });
    }

    async fn source_cleanup_task(self: Arc<Self>, user: String, id: i64, stop: Arc<AtomicBool>, wake: Arc<Notify>) {
        let mut failures = 0u32;
        loop {
            if self.db.gate().is_closed(&user) || stop.load(Ordering::Relaxed) {
                return;
            }
            match run_once(&self, &user, id, &stop, &mut failures).await {
                Outcome::Wait(until) => {
                    let secs = (until - now()).clamp(1, 24 * 3600) as u64;
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(secs)) => {}
                        _ = wake.notified() => {}
                    }
                }
                _ => return,
            }
        }
    }
}
