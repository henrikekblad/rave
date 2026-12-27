//! Send read, starred and answered back to the source (#176): what changed
//! here on fetched mail goes to the other account after each fetch run (the
//! account's setting `flags_to_source`, off by default).
//!
//! - Rave fetches into its own mailbox; changes made at the source come
//!   here only with the account's other setting (`flags_in`). The state
//!   left at the source is noted (`flags_source`), so this STORE coming
//!   back as a change there is no change to bring here.
//! - What goes: read/unread (`\Seen`), starred/unstarred (`\Flagged`) and
//!   answered (`\Answered`, only ever added) of mail this account's ongoing
//!   fetch delivered here (or found here), changed here since the option was
//!   turned on. Never mail an import brought, never mail without a
//!   Message-ID. The state here is read from Rave's cache, so every way of
//!   changing it counts: Rave's views, bulk changes, filters, agents, and
//!   other mail apps connected to this mailbox (`db::fetch_flags` has the
//!   rules, turning it on included).
//! - Only the net change goes: marked read and unread again before the next
//!   run sends nothing; a message already in that state at the source is
//!   left as it is ("unchanged").
//! - Found at the source where it was fetched from (same folder, UID and
//!   UIDVALIDITY, and the same Message-ID); else by Message-ID in All Mail
//!   when the account has one (Gmail: archived or relabelled meanwhile; one
//!   message has the same flags in every label), else in the folder it was
//!   fetched from (renumbered). Exactly one message with that Message-ID
//!   and size must match: none ("gone") or several ("ambiguous") and
//!   nothing is sent for it, until it changes here again.
//! - How: `UID STORE +FLAGS.SILENT` / `-FLAGS.SILENT`, batched per folder
//!   and flag, at most `MAX_PER_RUN` messages a run (the rest next time).
//!   It is idempotent: a run cut off is simply sent again. A failure waits
//!   5 minutes, doubling to 6 hours, like mirrored deletions; the fetch
//!   itself goes on.
//! - A folder whose server refuses the STORE (`codes::REFUSED`: a tagged NO
//!   or BAD, for a read-only folder, an ACL or a full quota; not a server
//!   that limits us for now) keeps its messages' changes unsent; the other
//!   folders still go, then the run waits as for a failure. Refused
//!   `GIVE_UP` times in a row, the folder is given up: its changes are
//!   settled as refused without asking the server again, and the account's
//!   card says so (`FetchAccount::flags_refused`), until the option is
//!   turned off and on again.
//! - The Activity log has one entry per run that had something to send
//!   (kind `flags`), each change a row of its own.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::remote::{RemoteMeta, RemoteSession};
use super::{codes, now, FetchError, FetchService};
use crate::activity_log::status as log_status;
use crate::db;
use crate::db::fetch_accounts::FetchAccount;
use crate::db::fetch_flags::{mask, Candidate, ANSWERED, FLAGGED, FLAGS, SEEN};

/// The most messages looked at per run.
pub const MAX_PER_RUN: usize = 500;
/// UIDs per FETCH or STORE.
const CHUNK: usize = 100;
/// Refusals in a row after which a folder is no longer sent to.
pub const GIVE_UP: u32 = 3;
/// Waits after a failed run: doubling from the first to the last.
const RETRY_FIRST: i64 = 5 * 60;
const RETRY_MAX: i64 = 6 * 3600;

/// What a run did.
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct FlagsRun {
    /// Messages changed at the source.
    pub updated: u32,
    pub read: u32,
    pub unread: u32,
    pub starred: u32,
    pub unstarred: u32,
    pub answered: u32,
    /// Already in that state at the source.
    pub unchanged: u32,
    /// Not found at the source.
    pub gone: u32,
    /// Several messages at the source match: none was changed.
    pub ambiguous: u32,
    /// Looked at for the first time: their state here is the starting point.
    pub started: u32,
    /// More than `MAX_PER_RUN` to look at; the rest wait for the next run.
    pub capped: bool,
    /// Refused by the server (or in a folder given up): not changed there.
    pub refused: u32,
    /// Folders given up in this run (refused `GIVE_UP` times in a row).
    #[serde(skip)]
    pub stopped: Vec<String>,
}

/// The Activity log's entry of a run: what started it, and the entry once
/// written (a run with something to send).
pub struct LogCtx {
    pub trigger: &'static str,
    pub entry: Option<i64>,
    /// Messages changed so far.
    pub updated: u32,
    /// The entry's details when the run ended in a refusal to wait out
    /// (the counts so far); else `log_failure` notes only `updated`.
    details: Option<serde_json::Value>,
    watch: Option<crate::activity_log::Watch>,
}

