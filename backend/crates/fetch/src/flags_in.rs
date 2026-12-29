//! Bring read, starred and answered changed at the source here (#176, the
//! other way of `flags`): after each fetch run, what changed at the other
//! account on mail its ongoing fetch delivered here is set on the copies here
//! too (the account's setting `flags_from_source`, off by default).
//!
//! - Where: All Mail when the server has CONDSTORE and a `\All` folder
//!   (Gmail: one message has the same flags under every label, so mail
//!   archived there counts too), else each folder the account fetched from.
//! - How changes are found: with CONDSTORE (RFC 7162) the folder's
//!   HIGHESTMODSEQ is noted the first time ("from now on"); later runs ask
//!   `CHANGEDSINCE` it, cost one SELECT when nothing changed, and read the
//!   flags and Message-ID of what did, the lowest mod-sequences first, at
//!   most `MAX_PER_RUN` a run (the mark moves to the last one done). More
//!   than `MAX_CHANGES` at once are not walked: the folder starts over from
//!   now (`skipped`). Without CONDSTORE the newest `SCAN_MAX` messages
//!   fetched in the last `SCAN_DAYS` days are scanned by UID, at most every
//!   `SCAN_EVERY` (every run when asked for: Fetch now); the first scan of a
//!   folder only takes the state there as the starting point for mail it
//!   knew nothing of yet.
//! - What comes (`db::fetch_flags_in::SourceRow::merge` has the rule): per
//!   flag, what differs from the state Rave last saw there (or, never seen,
//!   from what it was fetched with). Changed here too and not sent back yet
//!   (only while sending back is on): Rave wins, the change here goes to the
//!   source right after (`kept`). `\Answered` is only ever added. A message
//!   with no copy here (deleted, or in a folder not loaded yet) is left;
//!   with CONDSTORE, one fetched within `HOLD_FOR` holds the folder's mark
//!   just below its change, so a later run brings it once the sync here has
//!   cached it.
//! - How: `UID STORE` on every copy here outside Sent and the shared
//!   mailboxes (a team mailbox's copy of the same mail is the team's),
//!   wherever the user moved it (found by Message-ID in Rave's cache), with
//!   the user's own login here (none: the run waits for one), so every mail
//!   app on Rave's mailbox sees it; the cache, the folders' unread counts and the ledger
//!   are updated in the same step, so sending back sees nothing to send for
//!   it (no ping-pong), and the user's sync is woken to tell open views.
//! - Never mail an import brought; deletions at the source stay there (#64).
//! - A folder here whose server refuses the change (read-only, an ACL, a
//!   full quota) is left as it is (`refused`); the other folders still go.
//! - A failure waits 5 minutes, doubling to 6 hours; the fetch goes on.
//!   One Activity log entry (kind `flags_in`) per run that changed
//!   something here or failed, each change a row of its own.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use super::remote::{has_condstore, RemoteMeta, RemoteSession};
use super::{codes, now, FetchError, FetchService};
use crate::activity_log::{self as alog, kind, outcome, status as log_status};
use crate::db;
use crate::db::activity_log::MessageRow;
use crate::db::fetch_accounts::FetchAccount;
use crate::db::fetch_flags::{mask, ANSWERED, FLAGGED, FLAGS, SEEN};
use crate::db::fetch_flags_in::{changed_csv, CopyHere, Done, Mark, SourceRow};
use crate::imap::client::ImapCredentials;
use crate::imap::error::ImapError;

/// The most messages looked at per run.
pub const MAX_PER_RUN: usize = 500;
/// Changes since the last run beyond which a folder starts over from now.
pub const MAX_CHANGES: usize = 10_000;
/// Without CONDSTORE: how often, how far back and how many are scanned.
pub const SCAN_EVERY: i64 = 15 * 60;
pub const SCAN_DAYS: i64 = 30;
pub const SCAN_MAX: usize = 200;
/// UIDs per FETCH.
const CHUNK: usize = 100;
/// Waits after a failed run: doubling from the first to the last.
const RETRY_FIRST: i64 = 5 * 60;
const RETRY_MAX: i64 = 6 * 3600;
/// With CONDSTORE: how long after it was fetched a change at the source to
/// mail with no copy here yet holds the folder's mark back, so later runs
/// are told of it again. Fetched mail is missing from Rave's cache this
/// soon when the run comes before the sync here took it in: the run
/// follows the fetch that delivered it, or a filter filed it into a folder
/// the sync has not cached yet. Without a hold the mark moved past it and
/// `CHANGEDSINCE` never reported it again (read in Gmail's app, unread
/// here). Mail fetched longer ago and still not here is gone here (deleted,
/// only in Sent or a shared mailbox): holding for it would only make every
/// run read the same changes again.
pub const HOLD_FOR: i64 = 3600;

