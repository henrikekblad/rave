//! Snooze: a conversation is moved to the "Snoozed" folder and comes back to
//! the folder it was in, unread, at a set time, with a push notification.
//!
//! - Snoozing ([`snooze_messages`], for the web and AI agents) moves the messages on the IMAP server and
//!   records each one by Message-ID (UIDs change with every move) in the
//!   user's `snoozed_messages` table, with the folder to return to.
//! - Waking happens in the user's sync worker after each cycle
//!   ([`wake_due`]). The worker runs while a Rave window is open, and without
//!   one while the background watch holds the user's login: users with
//!   pending snoozes are watched like push or vacation users, and the watch's
//!   minute tick rings the worker as soon as a snooze is due (also right after
//!   a server restart, from the stored login). Without a stored login the
//!   snooze wakes at the next sync of the user's next session.
//! - A message moved or deleted out of the Snoozed folder by hand loses its
//!   snooze (see `db::snooze::cancel_for_uids`); one that is gone from the
//!   folder when its time comes is forgotten.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use dashmap::DashMap;

use crate::auth::session::SessionState;
use crate::db;
use crate::db::snooze::Snooze;
use crate::error::AppError;
use crate::imap::client::{ImapClient, ImapCredentials};
use crate::realtime::events::{EventBus, MailEvent};
use crate::app::AppServices;
use crate::messages::{build_creds, remove_from_search_index};
use crate::search::engine::SearchEngine;

/// Name of the folder snoozed mail waits in, when the user has none yet.
pub const FOLDER: &str = "Snoozed";

/// How long a woken message stays exempt from filter rules, the vacation
/// responder and new-mail notifications (it is not new mail).
const RETURNED_TTL: Duration = Duration::from_secs(30 * 60);

/// One wake-up at a time per user (the worker, and Unsnooze from a request).
static LOCKS: LazyLock<DashMap<String, Arc<tokio::sync::Mutex<()>>>> = LazyLock::new(DashMap::new);

/// Message-IDs per user that were just moved back, so the sync that finds
/// them in INBOX does not treat them as new mail.
static RETURNED: LazyLock<DashMap<String, HashMap<String, Instant>>> = LazyLock::new(DashMap::new);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub(crate) fn mark_returned(user_hash: &str, message_ids: impl IntoIterator<Item = String>) {
    let mut entry = RETURNED.entry(user_hash.to_string()).or_default();
    entry.retain(|_, at| at.elapsed() < RETURNED_TTL);
    for mid in message_ids {
        entry.insert(mid, Instant::now());
    }
}

/// Whether this message just came back from snooze (and is no new mail).
pub fn was_returned(user_hash: &str, message_id: Option<&str>) -> bool {
    let Some(mid) = message_id else { return false };
    RETURNED
        .get(user_hash)
        .and_then(|m| m.get(mid).map(|at| at.elapsed() < RETURNED_TTL))
        .unwrap_or(false)
}

/// The user's Snoozed folder from the cached folder list: one named
/// "Snoozed", at the top level or under any parent (`INBOX.Snoozed`).
pub fn find_folder(conn: &rusqlite::Connection) -> Option<String> {
    let folders = db::folders::get_all_folders(conn).ok()?;
    if let Some(f) = folders.iter().find(|f| f.name == FOLDER) {
        return Some(f.name.clone());
    }
    folders
        .iter()
        .find(|f| {
            let leaf = match f.delimiter.as_deref().and_then(|d| d.chars().next()) {
                Some(d) => f.name.rsplit(d).next().unwrap_or(&f.name),
                None => &f.name,
            };
            leaf.eq_ignore_ascii_case(FOLDER)
        })
        .map(|f| f.name.clone())
}

/// Which snoozes to wake.
pub enum Wake {
    /// Those whose time has come: back unread, with a notification.
    Due,
    /// These (Unsnooze, Undo): back as they are, without a notification.
    Now { snoozed_folder: String, message_ids: Vec<String> },
}