impl LogCtx {
    pub fn new(trigger: &'static str) -> Self {
        LogCtx { trigger, entry: None, updated: 0, details: None, watch: None }
    }

    fn finished(&mut self) {
        if let Some(w) = self.watch.as_mut() {
            w.done();
        }
    }
}

/// A message to send, once found at the source.
struct Found<'a> {
    c: &'a Candidate,
    add: i64,
    remove: i64,
    uid: u32,
    meta: RemoteMeta,
}

async fn user_db<T: Send + 'static>(
    svc: &FetchService,
    user_hash: &str,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, FetchError> {
    db::pool::with_user_db(&svc.db, user_hash, f).await.map_err(|e| FetchError::new(codes::PROTOCOL, &e))
}

/// The policy in effect, as the Activity log keeps it.
fn policy(account: &FetchAccount) -> serde_json::Value {
    serde_json::json!({ "since": account.flags_since })
}

fn counts(r: &FlagsRun) -> serde_json::Value {
    serde_json::to_value(r).unwrap_or_default()
}

/// The account's folders at the source given up for refusing the changes
/// (`GIVE_UP` refusals in a row), by name.
pub fn given_up(account: &FetchAccount) -> Vec<String> {
    account.flags_refused.iter().filter(|(_, n)| **n >= GIVE_UP).map(|(f, _)| f.clone()).collect()
}

/// The entry's details: counts, policy, and the folders given up in the run.
fn details(r: &FlagsRun, account: &FetchAccount) -> serde_json::Value {
    let mut d = serde_json::json!({ "counts": counts(r), "policy": policy(account) });
    if !r.stopped.is_empty() {
        d["stopped"] = serde_json::json!(r.stopped);
    }
    d
}

/// A refusal of the STORE by the server, as opposed to one that limits us
/// for now (throttling, Gmail's limits), which is waited out like any failure.
fn is_refusal(e: &FetchError) -> bool {
    e.code == codes::REFUSED && !rave_mail::fetch::is_throttled(e) && !rave_mail::fetch::is_lockout(e)
}

/// The statuses of a change, as the Activity log lists them.
fn statuses(add: i64, remove: i64) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (bit, on, off) in [(SEEN, log_status::READ, log_status::UNREAD), (FLAGGED, log_status::STARRED, log_status::UNSTARRED), (ANSWERED, log_status::ANSWERED, "")] {
        if add & bit != 0 {
            out.push(on);
        }
        if remove & bit != 0 && !off.is_empty() {
            out.push(off);
        }
    }
    out
}

/// The run's state: the log rows and ledger rows done so far.
struct Progress<'a> {
    svc: &'a FetchService,
    user_hash: &'a str,
    account_id: i64,
    r: FlagsRun,
    /// Refusals in a row by folder (the account's `flags_refused`).
    refused: BTreeMap<String, u32>,
    /// A refusal in this run, not given up yet: the run ends with it, to be
    /// tried again after the usual wait.
    retry: Option<FetchError>,
}