/// What a run did.
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct FlagsInRun {
    /// Messages changed here.
    pub updated: u32,
    pub read: u32,
    pub unread: u32,
    pub starred: u32,
    pub unstarred: u32,
    pub answered: u32,
    /// Changed at the source and here: kept as here (sent there next).
    pub kept: u32,
    /// Changed at the source, no copy here.
    pub not_here: u32,
    /// Changed at the source, every copy here in a folder whose server
    /// refused the change.
    pub refused: u32,
    /// Seen at the source for the first time: the starting point.
    pub started: u32,
    /// Folders that started over: too many changes at once.
    pub skipped: u32,
    /// More than `MAX_PER_RUN`: the rest wait for the next run.
    pub capped: bool,
    /// No login here to set them with: nothing was looked at.
    #[serde(skip)]
    pub no_login: bool,
}

async fn user_db<T: Send + 'static>(
    svc: &FetchService,
    user_hash: &str,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, FetchError> {
    db::pool::with_user_db(&svc.db, user_hash, f).await.map_err(|e| FetchError::new(codes::PROTOCOL, &e))
}

/// The server here refused or failed the change.
fn here_failed(e: &dyn std::fmt::Display) -> FetchError {
    FetchError::new(codes::DELIVERY_FAILED, "The mail server here did not take the change").with_detail(e.to_string())
}

/// A message seen at the source: its ledger row and what the source says.
struct Seen {
    row: SourceRow,
    meta: RemoteMeta,
}

/// The run's state.
struct Run<'a> {
    svc: &'a FetchService,
    user_hash: &'a str,
    account: &'a FetchAccount,
    creds: ImapCredentials,
    r: FlagsInRun,
    rows: Vec<MessageRow>,
    /// Messages still to look at in this run.
    budget: usize,
}