/// Snoozes that go back together: same Snoozed folder and destination.
fn group(snoozes: Vec<Snooze>) -> BTreeMap<(String, String), Vec<Snooze>> {
    let mut groups: BTreeMap<(String, String), Vec<Snooze>> = BTreeMap::new();
    for s in snoozes {
        groups.entry((s.snoozed_folder.clone(), s.original_folder.clone())).or_default().push(s);
    }
    groups
}

/// What the wake-up needs.
pub struct Ctx<'a> {
    pub user_hash: &'a str,
    pub creds: &'a ImapCredentials,
    pub imap_client: &'a dyn ImapClient,
    pub db_pool_manager: &'a db::pool::DbPoolManager,
    pub event_bus: &'a EventBus,
    pub search_engine: &'a Arc<SearchEngine>,
}

/// Move snoozed messages back. Returns how many were moved. Errors are
/// logged; what could not be moved stays snoozed and is tried again on the
/// next call.
pub async fn wake(ctx: Ctx<'_>, which: Wake) -> usize {
    let lock = LOCKS.entry(ctx.user_hash.to_string()).or_default().clone();
    let _one_at_a_time = lock.lock().await;
    let scheduled = matches!(which, Wake::Due);

    let snoozes = db::pool::with_user_db(ctx.db_pool_manager, ctx.user_hash, move |conn| match which {
        Wake::Due => db::snooze::due(conn, now()),
        Wake::Now { snoozed_folder, message_ids } => {
            let found = db::snooze::wake_now(conn, &snoozed_folder, &message_ids)?;
            db::snooze::get_many(conn, &snoozed_folder, &found)
        }
    })
    .await;
    let snoozes = match snoozes {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "Snooze: could not read the snoozes");
            return 0;
        }
    };
    if snoozes.is_empty() {
        return 0;
    }

    let mut moved_total = 0;
    for ((snoozed_folder, original_folder), rows) in group(snoozes) {
        moved_total += wake_group(&ctx, &snoozed_folder, &original_folder, rows, scheduled).await;
    }
    moved_total
}