impl Progress<'_> {
    /// Send the changes of messages found in the selected `folder`, then
    /// note them as sent.
    async fn send(&mut self, session: &mut dyn RemoteSession, folder: &str, found: Vec<Found<'_>>, log: &mut LogCtx) -> Result<(), FetchError> {
        use crate::activity_log as alog;
        if found.is_empty() {
            return Ok(());
        }
        // Only what the source does not have yet.
        let needed: Vec<(i64, i64)> = found
            .iter()
            .map(|f| {
                let there = mask(f.meta.flags.iter().map(String::as_str));
                (f.add & !there, f.remove & there)
            })
            .collect();
        // A folder given up is not asked again.
        let given_up = self.refused.get(folder).is_some_and(|n| *n >= GIVE_UP);
        let mut refusal = None;
        if !given_up {
            'send: for (bit, flag) in FLAGS {
                for add in [true, false] {
                    let uids: Vec<u32> = found
                        .iter()
                        .zip(&needed)
                        .filter(|(_, (a, r))| (if add { *a } else { *r }) & bit != 0)
                        .map(|(f, _)| f.uid)
                        .collect();
                    for chunk in uids.chunks(CHUNK) {
                        match session.store_flags(chunk, add, &[flag]).await {
                            Ok(()) => {}
                            Err(e) if is_refusal(&e) => {
                                refusal = Some(e);
                                break 'send;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
        }
        let refused = given_up || refusal.is_some();
        if let Some(e) = refusal {
            let n = self.refused.entry(folder.to_string()).or_default();
            *n += 1;
            let n = *n;
            self.save_refused().await?;
            if n >= GIVE_UP {
                tracing::warn!(account = self.account_id, folder = %folder, error = %e, "Other accounts: the source refuses read, starred and answered in a folder; no longer sent there");
                self.r.stopped.push(folder.to_string());
            } else {
                tracing::warn!(account = self.account_id, folder = %folder, error = %e, refusals = n, "Other accounts: the source refused read, starred and answered in a folder");
                self.retry = Some(e);
            }
        } else if !refused && self.refused.remove(folder).is_some() {
            self.save_refused().await?;
        }
        // Given up (before or now): settled as refused. Refused for now: left
        // unsent, to be tried again.
        let settle = self.refused.get(folder).is_some_and(|n| *n >= GIVE_UP);
        let mut rows = Vec::new();
        let mut sent = Vec::new();
        // The state left at the source, for bringing changes there here
        // (`flags_in`): Rave's own STORE is no change made there.
        let mut at_source = Vec::new();
        for (f, (add, remove)) in found.iter().zip(&needed) {
            let there = mask(f.meta.flags.iter().map(String::as_str));
            at_source.push((f.c.ledger_id, if refused { there } else { (there | add) & !remove }));
            if *add == 0 && *remove == 0 {
                sent.push((f.c.ledger_id, f.c.here));
                self.r.unchanged += 1;
                continue;
            }
            if refused {
                if settle {
                    sent.push((f.c.ledger_id, f.c.here));
                }
                self.r.refused += 1;
                rows.push(alog::message(log_status::REFUSED, Some(folder), None, &f.meta.subject, &f.meta.from, &f.meta.date, Some(&f.c.message_key)));
                continue;
            }
            sent.push((f.c.ledger_id, f.c.here));
            self.r.updated += 1;
            log.updated += 1;
            for status in statuses(*add, *remove) {
                match status {
                    log_status::READ => self.r.read += 1,
                    log_status::UNREAD => self.r.unread += 1,
                    log_status::STARRED => self.r.starred += 1,
                    log_status::UNSTARRED => self.r.unstarred += 1,
                    _ => self.r.answered += 1,
                }
                rows.push(alog::message(status, Some(folder), None, &f.meta.subject, &f.meta.from, &f.meta.date, Some(&f.c.message_key)));
            }
        }
        alog::add_messages(&self.svc.db, self.user_hash, log.entry, rows).await;
        user_db(self.svc, self.user_hash, move |c| {
            db::fetch_flags::set_sent(c, &sent).map_err(String::from)?;
            db::fetch_flags_in::note_source(c, &at_source).map_err(String::from)
        })
        .await
    }

    /// Note the folders' refusals on the account.
    async fn save_refused(&self) -> Result<(), FetchError> {
        let (id, refused) = (self.account_id, self.refused.clone());
        user_db(self.svc, self.user_hash, move |c| db::fetch_accounts::set_flags_refused(c, id, &refused).map_err(String::from)).await
    }

    /// Nothing is sent for these (not found, or not one message): their
    /// state here is noted as sent, so they wait until it changes again.
    async fn settle(&mut self, missed: Vec<(&Candidate, &'static str)>, log: &LogCtx) -> Result<(), FetchError> {
        use crate::activity_log as alog;
        if missed.is_empty() {
            return Ok(());
        }
        let mut rows = Vec::new();
        let mut sent = Vec::new();
        for (c, status) in missed {
            if status == log_status::AMBIGUOUS {
                self.r.ambiguous += 1;
            } else {
                self.r.gone += 1;
            }
            sent.push((c.ledger_id, c.here));
            rows.push(alog::message(status, Some(c.remote_folder.as_str()), None, "", "", "", Some(&c.message_key)));
        }
        alog::add_messages(&self.svc.db, self.user_hash, log.entry, rows).await;
        user_db(self.svc, self.user_hash, move |c| db::fetch_flags::set_sent(c, &sent).map_err(String::from)).await
    }
}

/// Send what changed here to the source, noting each in the ledger and the
/// Activity log (`log`; a failure is the caller's to log, see `log_failure`).
/// Touches the source only when there is something to send; the session's
/// selected folder changes.
pub async fn run(svc: &FetchService, user_hash: &str, account: &FetchAccount, session: &mut dyn RemoteSession, log: &mut LogCtx) -> Result<FlagsRun, FetchError> {
    use crate::activity_log::{self as alog, kind, outcome};
    let mut p = Progress { svc, user_hash, account_id: account.id, r: FlagsRun::default(), refused: BTreeMap::new(), retry: None };
    if !account.flags_to_source {
        return Ok(p.r);
    }
    // Turned on without a time (never by the settings): from now on.
    let since = account.flags_since.unwrap_or_else(now);
    let id = account.id;
    let candidates = user_db(svc, user_hash, move |c| db::fetch_flags::candidates(c, id, MAX_PER_RUN).map_err(String::from)).await?;
    p.r.capped = candidates.len() >= MAX_PER_RUN;
    let mut to_send: Vec<(&Candidate, i64, i64)> = Vec::new();
    let mut started = Vec::new();
    for c in &candidates {
        match c.change(since) {
            (0, 0) => started.push((c.ledger_id, c.here)),
            (add, remove) => to_send.push((c, add, remove)),
        }
    }
    p.r.started = started.len() as u32;
    if !started.is_empty() {
        user_db(svc, user_hash, move |c| db::fetch_flags::set_sent(c, &started).map_err(String::from)).await?;
    }
    if to_send.is_empty() {
        return Ok(p.r);
    }
    // As saved now: `account` may have been loaded before the last run.
    p.refused = user_db(svc, user_hash, move |c| Ok(db::fetch_accounts::get_account(c, id).map_err(String::from)?.map(|a| a.flags_refused).unwrap_or_default())).await?;

    {
        let mut entry = alog::account_entry(account, kind::FLAGS, log.trigger, outcome::RUNNING);
        entry.details = details(&p.r, account);
        log.entry = alog::record(&svc.db, user_hash, entry).await;
        log.watch = Some(alog::Watch::new(&svc.db, user_hash, log.entry));
    }
    let folders = session.list_folders().await?;
    let listed = |name: &str| folders.iter().any(|f| f.name == name && !f.has("\\Noselect"));
    let all = folders.iter().find(|f| f.has("\\All") && !f.has("\\Noselect")).map(|f| f.name.clone());

    // Where each was fetched from, by its UID there.
    let mut by_folder: BTreeMap<&str, Vec<(&Candidate, i64, i64)>> = BTreeMap::new();
    for t in &to_send {
        by_folder.entry(t.0.remote_folder.as_str()).or_default().push(*t);
    }
    let mut unfound: Vec<(&Candidate, i64, i64)> = Vec::new();
    for (folder, items) in by_folder {
        if !listed(folder) {
            unfound.extend(items);
            continue;
        }
        let selected = session.select(folder).await?;
        let (same, renumbered): (Vec<_>, Vec<_>) = items.into_iter().partition(|(c, _, _)| c.uid_validity == selected.uid_validity);
        unfound.extend(renumbered);
        let mut found = Vec::new();
        for chunk in same.chunks(CHUNK) {
            let uids: Vec<u32> = chunk.iter().map(|(c, _, _)| c.remote_uid).collect();
            let mut metas: HashMap<u32, RemoteMeta> = session.fetch_meta(&uids).await?.into_iter().map(|m| (m.uid, m)).collect();
            for &(c, add, remove) in chunk {
                match metas.remove(&c.remote_uid).filter(|m| m.message_id.as_deref() == Some(c.message_key.as_str())) {
                    Some(meta) => found.push(Found { c, add, remove, uid: c.remote_uid, meta }),
                    None => unfound.push((c, add, remove)),
                }
            }
        }
        p.send(session, folder, found, log).await?;
    }

    // Moved or renumbered at the source: by Message-ID, in All Mail when
    // there is one, else where it was fetched from.
    let mut by_lookup: BTreeMap<String, Vec<(&Candidate, i64, i64)>> = BTreeMap::new();
    for t in unfound {
        by_lookup.entry(all.clone().unwrap_or_else(|| t.0.remote_folder.clone())).or_default().push(t);
    }
    let mut missed: Vec<(&Candidate, &'static str)> = Vec::new();
    for (folder, items) in by_lookup {
        if !listed(&folder) {
            missed.extend(items.into_iter().map(|(c, _, _)| (c, log_status::GONE)));
            continue;
        }
        session.select(&folder).await?;
        let mut found = Vec::new();
        for (c, add, remove) in items {
            let uids = session.search_message_id(&c.message_key).await?;
            let metas = if uids.is_empty() { Vec::new() } else { session.fetch_meta(&uids).await? };
            let mut same: Vec<RemoteMeta> = metas
                .into_iter()
                .filter(|m| m.message_id.as_deref() == Some(c.message_key.as_str()) && (c.size == 0 || m.size == c.size))
                .collect();
            match same.len() {
                0 => missed.push((c, log_status::GONE)),
                1 => {
                    let meta = same.remove(0);
                    found.push(Found { c, add, remove, uid: meta.uid, meta });
                }
                _ => missed.push((c, log_status::AMBIGUOUS)),
            }
        }
        p.send(session, &folder, found, log).await?;
    }
    p.settle(missed, log).await?;

    if let Some(e) = p.retry.take() {
        // The changes refused stay unsent; the caller logs the wait.
        log.details = Some(details(&p.r, account));
        return Err(e);
    }
    alog::finish(&svc.db, user_hash, log.entry, alog::finish_from(Ok(()), log.updated > 0, details(&p.r, account))).await;
    log.finished();
    tracing::info!(
        account = account.id,
        updated = p.r.updated,
        unchanged = p.r.unchanged,
        gone = p.r.gone,
        ambiguous = p.r.ambiguous,
        refused = p.r.refused,
        "Other accounts: read, starred and answered sent to the source"
    );
    Ok(p.r)
}

/// The Activity log after a failed run: the entry it started (interrupted
/// when changes were confirmed before), else a failure of its own; with the
/// time it is tried again.
pub async fn log_failure(svc: &FetchService, user_hash: &str, account: &FetchAccount, log: &mut LogCtx, e: &FetchError, retry_at: Option<i64>) {
    use crate::activity_log::{self as alog, kind};
    if log.entry.is_some() {
        let details = log.details.take().unwrap_or_else(|| serde_json::json!({ "counts": { "updated": log.updated } }));
        let mut f = alog::finish_from(Err(e), log.updated > 0, details);
        f.retry_at = retry_at;
        alog::finish(&svc.db, user_hash, log.entry, f).await;
        log.finished();
    } else {
        let mut entry = alog::failed(alog::account_entry(account, kind::FLAGS, log.trigger, ""), e);
        entry.retry_at = retry_at;
        entry.details = serde_json::json!({ "policy": policy(account) });
        alog::record_failure(&svc.db, user_hash, entry).await;
    }
}

impl FetchService {
    /// After a fetch run on `session` (started by `trigger`): send read,
    /// starred and answered to the source when the account has that on and
    /// no failure is being waited out. Never fails the fetch; returns how
    /// many messages were changed there. The session's selected folder changes.
    pub async fn flags_after_fetch(&self, user_hash: &str, account: &FetchAccount, session: &mut dyn RemoteSession, trigger: &str) -> u32 {
        if !account.flags_to_source {
            return 0;
        }
        let key = (user_hash.to_string(), account.id);
        let at = now();
        let waited = match self.workers.flags_retry.lock().unwrap().get(&key) {
            Some((until, _)) if *until > at => return 0,
            Some(_) => true,
            None => false,
        };
        let trigger = match trigger {
            _ if waited => crate::activity_log::trigger::RETRY,
            crate::activity_log::trigger::MANUAL => crate::activity_log::trigger::MANUAL,
            crate::activity_log::trigger::SETTINGS => crate::activity_log::trigger::SETTINGS,
            _ => crate::activity_log::trigger::AUTO,
        };
        let mut log = LogCtx::new(trigger);
        match run(self, user_hash, account, session, &mut log).await {
            Ok(r) => {
                self.workers.flags_retry.lock().unwrap().remove(&key);
                r.updated
            }
            Err(e) => {
                let wait = {
                    let mut retry = self.workers.flags_retry.lock().unwrap();
                    let wait = retry.get(&key).map(|(_, w)| (w * 2).min(RETRY_MAX)).unwrap_or(RETRY_FIRST);
                    retry.insert(key, (at + wait, wait));
                    wait
                };
                tracing::warn!(account = account.id, error = %e, retry_in = wait, "Other accounts: sending read, starred and answered failed");
                log_failure(self, user_hash, account, &mut log, &e, Some(at + wait)).await;
                0
            }
        }
    }

    /// Forget a failure being waited out (tests).
    #[cfg(test)]
    pub fn flags_retry_now(&self, user_hash: &str, id: i64) {
        self.workers.flags_retry.lock().unwrap().remove(&(user_hash.to_string(), id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_change_is_a_status_and_answered_never_goes_away() {
        assert_eq!(statuses(SEEN | FLAGGED, 0), vec![log_status::READ, log_status::STARRED]);
        assert_eq!(statuses(ANSWERED, SEEN | FLAGGED | ANSWERED), vec![log_status::UNREAD, log_status::UNSTARRED, log_status::ANSWERED]);
        assert!(statuses(0, 0).is_empty());
    }
}