impl Run<'_> {
    /// Bring what changed at the source of `seen` here; `start`: those
    /// whose state there is new to Rave only take it as the starting point
    /// (a folder's first scan). Returns the UIDs there (of `seen`) whose
    /// change is waiting for a copy here (see `HOLD_FOR`).
    async fn apply(&mut self, seen: Vec<Seen>, start: bool) -> Result<Vec<u32>, FetchError> {
        let mut held = Vec::new();
        if seen.is_empty() {
            return Ok(held);
        }
        let since = self.account.flags_since.unwrap_or_else(now);
        let recent = now() - HOLD_FOR;
        let to_source = self.account.flags_to_source;
        let mut noted: Vec<(i64, i64)> = Vec::new();
        let mut todo = Vec::new();
        for s in seen {
            let there = mask(s.meta.flags.iter().map(String::as_str));
            if start && s.row.source.is_none() {
                noted.push((s.row.ledger_id, there));
                self.r.started += 1;
                continue;
            }
            let m = s.row.merge(there, since, to_source);
            if m.start {
                noted.push((s.row.ledger_id, there));
                self.r.started += 1;
            } else if s.row.here.is_none() {
                self.r.not_here += 1;
                if s.row.changed_there(there) && s.row.fetched_at >= recent {
                    held.push(s.meta.uid);
                }
            } else {
                if m.kept != 0 {
                    self.r.kept += 1;
                }
                if m.add | m.remove == 0 {
                    noted.push((s.row.ledger_id, there));
                } else {
                    todo.push((s, there, m));
                }
            }
        }
        if !noted.is_empty() {
            user_db(self.svc, self.user_hash, move |c| db::fetch_flags_in::note_source(c, &noted).map_err(String::from)).await?;
        }
        if todo.is_empty() {
            return Ok(held);
        }

        let keys: Vec<String> = todo.iter().map(|(s, _, _)| s.row.message_key.clone()).collect();
        let copies = user_db(self.svc, self.user_hash, move |c| db::fetch_flags_in::copies(c, &keys).map_err(String::from)).await?;
        // Per folder here, flag and way: the UIDs to set.
        let mut stores: BTreeMap<(String, &'static str, bool), Vec<u32>> = BTreeMap::new();
        let mut done = Vec::new();
        let mut changed = Vec::new();
        for (s, there, m) in &todo {
            let Some(cs) = copies.get(&s.row.message_key).filter(|c| !c.is_empty()) else {
                // Removed here between reading its state and its copies.
                self.r.not_here += 1;
                if s.row.fetched_at >= recent {
                    held.push(s.meta.uid);
                }
                continue;
            };
            let mut set = Vec::new();
            for c in cs {
                let has = mask(c.flags.split(','));
                let (add, remove) = (m.add & !has, m.remove & has);
                for (bit, flag) in FLAGS {
                    if add & bit != 0 {
                        stores.entry((c.folder.clone(), flag, true)).or_default().push(c.uid);
                    }
                    if remove & bit != 0 {
                        stores.entry((c.folder.clone(), flag, false)).or_default().push(c.uid);
                    }
                }
                if add | remove != 0 {
                    set.push(CopyHere { folder: c.folder.clone(), uid: c.uid, flags: changed_csv(&c.flags, add, remove) });
                }
            }
            let folder = cs[0].folder.clone();
            done.push(Done { ledger_id: s.row.ledger_id, sent: m.sent, source: *there, copies: set });
            changed.push((s, m.add, m.remove, folder));
        }
        let mut refused: BTreeSet<String> = BTreeSet::new();
        for ((folder, flag, add), uids) in &stores {
            if refused.contains(folder) {
                continue;
            }
            let local = &self.svc.local_imap;
            let r = if *add {
                local.add_flags_bulk(&self.creds, folder, uids, &[*flag]).await
            } else {
                local.remove_flags_bulk(&self.creds, folder, uids, &[*flag]).await
            };
            match r {
                Ok(()) => {}
                // The server here is down or takes the login no more: the
                // run fails and waits. Set here before but not noted: the
                // next run finds it so (the sync takes it into the cache
                // meanwhile), and nothing goes back.
                Err(e @ (ImapError::ConnectionFailed(_) | ImapError::AuthenticationFailed)) => return Err(here_failed(&e)),
                // This folder refused it (a tagged NO or BAD: a read-only
                // folder, an ACL, a full quota; or it was removed here
                // since the cache saw it): its copies are left as they are
                // and the other folders still go. Failing the run instead
                // stalled bringing anything here for the account, as every
                // retry met the same refusal.
                Err(e) => {
                    tracing::warn!(account = self.account.id, folder = %folder, error = %e, "Other accounts: the mail server here refused read, starred and answered in a folder");
                    refused.insert(folder.clone());
                }
            }
        }
        if !refused.is_empty() {
            // Only the copies set are noted; a message none of whose copies
            // was set is left (its ledger row too), as if not looked at.
            let mut kept_done = Vec::new();
            let mut kept_changed = Vec::new();
            for (mut d, c) in done.into_iter().zip(changed) {
                let had = d.copies.len();
                d.copies.retain(|x| !refused.contains(&x.folder));
                if had > 0 && d.copies.is_empty() {
                    self.r.refused += 1;
                    let (s, _, _, folder) = c;
                    self.rows.push(alog::message(log_status::REFUSED, Some(&folder), None, &s.meta.subject, &s.meta.from, &s.meta.date, Some(&s.row.message_key)));
                    continue;
                }
                kept_done.push(d);
                kept_changed.push(c);
            }
            done = kept_done;
            changed = kept_changed;
        }
        user_db(self.svc, self.user_hash, move |c| db::fetch_flags_in::note_done(c, &done).map_err(String::from)).await?;
        for (s, add, remove, folder) in changed {
            self.r.updated += 1;
            for (bit, on, off) in [(SEEN, log_status::READ, log_status::UNREAD), (FLAGGED, log_status::STARRED, log_status::UNSTARRED), (ANSWERED, log_status::ANSWERED, "")] {
                let status = if add & bit != 0 {
                    on
                } else if remove & bit != 0 && !off.is_empty() {
                    off
                } else {
                    continue;
                };
                match status {
                    log_status::READ => self.r.read += 1,
                    log_status::UNREAD => self.r.unread += 1,
                    log_status::STARRED => self.r.starred += 1,
                    log_status::UNSTARRED => self.r.unstarred += 1,
                    _ => self.r.answered += 1,
                }
                self.rows.push(alog::message(status, Some(&folder), None, &s.meta.subject, &s.meta.from, &s.meta.date, Some(&s.row.message_key)));
            }
        }
        if !stores.is_empty() {
            // The views open now hear of it from the sync (the server here
            // reports the change to it).
            super::delivered(self.user_hash);
        }
        Ok(held)
    }

    /// The messages of `uids` (in the selected folder) with their ledger
    /// rows, by Message-ID. One Message-ID on several messages there is
    /// left out (which one would it be).
    async fn seen_by_key(&mut self, session: &mut dyn RemoteSession, uids: &[u32]) -> Result<Vec<Seen>, FetchError> {
        let mut metas = Vec::new();
        for chunk in uids.chunks(CHUNK) {
            metas.extend(session.fetch_meta(chunk).await?);
        }
        let mut by_key: HashMap<String, Vec<RemoteMeta>> = HashMap::new();
        for m in metas {
            if let Some(id) = m.message_id.clone() {
                by_key.entry(id).or_default().push(m);
            }
        }
        by_key.retain(|_, v| v.len() == 1);
        let keys: Vec<String> = by_key.keys().cloned().collect();
        let id = self.account.id;
        let rows = user_db(self.svc, self.user_hash, move |c| db::fetch_flags_in::rows_by_key(c, id, &keys).map_err(String::from)).await?;
        Ok(rows.into_iter().filter_map(|row| Some(Seen { meta: by_key.remove(&row.message_key)?.pop()?, row })).collect())
    }

    /// CONDSTORE: what changed in the selected `folder` since its mark;
    /// `top` its HIGHESTMODSEQ now. Returns the mark to save.
    async fn changes(&mut self, session: &mut dyn RemoteSession, folder: &str, mark: Option<&Mark>, uid_validity: u32, top: u64) -> Result<Option<Mark>, FetchError> {
        let new = |modseq: u64| Mark { remote_folder: folder.to_string(), uid_validity, highest_modseq: modseq, scanned_at: None };
        let from = match mark {
            Some(m) if m.uid_validity == uid_validity && m.highest_modseq > 0 => m.highest_modseq,
            // First time, renumbered, or scanned before: from now on.
            _ => return Ok(Some(new(top))),
        };
        if top <= from {
            return Ok(None);
        }
        let mut changed = session.changed_since(from).await?;
        if changed.len() > MAX_CHANGES {
            tracing::info!(account = self.account.id, folder = %folder, changes = changed.len(), "Other accounts: too many changes at the source at once; read, starred and answered start over from now");
            self.r.skipped += 1;
            return Ok(Some(new(top)));
        }
        changed.sort_by_key(|(_, m)| *m);
        let (n, upto) = match changed.get(self.budget.max(1) - 1) {
            Some(&(_, last)) if changed.len() > self.budget => {
                self.r.capped = true;
                (changed.iter().take_while(|(_, m)| *m <= last).count(), last)
            }
            _ => (changed.len(), top),
        };
        let uids: Vec<u32> = changed[..n].iter().map(|(u, _)| *u).collect();
        self.budget = self.budget.saturating_sub(n);
        let seen = self.seen_by_key(session, &uids).await?;
        let held = self.apply(seen, false).await?;
        // A change waiting for its copy here: the mark stays just below it,
        // so the next run is told of it again (see `HOLD_FOR`).
        let hold = changed[..n].iter().filter(|(u, _)| held.contains(u)).map(|(_, m)| m - 1).min();
        Ok(Some(new(hold.map_or(upto, |h| h.min(upto)))))
    }

    /// No CONDSTORE: the newest mail fetched from the selected `folder`,
    /// by UID. Returns the mark to save, `None` when it is not due.
    async fn scan(&mut self, session: &mut dyn RemoteSession, folder: &str, mark: Option<&Mark>, uid_validity: u32, due: bool) -> Result<Option<Mark>, FetchError> {
        let at = now();
        let last = mark.filter(|m| m.uid_validity == uid_validity).and_then(|m| m.scanned_at);
        if !due && last.is_some_and(|t| at - t < SCAN_EVERY) {
            return Ok(None);
        }
        let (id, name, limit) = (self.account.id, folder.to_string(), SCAN_MAX.min(self.budget));
        let rows = user_db(self.svc, self.user_hash, move |c| db::fetch_flags_in::rows_to_scan(c, id, &name, uid_validity, at - SCAN_DAYS * 86400, limit).map_err(String::from)).await?;
        self.budget = self.budget.saturating_sub(rows.len());
        let mut by_uid: HashMap<u32, SourceRow> = rows.into_iter().map(|r| (r.remote_uid, r)).collect();
        let mut uids: Vec<u32> = by_uid.keys().copied().collect();
        uids.sort_unstable();
        let mut seen = Vec::new();
        for chunk in uids.chunks(CHUNK) {
            for meta in session.fetch_meta(chunk).await? {
                // The same message still: its UID and Message-ID.
                if let Some(row) = by_uid.remove(&meta.uid).filter(|r| meta.message_id.as_deref() == Some(r.message_key.as_str())) {
                    seen.push(Seen { row, meta });
                }
            }
        }
        // Every scan reads these again: nothing to hold.
        self.apply(seen, last.is_none()).await?;
        Ok(Some(Mark { remote_folder: folder.to_string(), uid_validity, highest_modseq: 0, scanned_at: Some(at) }))
    }
}