async fn wake_group(ctx: &Ctx<'_>, snoozed_folder: &str, original_folder: &str, rows: Vec<Snooze>, scheduled: bool) -> usize {
    // Find each message in the Snoozed folder.
    let mut present: Vec<(Snooze, Vec<u32>)> = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    for s in rows {
        match ctx.imap_client.find_uids_by_message_id(ctx.creds, snoozed_folder, &s.message_id).await {
            Ok(uids) if uids.is_empty() => gone.push(s.message_id.clone()),
            Ok(uids) => present.push((s, uids)),
            Err(e) => {
                // The Snoozed folder was deleted: its snoozes went with it.
                let folder = snoozed_folder.to_string();
                let folder_gone = db::pool::with_user_db(ctx.db_pool_manager, ctx.user_hash, move |conn| {
                    if db::folders::get_folder(conn, &folder)?.is_some() {
                        return Ok::<_, String>(false);
                    }
                    conn.execute("DELETE FROM snoozed_messages WHERE snoozed_folder = ?1", [&folder])
                        .map_err(|e| e.to_string())?;
                    Ok(true)
                })
                .await
                .unwrap_or(false);
                if folder_gone {
                    tracing::info!("Snooze: the Snoozed folder is gone, its snoozes forgotten");
                } else {
                    tracing::warn!(error = %e, "Snooze: could not search the Snoozed folder, will retry");
                }
                return 0;
            }
        }
    }
    if !gone.is_empty() {
        tracing::info!(count = gone.len(), "Snooze: messages no longer in the Snoozed folder, forgotten");
        let folder = snoozed_folder.to_string();
        let _ = db::pool::with_user_db(ctx.db_pool_manager, ctx.user_hash, move |conn| {
            db::snooze::remove(conn, &folder, &gone)
        })
        .await;
    }
    if present.is_empty() {
        return 0;
    }

    let uids: Vec<u32> = present.iter().flat_map(|(_, u)| u.iter().copied()).collect();
    let message_ids: Vec<String> = present.iter().map(|(s, _)| s.message_id.clone()).collect();
    // Marked before they land, so a sync that finds them first neither takes
    // them for new mail nor archives them again (a muted conversation).
    mark_returned(ctx.user_hash, message_ids.iter().cloned());
    let mut dest = original_folder.to_string();
    let copied = match ctx.imap_client.move_message_bulk(ctx.creds, snoozed_folder, &uids, &dest).await {
        Ok(pairs) => pairs,
        // The folder it came from may have been deleted or renamed since.
        Err(e) if dest == "INBOX" => {
            tracing::warn!(error = %e, "Snooze: could not move messages back, will retry");
            return 0;
        }
        Err(e) => {
            tracing::warn!(error = %e, folder = %dest, "Snooze: could not move back, trying INBOX");
            dest = "INBOX".to_string();
            match ctx.imap_client.move_message_bulk(ctx.creds, snoozed_folder, &uids, &dest).await {
                Ok(pairs) => pairs,
                Err(e) => {
                    tracing::warn!(error = %e, "Snooze: could not move messages back, will retry");
                    return 0;
                }
            }
        }
    };

    mark_returned(ctx.user_hash, message_ids.iter().cloned());

    // Unread again, and the new UIDs for the notification's link: from the
    // server's COPYUID, or else found by Message-ID.
    let mut new_uid: HashMap<String, u32> = HashMap::new();
    let mut new_uids: Vec<u32> = Vec::new();
    for (s, old) in &present {
        let mapped: Option<Vec<u32>> = old.iter().map(|u| crate::imap::copyuid::lookup(&copied, *u)).collect();
        let found = match mapped {
            Some(found) => found,
            None => ctx.imap_client.find_uids_by_message_id(ctx.creds, &dest, &s.message_id).await.unwrap_or_default(),
        };
        if let Some(&uid) = found.iter().max() {
            new_uid.insert(s.message_id.clone(), uid);
            new_uids.extend(found);
        }
    }
    if scheduled
        && !new_uids.is_empty()
        && let Err(e) = ctx.imap_client.remove_flags_bulk(ctx.creds, &dest, &new_uids, &["\\Seen"]).await
    {
        tracing::warn!(error = %e, "Snooze: could not mark woken messages unread");
    }

    {
        let snoozed_folder = snoozed_folder.to_string();
        let dest = dest.clone();
        let message_ids = message_ids.clone();
        let uids = uids.clone();
        let result: Result<_, String> = db::pool::with_user_db(ctx.db_pool_manager, ctx.user_hash, move |conn| {
            db::snooze::remove(conn, &snoozed_folder, &message_ids)?;
            for uid in &uids {
                db::messages::delete_message(conn, &snoozed_folder, *uid)?;
            }
            db::folders::refresh_unread_count(conn, &snoozed_folder)?;
            db::folders::invalidate_folder_freshness(conn, &dest)?;
            Ok(())
        })
        .await;
        if let Err(e) = result {
            tracing::warn!(error = %e, "Snooze: could not update the cache after waking");
        }
    }
    // The moved copies are indexed again when their folder syncs.
    crate::messages::remove_from_search_index(ctx.search_engine, ctx.user_hash, snoozed_folder, uids.clone()).await;

    ctx.event_bus.publish(ctx.user_hash, MailEvent::FolderUpdated { folder: Some(snoozed_folder.to_string()) }).await;
    ctx.event_bus.publish(ctx.user_hash, MailEvent::FolderUpdated { folder: Some(dest.clone()) }).await;

    if scheduled && let Some(push) = crate::web_push::global() {
        // One notification per conversation.
        let mut seen_groups = std::collections::HashSet::new();
        for (s, _) in &present {
            if !seen_groups.insert(s.group_id.clone()) {
                continue;
            }
            let uid = new_uid.get(&s.message_id).copied();
            if let Err(e) = push.push_snoozed(ctx.user_hash, &s.group_id, &dest, uid, &s.subject).await {
                tracing::warn!(error = %e, "Snooze: push failed");
            }
        }
    }

    tracing::info!(count = uids.len(), scheduled, "Snooze: messages moved back");
    uids.len()
}