/// Bring what changed at the source here (see the module docs); `due`: scan
/// a server without CONDSTORE now (asked for). The session's selected folder
/// changes. The counts so far come back with a failure too.
pub async fn run(svc: &FetchService, user_hash: &str, account: &FetchAccount, session: &mut dyn RemoteSession, due: bool) -> (FlagsInRun, Vec<MessageRow>, Result<(), FetchError>) {
    let Some(creds) = svc.local_login(user_hash) else {
        return (FlagsInRun { no_login: true, ..FlagsInRun::default() }, Vec::new(), Ok(()));
    };
    let mut run = Run { svc, user_hash, account, creds, r: FlagsInRun::default(), rows: Vec::new(), budget: MAX_PER_RUN };
    let result = walk(&mut run, session, due).await;
    (run.r, run.rows, result)
}

async fn walk(run: &mut Run<'_>, session: &mut dyn RemoteSession, due: bool) -> Result<(), FetchError> {
    let id = run.account.id;
    let condstore = has_condstore(&session.capabilities().await?);
    let folders = session.list_folders().await?;
    let listed = |name: &str| folders.iter().any(|f| f.name == name && !f.has("\\Noselect"));
    let all = folders.iter().find(|f| f.has("\\All") && !f.has("\\Noselect")).map(|f| f.name.clone());
    let watched: Vec<String> = match all {
        Some(all) if condstore => vec![all],
        _ => user_db(run.svc, run.user_hash, move |c| db::fetch_flags_in::fetched_folders(c, id).map_err(String::from))
            .await?
            .into_iter()
            .filter(|f| listed(f))
            .collect(),
    };
    for folder in watched {
        if run.budget == 0 {
            run.r.capped = true;
            break;
        }
        let name = folder.clone();
        let mark = user_db(run.svc, run.user_hash, move |c| db::fetch_flags_in::get_mark(c, id, &name).map_err(String::from)).await?;
        let (selected, modseq) = session.select_condstore(&folder).await?;
        let next = match modseq {
            Some(top) => run.changes(session, &folder, mark.as_ref(), selected.uid_validity, top).await?,
            None => run.scan(session, &folder, mark.as_ref(), selected.uid_validity, due).await?,
        };
        if let Some(m) = next {
            user_db(run.svc, run.user_hash, move |c| db::fetch_flags_in::set_mark(c, id, &m).map_err(String::from)).await?;
        }
    }
    Ok(())
}

/// How a run ended, for the Activity log.
struct Ended<'a> {
    r: &'a FlagsInRun,
    rows: Vec<MessageRow>,
    error: Option<&'a FetchError>,
    /// When a failed run is tried again.
    retry_at: Option<i64>,
}

/// The Activity log of a run: an entry when it changed something here,
/// kept something or started a folder over, or failed.
async fn log_run(svc: &FetchService, user_hash: &str, account: &FetchAccount, trigger: &str, ended: Ended<'_>) {
    let Ended { r, rows, error, retry_at } = ended;
    let mut entry = alog::account_entry(account, kind::FLAGS_IN, trigger, outcome::OK);
    entry.details = serde_json::json!({ "counts": serde_json::to_value(r).unwrap_or_default() });
    match error {
        None if r.updated + r.kept + r.skipped + r.refused == 0 => {}
        None => {
            let id = alog::record(&svc.db, user_hash, entry).await;
            alog::add_messages(&svc.db, user_hash, id, rows).await;
        }
        Some(e) => {
            let mut entry = alog::failed(entry, e);
            entry.retry_at = retry_at;
            if rows.is_empty() {
                alog::record_failure(&svc.db, user_hash, entry).await;
            } else {
                entry.outcome = outcome::INTERRUPTED.into();
                let id = alog::record(&svc.db, user_hash, entry).await;
                alog::add_messages(&svc.db, user_hash, id, rows).await;
            }
        }
    }
}