/// The sync worker's check after each cycle: wake what is due.
pub async fn wake_due(ctx: Ctx<'_>) -> usize {
    let user_hash = ctx.user_hash.to_string();
    let due = db::pool::with_user_db(ctx.db_pool_manager, &user_hash, |conn| Ok::<_, String>(db::snooze::has_due(conn, now())))
        .await
        .unwrap_or(false);
    if !due {
        return 0;
    }
    wake(ctx, Wake::Due).await
}

/// When a snooze is to wake: RFC 3339, UTC.
pub(crate) fn rfc3339(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn db_err(e: String) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

/// Parse the wake time; it must lie ahead.
pub(crate) fn parse_until(until: &str, now: i64) -> Result<i64, AppError> {
    let at = chrono::DateTime::parse_from_rfc3339(until)
        .map_err(|_| AppError::BadRequest("Invalid snooze time".to_string()))?
        .timestamp();
    if at <= now {
        return Err(AppError::BadRequest("The snooze time has already passed".to_string()));
    }
    Ok(at)
}

/// Where a new Snoozed folder goes: at the top level, or under INBOX on
/// servers that keep every folder there (`INBOX.Archive`, …).
fn new_folder_name(folders: &[db::folders::CachedFolder]) -> String {
    new_folder_named(folders, FOLDER)
}

/// Where a new folder `leaf` goes (the Snoozed folder, or an Archive Rave
/// makes): at the top level, or under INBOX on servers that keep every
/// folder there.
pub(crate) fn new_folder_named(folders: &[db::folders::CachedFolder], leaf: &str) -> String {
    let others: Vec<&db::folders::CachedFolder> = folders.iter().filter(|f| f.name != "INBOX").collect();
    if let Some(d) = folders.iter().find(|f| f.name == "INBOX").and_then(|f| f.delimiter.clone())
        && !others.is_empty()
        && others.iter().all(|f| f.name.starts_with(&format!("INBOX{d}")))
    {
        return format!("INBOX{d}{leaf}");
    }
    leaf.to_string()
}

/// What snoozing did: the folder the messages are in now (the Snoozed
/// folder, or theirs when they were snoozed again from there), their
/// Message-IDs (for Undo) and when they come back (RFC 3339, UTC).
pub(crate) struct Snoozed {
    pub folder: String,
    pub message_ids: Vec<String>,
    pub until: String,
}

/// When a snooze wakes, checked by [`check`].
#[derive(Clone, Copy)]
pub(crate) struct WakeAt {
    at: i64,
    now: i64,
}

/// A snooze's time and messages, checked before its folder is looked at:
/// the time must lie ahead, and there must be something to snooze.
pub(crate) fn check(until: &str, uids: &[u32]) -> Result<WakeAt, AppError> {
    let now = now();
    let at = parse_until(until, now)?;
    if uids.is_empty() {
        return Err(AppError::BadRequest("Nothing to snooze".to_string()));
    }
    Ok(WakeAt { at, now })
}

/// Snooze conversations in `folder` (one UID per conversation, the list
/// row; the whole conversation in that folder goes) until `wake`, for the
/// web (`POST /api/snooze`) and AI agents (`crate::mcp`). Not in a shared
/// mailbox. The Snoozed folder is made on first use; snoozed again from
/// there, only the time changes.
pub(crate) async fn snooze_messages(
    session: &SessionState,
    services: &AppServices,
    folder: &str,
    uids: &[u32],
    wake: WakeAt,
) -> Result<Snoozed, AppError> {
    let AppServices { imap_client, db_pool_manager, search_engine, event_bus, .. } = services;
    let WakeAt { at: until, now } = wake;
    let folder = folder.to_string();
    crate::shared_mailbox::personal_only(&folder)?;
    let creds = build_creds(session);

    // Each conversation's messages in the folder, and the Snoozed folder.
    let (threads, snoozed, folders) = db::pool::with_user_db(db_pool_manager, &session.user_hash, {
        let folder = folder.clone();
        let uids = uids.to_vec();
        move |conn| {
            let mut seen = HashSet::new();
            let mut threads = Vec::new();
            for uid in uids {
                if seen.contains(&uid) {
                    continue;
                }
                let members: Vec<db::snooze::Member> = db::snooze::conversation(conn, &folder, uid)?
                    .into_iter()
                    .filter(|m| seen.insert(m.uid))
                    .collect();
                if !members.is_empty() {
                    threads.push(members);
                }
            }
            Ok((threads, find_folder(conn), db::folders::get_all_folders(conn)?))
        }
    })
    .await
    .map_err(db_err)?;

    // Messages without a Message-ID could never be found again: left where they are.
    let mut rows: Vec<Snooze> = Vec::new();
    let mut uids: Vec<u32> = Vec::new();
    for members in &threads {
        let group_id = uuid::Uuid::new_v4().to_string();
        let subject = members.first().map(|m| m.subject.clone()).unwrap_or_default();
        for m in members {
            let Some(mid) = &m.message_id else { continue };
            uids.push(m.uid);
            rows.push(Snooze {
                message_id: mid.clone(),
                snoozed_folder: String::new(),
                original_folder: folder.clone(),
                wake_at: until,
                subject: subject.clone(),
                group_id: group_id.clone(),
            });
        }
    }
    if rows.is_empty() {
        return Err(AppError::BadRequest("This message cannot be snoozed (it has no Message-ID)".to_string()));
    }

    // Snoozed again from the Snoozed folder: only the time changes.
    if snoozed.as_deref() == Some(folder.as_str()) {
        let message_ids: Vec<String> = rows.iter().map(|r| r.message_id.clone()).collect();
        db::pool::with_user_db(db_pool_manager, &session.user_hash, {
            let folder = folder.clone();
            let message_ids = message_ids.clone();
            move |conn| {
                let existing = db::snooze::get_many(conn, &folder, &message_ids)?;
                let updated: Vec<Snooze> = rows
                    .into_iter()
                    .map(|mut r| {
                        let old = existing.iter().find(|e| e.message_id == r.message_id);
                        r.original_folder = old.map(|e| e.original_folder.clone()).unwrap_or_else(|| "INBOX".to_string());
                        if let Some(old) = old {
                            r.group_id = old.group_id.clone();
                        }
                        r.snoozed_folder = folder.clone();
                        r
                    })
                    .collect();
                db::snooze::add(conn, &updated, now)
            }
        })
        .await
        .map_err(|e| db_err(e.to_string()))?;
        return Ok(Snoozed { folder, message_ids, until: rfc3339(until) });
    }

    // Create (and subscribe) the Snoozed folder on first use.
    let snoozed = match snoozed {
        Some(f) => f,
        None => {
            let name = new_folder_name(&folders);
            if let Err(e) = imap_client.create_folder(&creds, &name).await {
                // It may exist without being in the cached list (not subscribed).
                tracing::info!(error = %e, "Snooze: creating the Snoozed folder failed, subscribing instead");
                imap_client
                    .subscribe_folder(&creds, &name, true)
                    .await
                    .map_err(|e| AppError::ServiceUnavailable(format!("Could not create the Snoozed folder: {e}")))?;
            }
            let delimiter = folders.iter().find(|f| f.name == "INBOX").and_then(|f| f.delimiter.clone());
            db::pool::with_user_db(db_pool_manager, &session.user_hash, {
                let name = name.clone();
                move |conn| db::folders::insert_folder_if_new(conn, &name, delimiter.as_deref(), "")
            })
            .await
            .map_err(|e| db_err(e.to_string()))?;
            name
        }
    };
    if snoozed == folder {
        return Err(AppError::BadRequest("Already snoozed".to_string()));
    }

    imap_client
        .move_message_bulk(&creds, &folder, &uids, &snoozed)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

    remove_from_search_index(search_engine, &session.user_hash, &folder, uids.clone()).await;

    let message_ids: Vec<String> = rows.iter().map(|r| r.message_id.clone()).collect();
    db::pool::with_user_db(db_pool_manager, &session.user_hash, {
        let folder = folder.clone();
        let snoozed = snoozed.clone();
        let uids = uids.clone();
        let user = session.user_hash.clone();
        move |conn| {
            let rows: Vec<Snooze> = rows.into_iter().map(|mut r| { r.snoozed_folder = snoozed.clone(); r }).collect();
            db::snooze::add(conn, &rows, now)?;
            crate::webhooks::note_left(conn, &user, &folder, &uids);
            for uid in &uids {
                db::messages::delete_message(conn, &folder, *uid)?;
            }
            db::folders::refresh_unread_count(conn, &folder)?;
            db::folders::invalidate_folder_freshness(conn, &snoozed)?;
            Ok(())
        }
    })
    .await
    .map_err(db_err)?;

    db_pool_manager.stats().add(&session.user_hash, crate::internal_stats::Key::Snoozed, message_ids.len() as u64);
    event_bus.publish(&session.user_hash, MailEvent::FolderUpdated { folder: Some(snoozed.clone()) }).await;

    Ok(Snoozed { folder: snoozed, message_ids, until: rfc3339(until) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(mid: &str, from: &str, to: &str) -> Snooze {
        Snooze {
            message_id: mid.into(),
            snoozed_folder: from.into(),
            original_folder: to.into(),
            wake_at: 0,
            subject: String::new(),
            group_id: "g".into(),
        }
    }

    #[test]
    fn groups_by_snoozed_and_original_folder() {
        let g = group(vec![s("a", "Snoozed", "INBOX"), s("b", "Snoozed", "Work"), s("c", "Snoozed", "INBOX")]);
        assert_eq!(g.len(), 2);
        assert_eq!(g[&("Snoozed".to_string(), "INBOX".to_string())].len(), 2);
    }

    #[test]
    fn returned_messages_are_not_new_mail() {
        mark_returned("u1", ["<a@x>".to_string()]);
        assert!(was_returned("u1", Some("<a@x>")));
        assert!(!was_returned("u1", Some("<b@x>")));
        assert!(!was_returned("u2", Some("<a@x>")));
        assert!(!was_returned("u1", None));
    }

    #[test]
    fn finds_a_nested_snoozed_folder() {
        let conn = crate::db::pool::open_test_db();
        db::folders::insert_folder_if_new(&conn, "INBOX", Some("."), "").unwrap();
        assert_eq!(find_folder(&conn), None);
        db::folders::insert_folder_if_new(&conn, "INBOX.Snoozed", Some("."), "").unwrap();
        assert_eq!(find_folder(&conn).as_deref(), Some("INBOX.Snoozed"));
        db::folders::insert_folder_if_new(&conn, "Snoozed", Some("."), "").unwrap();
        assert_eq!(find_folder(&conn).as_deref(), Some("Snoozed"));
    }

    fn folder(name: &str, delimiter: &str) -> db::folders::CachedFolder {
        db::folders::CachedFolder {
            name: name.to_string(),
            delimiter: Some(delimiter.to_string()),
            parent: None,
            flags: String::new(),
            is_subscribed: true,
            total_count: 0,
            unread_count: 0,
            uid_validity: 0,
            highest_modseq: 0,
        }
    }

    #[test]
    fn wake_time_must_lie_ahead() {
        let now = 1_765_000_000;
        assert!(parse_until("2025-12-06T07:00:00Z", now).is_ok());
        assert!(parse_until("2020-01-01T00:00:00Z", now).is_err());
        assert!(parse_until("tomorrow", now).is_err());
    }

    #[test]
    fn new_snoozed_folder_follows_the_server_layout() {
        assert_eq!(new_folder_name(&[folder("INBOX", "/"), folder("Archive", "/")]), "Snoozed");
        assert_eq!(new_folder_name(&[folder("INBOX", "."), folder("INBOX.Archive", ".")]), "INBOX.Snoozed");
        assert_eq!(new_folder_name(&[folder("INBOX", ".")]), "Snoozed");
    }
}