impl FetchService {
    /// After a fetch run on `session` (started by `trigger`): bring read,
    /// starred and answered changed at the source here when the account has
    /// that on and no failure is being waited out. Never fails the fetch;
    /// returns how many messages were changed here. The session's selected
    /// folder changes.
    pub async fn flags_in_after_fetch(&self, user_hash: &str, account: &FetchAccount, session: &mut dyn RemoteSession, trigger: &str) -> u32 {
        use crate::activity_log::trigger as tr;
        if !account.flags_from_source {
            return 0;
        }
        let key = (user_hash.to_string(), account.id);
        let at = now();
        let waited = match self.workers.flags_in_retry.lock().unwrap().get(&key) {
            Some((until, _)) if *until > at => return 0,
            Some(_) => true,
            None => false,
        };
        let trigger = match trigger {
            _ if waited => tr::RETRY,
            tr::MANUAL => tr::MANUAL,
            tr::SETTINGS => tr::SETTINGS,
            _ => tr::AUTO,
        };
        let (r, rows, result) = run(self, user_hash, account, session, trigger == tr::MANUAL).await;
        match result {
            Ok(()) => {
                self.workers.flags_in_retry.lock().unwrap().remove(&key);
                if r.no_login {
                    tracing::debug!(account = account.id, "Other accounts: no login here to bring read, starred and answered with; waiting");
                } else if r.updated + r.kept + r.skipped + r.refused > 0 {
                    tracing::info!(account = account.id, updated = r.updated, kept = r.kept, not_here = r.not_here, refused = r.refused, skipped = r.skipped, "Other accounts: read, starred and answered brought from the source");
                }
                log_run(self, user_hash, account, trigger, Ended { r: &r, rows, error: None, retry_at: None }).await;
                r.updated
            }
            Err(e) => {
                let wait = {
                    let mut retry = self.workers.flags_in_retry.lock().unwrap();
                    let wait = retry.get(&key).map(|(_, w)| (w * 2).min(RETRY_MAX)).unwrap_or(RETRY_FIRST);
                    retry.insert(key, (at + wait, wait));
                    wait
                };
                tracing::warn!(account = account.id, error = %e, retry_in = wait, "Other accounts: bringing read, starred and answered from the source failed");
                log_run(self, user_hash, account, trigger, Ended { r: &r, rows, error: Some(&e), retry_at: Some(at + wait) }).await;
                r.updated
            }
        }
    }

    /// Forget a failure being waited out (tests).
    #[cfg(test)]
    pub fn flags_in_retry_now(&self, user_hash: &str, id: i64) {
        self.workers.flags_in_retry.lock().unwrap().remove(&(user_hash.to_string(), id));
    }
}
