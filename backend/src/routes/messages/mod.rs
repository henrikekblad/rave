use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};

pub mod invite;
pub mod inline_image;
pub mod unsubscribe;
pub mod office_preview;
pub mod heic_preview;
pub mod attachment_thumb;
pub mod raw;
pub mod mbox;
pub mod sender_trust;
pub(crate) use crate::messages::types;
use types::*;
pub(crate) use crate::messages::access::{build_creds, cipher_for, folder_for, folder_to_change, may_change, may_read, may_set_flags, validate_flags};
pub(crate) use crate::messages::attachment::fetch_attachment;
pub(crate) use crate::messages::cache::{attachment_content_type, remove_from_search_index, thread_message, upsert_and_index_headers};

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::db::folders::UpsertFolderParams;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::ImapClient;
use crate::search::engine::SearchEngine;
use crate::db::{DbContext, DbResult};

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// How many seconds a folder's message cache is considered fresh.
const FOLDER_MESSAGES_TTL_SECS: u32 = 30;

/// Result of the pre-IMAP cache check in `list_messages`.
struct InitialFolderCheck {
    folder_fresh: bool,
    cached_uid_validity: u32,
    cached_count: u32,
    folder_invalidated: bool,
}

/// What `list_messages` should do after the post-IMAP-status DB update, once
/// it knows whether a sync is needed and (if so) which kind.
enum SyncOutcome {
    /// No cached messages at all: caller should fetch recent headers via IMAP
    /// and then call `finish_cold_start_sync`.
    ColdStart,
    /// Some cached data exists; the sync worker was poked to catch up.
    StalePoke,
    /// Cache is already up to date.
    NoSyncNeeded,
}

/// `GET /api/folders/:folder/messages?page=0&per_page=50`
///
/// Returns paginated messages using a cache-first strategy:
/// 1. If the folder was synced within `FOLDER_MESSAGES_TTL_SECS`, serve from cache.
/// 2. If it has cached mail, serve that too and wake the sync worker, whose
///    changes reach the client over the WebSocket.
/// 3. Otherwise (never loaded, invalidated, or `refresh=true`) do a lightweight
///    IMAP SELECT to check for new messages and sync only what's new first.
pub async fn list_messages(
    Extension(session): Extension<SessionState>,
    services: super::AppServices,
    Path(folder_id): Path<FolderId>,
    Query(query): Query<ListMessagesQuery>,
) -> Result<Response, AppError> {
    let super::AppServices {
        imap_client,
        search_engine,
        sync_worker_manager,
        db_pool_manager,
        ..
    } = services;
    let folder = folder_for(&session, &folder_id)?;
    // Checked here so a bad value is a 400 (list_filter reads them again).
    query.date_range()?;
    query.list_source()?;
    query.list_tab()?;
    query.list_assigned()?;
    query.list_section()?;
    query.list_except()?;
    let mut syncing = false;

    // Check the cache and, if the folder isn't fresh, gather what we need to
    // decide whether/how to sync. Kept in its own pooled connection block
    // since the IMAP round-trip below can't happen while holding a connection.
    let initial = {
        let folder = folder.clone();
        let refresh = query.refresh;
        db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            let folder_fresh = !refresh && db::folders::is_folder_fresh(conn, &folder, FOLDER_MESSAGES_TTL_SECS)?;
            if folder_fresh {
                return Ok(InitialFolderCheck {
                    folder_fresh: true,
                    cached_uid_validity: 0,
                    cached_count: 0,
                    folder_invalidated: false,
                });
            }

            let cached_folder = db::folders::get_folder(conn, &folder)?;
            let cached_uid_validity = cached_folder.as_ref().map(|f| f.uid_validity).unwrap_or(0);

            // Ensure the folder exists in the folders table (for FK constraint).
            if cached_folder.is_none() {
                db::folders::upsert_folder(conn, UpsertFolderParams { name: &folder, delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 0, highest_modseq: 0 })?;
            }

            let cached_count = db::messages::count_messages(conn, &folder)?;
            let folder_invalidated = db::folders::is_folder_messages_invalidated(conn, &folder).unwrap_or(false);

            Ok(InitialFolderCheck {
                folder_fresh: false,
                cached_uid_validity,
                cached_count,
                folder_invalidated,
            })
        })
        .await
        .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?
    };

    // A folder with cached mail is served from the cache at once; the sync
    // worker checks the server (STATUS, new mail, flags, expunges, UIDVALIDITY)
    // and announces changes over the WebSocket, which refetches the list.
    // Waiting for an IMAP round trip here held up every folder switch. A
    // folder never loaded, invalidated, or explicitly refreshed still syncs
    // before answering.
    let serve_cached = !initial.folder_fresh
        && !query.refresh
        && initial.cached_count > 0
        && initial.cached_uid_validity != 0
        && !initial.folder_invalidated;
    if serve_cached {
        let creds = build_creds(&session);
        sync_worker_manager
            .ensure_worker(session.user_hash.clone(), creds)
            .notify_one();
    } else if !initial.folder_fresh {
        let creds = build_creds(&session);

        // Do a lightweight IMAP SELECT to get folder status.
        let status = imap_client
            .folder_status(&creds, &folder)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

        tracing::info!(
            folder = %folder,
            cached_uid_validity = initial.cached_uid_validity,
            imap_uid_validity = status.uid_validity,
            cached_count = initial.cached_count,
            imap_exists = status.exists,
            "list_messages: folder status check"
        );

        let needs_full_sync = initial.cached_uid_validity != 0
            && initial.cached_uid_validity != status.uid_validity;

        // Apply the UIDVALIDITY/no-sync-needed bookkeeping and figure out
        // which sync path to take. The cold-start path needs another IMAP
        // round-trip before it can finish writing, so it's completed outside
        // this connection block.
        let outcome = {
            let folder = folder.clone();
            db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                if needs_full_sync {
                    tracing::info!(folder = %folder, "UIDVALIDITY changed, clearing cache");
                    db::messages::delete_folder_messages(conn, &folder)?;
                }

                let needs_sync = needs_full_sync
                    || initial.cached_count == 0
                    || status.exists != initial.cached_count
                    || initial.folder_invalidated;

                if !needs_sync {
                    // No sync needed but still update the timestamp so TTL resets.
                    db::folders::update_folder_status(conn, &folder, status.uid_validity, status.exists)?;
                    return Ok(SyncOutcome::NoSyncNeeded);
                }

                // Cold start: no cached messages at all — fetch the ~100 most
                // recent synchronously for a fast first paint, then
                // background-sync the rest.
                if (needs_full_sync || initial.cached_count == 0) && status.exists > 0 {
                    return Ok(SyncOutcome::ColdStart);
                }

                // Stale cache: we have some cached data. This is the same
                // "find new mail past the cache" job the sync worker already
                // does on every wake-up, so just poke it instead of running
                // a second, uncoordinated fetch here.
                db::folders::update_folder_status(conn, &folder, status.uid_validity, status.exists)?;
                Ok(SyncOutcome::StalePoke)
            })
            .await
            .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        };

        match outcome {
            SyncOutcome::ColdStart => {
                let recent_start = status.uid_next.saturating_sub(100).max(1);
                let recent_range = format!("{recent_start}:*");

                tracing::info!(folder = %folder, uid_range = %recent_range, "Partial sync: fetching recent headers");

                // A message the IMAP parser rejects aborts the whole FETCH;
                // fetch_recent_headers falls back so the folder still opens.
                let headers = crate::realtime::sync::fetch_recent_headers(imap_client.as_ref(), &creds, &folder, recent_start)
                    .await
                    .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

                tracing::info!(folder = %folder, fetched = headers.len(), "Partial sync: fetched recent headers");

                {
                    let folder = folder.clone();
                    let search_engine = search_engine.clone();
                    let user_hash = session.user_hash.clone();
                    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                        upsert_and_index_headers(conn, &folder, &headers, &search_engine, &user_hash)?;

                        // Update folder metadata with UIDVALIDITY and partial count.
                        db::folders::update_folder_status(conn, &folder, status.uid_validity, status.exists)?;
                        db::folders::refresh_unread_count(conn, &folder)?;
                        Ok(())
                    })
                    .await
                    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;
                }

                // The sync worker backfills the older headers in batches.
                if recent_start > 1 {
                    sync_worker_manager
                        .ensure_worker(session.user_hash.clone(), creds)
                        .notify_one();
                    syncing = true;
                }
            }
            SyncOutcome::StalePoke => {
                sync_worker_manager
                    .ensure_worker(session.user_hash.clone(), creds)
                    .notify_one();
                syncing = true;
            }
            SyncOutcome::NoSyncNeeded => {}
        }
    }

    // Query paginated threaded results from cache.
    struct PageResult {
        threaded: Vec<db::messages::ThreadedMessage>,
        total_count: u32,
        tags_map: std::collections::HashMap<(u32, String), Vec<db::tags::MessageTag>>,
        folder_unread: u32,
    }

    // An inbox section made of saved searches: the messages each matches here.
    let searches = section_searches(&search_engine, &db_pool_manager, &session.user_hash, &folder, &query).await?;

    let PageResult { threaded, total_count, tags_map, folder_unread } = {
        let folder = folder.clone();
        let query = query.clone();
        let login = session.email.clone();
        db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            let Some(filter) = crate::routes::bulk_jobs::list_filter(conn, &folder, &login, &query, &searches)? else {
                return Ok(None);
            };
            let (threaded, total_count) = if query.threads {
                let threaded = db::messages::get_threaded_messages_in(conn, &folder, filter.clone(), query.page, query.per_page)?;
                let total_count = db::messages::count_threads_in(conn, &folder, filter.clone())?;

                // For Drafts, keep total_count in sync with thread count so the folder
                // badge matches the list (raw IMAP EXISTS inflates it when phantom
                // copies exist). Not from one year's or a filtered list.
                if filter.is_all()
                    && let Ok(Some(f)) = db::folders::get_folder(conn, &folder)
                    && f.flags.contains("\\Drafts") {
                        let _ = db::folders::set_folder_total_count(conn, &folder, total_count);
                    }
                (threaded, total_count)
            } else {
                // Conversation view off: every message on its own row.
                let threaded = db::messages::get_messages_in(conn, &folder, filter.clone(), query.page, query.per_page)?
                    .into_iter()
                    .map(db::messages::ThreadedMessage::single)
                    .collect();
                (threaded, db::messages::count_messages_in(conn, &folder, filter)?)
            };

            // Batch-fetch tags for all messages in this page.
            let message_refs: Vec<(u32, &str, &str)> =
                threaded.iter().map(|t| (t.msg.uid, t.msg.folder.as_str(), t.msg.flags.as_str())).collect();
            let tags_map = db::tags::get_tags_for_messages(conn, &message_refs).unwrap_or_default();

            // The folder's count from the same cache as the rows' unread
            // dots, counted as the folder list counts it.
            if !db::folders::is_folder_messages_invalidated(conn, &folder)? {
                db::folders::refresh_unread_count(conn, &folder)?;
            }
            let folder_unread = db::folders::get_folder(conn, &folder)?.map_or(0, |f| f.unread_count);

            Ok(Some(PageResult { threaded, total_count, tags_map, folder_unread }))
        })
        .await
        .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        // An account that is not (or no longer) connected.
        .ok_or_else(|| AppError::NotFound("No such account".to_string()))?
    };

    tracing::info!(
        folder = %folder,
        total_count = total_count,
        page_messages = threaded.len(),
        page = query.page,
        per_page = query.per_page,
        year = ?query.year,
        "list_messages: returning results"
    );

    let cipher = cipher_for(&session);
    let summaries: Vec<MessageSummary> = threaded
        .into_iter()
        .map(|t| {
            let msg_tags = tags_map
                .get(&(t.msg.uid, t.msg.folder.clone()))
                .cloned()
                .unwrap_or_default();
            MessageSummary {
                uid: t.msg.uid,
                folder_id: cipher.encrypt(&t.msg.folder),
                folder_name: t.msg.folder.clone(),
                thread_key: Some(db::messages::thread_key(&t.msg)),
                subject: t.msg.subject,
                from_address: t.msg.from_address,
                from_name: t.msg.from_name,
                to_addresses: t.msg.to_addresses,
                date: t.msg.date,
                flags: t.msg.flags,
                size: t.msg.size,
                has_attachments: t.msg.has_attachments,
                snippet: t.msg.snippet,
                reaction: t.msg.reaction,
                tags: msg_tags,
                thread_count: t.thread_count,
                unread_count: t.unread_count,
                fetched_from: t.msg.fetched_from,
            }
        })
        .collect();

    Ok(Json(ListMessagesResponse {
        messages: summaries,
        total_count,
        page: query.page,
        per_page: query.per_page,
        syncing,
        folder_unread,
    })
    .into_response())
}

/// Most messages of a folder a saved search stands for as an inbox section:
/// its newest ones. Older matches fall into a later section.
const MAX_SECTION_MATCHES: usize = 5000;

/// The messages in `folder` of each saved search the list's section and the
/// sections before it are made of. A saved search deleted since matches
/// nothing.
async fn section_searches(
    search_engine: &Arc<SearchEngine>,
    db_pool_manager: &Arc<db::pool::DbPoolManager>,
    user_hash: &str,
    folder: &str,
    query: &ListMessagesQuery,
) -> Result<SectionSearches, AppError> {
    let mut found = SectionSearches::new();
    for id in query.section_searches()? {
        let text = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| crate::routes::saved_searches::mail_query(conn, id))
            .await
            .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
        let uids = match text {
            Some(text) => crate::search::mail::matching_in_folder(search_engine, db_pool_manager, user_hash, &text, folder, MAX_SECTION_MATCHES).await?,
            None => Vec::new(),
        };
        found.insert(id, uids);
    }
    Ok(found)
}

/// `GET /api/folders/:folder/years?tz_offset=60`
///
/// Archive by year: the years the folder's cached messages are dated in
/// (newest first, only years with mail), each with its message and unread
/// counts, counted in the user's time zone. Answered from the cache alone; a
/// folder whose cache is not complete yet (`complete: false`) wakes the sync
/// worker, which backfills the missing headers and announces them over the
/// WebSocket, and the client asks again.
pub async fn list_folder_years(
    Extension(session): Extension<SessionState>,
    services: super::AppServices,
    Path(folder_id): Path<FolderId>,
    Query(query): Query<FolderYearsQuery>,
) -> Result<Response, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let tz = validate_tz_offset(query.tz_offset)?;
    let response = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        let years = db::messages::count_by_year(conn, &folder, tz)?;
        let cached_count: u32 = years.iter().map(|y| y.count).sum();
        let server = db::folders::get_folder(conn, &folder)?;
        // Never checked against the server (uid_validity 0): not known to be complete.
        let complete = server.as_ref().is_some_and(|f| f.uid_validity != 0 && cached_count >= f.total_count);
        let total_count = server.map(|f| f.total_count).unwrap_or(0).max(cached_count);
        Ok(FolderYearsResponse { years, cached_count, total_count, complete })
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    if !response.complete {
        let creds = build_creds(&session);
        services.sync_worker_manager.ensure_worker(session.user_hash.clone(), creds).notify_one();
    }
    Ok(Json(response).into_response())
}

/// `GET /api/folders/:folder/sources`
///
/// Per-account inbox: the connected accounts whose mail is delivered into the
/// folder (no "deliver to folder" of their own, or this one), each with its
/// unread messages there, and the unread mail that arrived directly. From the
/// cache's `fetched_from` (V085), on indexes.
pub async fn list_folder_sources(
    Extension(session): Extension<SessionState>,
    services: super::AppServices,
    Path(folder_id): Path<FolderId>,
) -> Result<Response, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let response = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        let (unread, unknown) = db::messages::unread_by_source(conn, &folder)?;
        let accounts = db::fetch_accounts::list_accounts(conn)?
            .into_iter()
            .filter(|a| a.delivers_into(&folder))
            .map(|a| SourceAccount {
                unread: unread.get(&crate::fetch::deliver::fetched_from_value(&a.name)).copied().unwrap_or(0),
                id: a.id,
                name: a.name,
                username: a.username,
                auth: a.auth,
                host: a.host,
            })
            .collect();
        Ok(FolderSourcesResponse { accounts, direct_unread: unread.get("").copied().unwrap_or(0), unknown })
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(Json(response).into_response())
}
/// Request body for `POST /api/messages/by-message-id`.
#[derive(serde::Deserialize)]
pub(crate) struct ByMessageIdRequest {
    pub(crate) message_id: String,
}

/// `POST /api/messages/by-message-id`
///
/// Looks up a message by its Message-ID header in the local cache, then fetches
/// and returns the full message detail. Used to reconstruct reply quote context
/// when reopening a draft that has `in_reply_to` set.
/// The message_id is in the POST body to keep it out of server access logs.
pub async fn get_message_by_message_id(
    session: Extension<SessionState>,
    services: crate::routes::AppServices,
    link_proxy: Option<Extension<Arc<crate::link_proxy::LinkProxySecret>>>,
    Json(body): Json<ByMessageIdRequest>,
) -> Result<Response, AppError> {
    let message_id = body.message_id.clone();
    let reader = session.0.clone();
    let (folder, uid) = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        db::messages::find_by_message_id_in(conn, &message_id, |f| may_read(&reader, f).is_ok())
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?
    .ok_or_else(|| AppError::NotFound("Message not found".to_string()))?;

    // Encrypt the folder so get_message can decrypt it cleanly through the normal path.
    let encrypted_folder = cipher_for(&session).encrypt(&folder);
    get_message(session, services, link_proxy, Path((encrypted_folder, uid))).await
}

/// The conversation of a cached message across folders, oldest first; `None`
/// when the message is not in the cache.
pub(crate) fn thread_members(conn: &rusqlite::Connection, folder: &str, uid: u32) -> DbResult<Option<Vec<db::messages::CachedMessage>>> {
    let Some(msg) = db::messages::get_single_message(conn, folder, uid)? else {
        return Ok(None);
    };
    let thread = match msg.message_id.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => db::messages::get_full_thread(conn, id, msg.references_header.as_deref())?,
        None => vec![],
    };
    // The message itself is always a member (a thread lookup by
    // Message-ID that misses it would leave it out).
    Ok(Some(if thread.iter().any(|m| m.uid == msg.uid && m.folder == msg.folder) { thread } else { vec![msg] }))
}

/// `GET /api/messages/{folder}/{uid}/thread`: the message's conversation
/// across folders, oldest first, as the reading pane's `thread` lists it, from
/// the cache only. For the message list's expanded conversations: unlike
/// opening the message it fetches no body and notes nothing (no `\Seen`, no
/// body-cache "opened" time). A message without a Message-ID is a
/// conversation of its own; one not in the cache is 404.
pub async fn get_thread(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
) -> Result<Json<ThreadResponse>, AppError> {
    let cipher = cipher_for(&session);
    let folder = folder_for(&session, &folder_id)?;
    let members = {
        let folder = folder.clone();
        db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| thread_members(conn, &folder, uid))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?
    };
    let members = members.ok_or_else(|| AppError::NotFound(format!("Message UID {uid} not found in folder {folder}")))?;
    // Only messages in folders the user may read (a shared mailbox's need membership).
    let thread = members.into_iter().filter(|m| may_read(&session, &m.folder).is_ok()).map(|m| thread_message(&cipher, m)).collect();
    Ok(Json(ThreadResponse { thread }))
}

/// `POST /api/messages/{folder}/conversations`: the messages the selected
/// rows of a folder's list stand for with conversations on, so that acting
/// on a conversation's row (delete, move, mark read) takes all of its
/// messages in the folder, not only the newest. From the cache; grouped as
/// the list groups them, and only those the list's filters (`list`) let
/// through. UIDs no longer in the folder come back in `missing`.
pub async fn conversation_uids(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(folder_id): Path<FolderId>,
    Json(body): Json<ConversationUidsRequest>,
) -> Result<Json<ConversationUidsResponse>, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let query = crate::routes::bulk_jobs::parse_list(&body.list)?;
    let login = session.email.clone();
    let (uids, missing) = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        match crate::routes::bulk_jobs::list_filter(conn, &folder, &login, &query, &SectionSearches::new())? {
            Some(filter) => db::messages::conversation_uids_in(conn, &folder, filter, &body.uids),
            // A connected account no longer there: just the rows themselves.
            None => {
                let found = db::messages::filter_existing_uids(conn, &folder, &body.uids)?;
                let (mut uids, mut missing): (Vec<u32>, Vec<u32>) = body.uids.iter().partition(|u| found.contains(u));
                uids.dedup();
                missing.sort_unstable();
                missing.dedup();
                Ok((uids, missing))
            }
        }
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(Json(ConversationUidsResponse { uids, missing }))
}

/// `GET /api/messages/:folder/:uid`
///
/// Returns the full message detail including body and attachment metadata
/// (`crate::messages::read`).
pub async fn get_message(
    Extension(session): Extension<SessionState>,
    services: crate::routes::AppServices,
    link_proxy: Option<Extension<Arc<crate::link_proxy::LinkProxySecret>>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
) -> Result<Response, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let link_proxy = link_proxy.as_ref().map(|Extension(secret)| secret.as_ref());
    Ok(Json(crate::messages::read(&session, &services, link_proxy, &folder, uid).await?).into_response())
}

/// `PATCH /api/messages/:folder/:uid/flags`
///
/// Updates message flags on the IMAP server and in the SQLite cache.
pub async fn update_flags(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
    Json(body): Json<UpdateFlagsRequest>,
) -> Result<Response, AppError> {
    let folder = cipher_for(&session).decrypt(&folder_id)?;
    validate_flags(&body.flags)?;
    may_set_flags(&session, &folder, &body.flags)?;

    let creds = build_creds(&session);

    // Convert flags to &str slices for the IMAP client.
    let flag_refs: Vec<&str> = body.flags.iter().map(|s| s.as_str()).collect();

    if body.add {
        imap_client
            .add_flags(&creds, &folder, uid, &flag_refs)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    } else {
        imap_client
            .remove_flags(&creds, &folder, uid, &flag_refs)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    }

    // Update SQLite cache: read current flags, add/remove, write back.
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let current_flags_csv: String = conn
            .query_row(
                "SELECT flags FROM messages WHERE folder = ?1 AND uid = ?2",
                rusqlite::params![&folder, uid],
                |row| row.get(0),
            )
            .unwrap_or_default();

        let mut current_flags: Vec<String> = if current_flags_csv.is_empty() {
            vec![]
        } else {
            current_flags_csv.split(',').map(|s| s.to_string()).collect()
        };

        if body.add {
            for flag in &body.flags {
                if !current_flags.contains(flag) {
                    current_flags.push(flag.clone());
                }
            }
        } else {
            current_flags.retain(|f| !body.flags.contains(f));
        }

        let new_flags_csv = current_flags.join(",");
        db::messages::update_message_flags(conn, &folder, uid, &new_flags_csv)?;

        // Refresh unread count after flag change.
        db::folders::refresh_unread_count(conn, &folder)?;

        Ok(())
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// `PATCH /api/messages/:folder/flags/bulk` (`messages::set_flags`)
pub async fn bulk_update_flags(
    Extension(session): Extension<SessionState>,
    services: crate::routes::AppServices,
    Path(folder_id): Path<FolderId>,
    Json(body): Json<BulkUpdateFlagsRequest>,
) -> Result<Response, AppError> {
    let folder = cipher_for(&session).decrypt(&folder_id)?;
    Ok(Json(crate::messages::set_flags(&session, &services, &folder, body.uids, body.flags, body.add).await?).into_response())
}

/// `POST /api/messages/move`
///
/// Moves a message from one folder to another on the IMAP server and
/// removes it from the source folder in SQLite cache and search index.
pub async fn move_message_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(search_engine): Extension<Arc<SearchEngine>>,
    Json(body): Json<MoveMessageRequest>,
) -> Result<Response, AppError> {
    let from_folder = folder_to_change(&session, &body.from_folder)?;
    let to_folder = folder_to_change(&session, &body.to_folder)?;
    let creds = build_creds(&session);

    // Filed by hand: counted for filter suggestions (#89), read before the
    // move drops the row.
    let senders = if from_folder == to_folder {
        Vec::new()
    } else {
        crate::filter_suggest::senders_of(&session, &db_pool_manager, vec![(body.uid, from_folder.clone())], None).await
    };

    // The client needs the message's new UID in the destination to undo the
    // move. Servers without UIDPLUS do not report it: then the Message-ID
    // finds the message again.
    let message_id = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let from_folder = from_folder.clone();
        let uid = body.uid;
        move |conn| Ok::<_, db::DbError>(db::messages::get_single_message(conn, &from_folder, uid)?.and_then(|m| m.message_id))
    })
    .await
    .ok()
    .flatten();

    // Move on IMAP server. A UIDPLUS server says where the message went
    // (COPYUID); otherwise it is looked up by Message-ID.
    let copied_uid = imap_client
        .move_message(&creds, &from_folder, body.uid, &to_folder)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

    let new_uid = match (copied_uid, message_id.as_deref().filter(|m| !m.is_empty())) {
        (Some(uid), _) => Some(uid),
        (None, Some(mid)) => imap_client.find_uid_by_message_id(&creds, &to_folder, mid).await.ok().flatten(),
        (None, None) => None,
    };

    remove_from_search_index(&search_engine, &session.user_hash, &from_folder, vec![body.uid]).await;

    let user = session.user_hash.clone();
    let filed_into = to_folder.clone();
    let stats = db_pool_manager.stats().clone();
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        // Moved into the inbox by hand: a muted conversation leaves it there.
        crate::mute::note_move(conn, &user, &from_folder, &[body.uid], &to_folder);
        stats.removed(conn, &user, &from_folder, Some(&to_folder), 1);

        // Check if the message was unread before removing it from the source
        // cache, so we can adjust the destination folder's unread count.
        let was_unread = db::messages::get_single_message(conn, &from_folder, body.uid)?
            .map(|m| !m.flags.contains("\\Seen"))
            .unwrap_or(false);

        // Moved out of the Snoozed folder by hand: no longer snoozed.
        db::snooze::cancel_for_uids(conn, &from_folder, &[body.uid])?;

        // Delete from source folder cache. We don't keep the row in the
        // destination because the UID changes after an IMAP MOVE, and a
        // stale UID would cause 404s when trying to fetch the message body.
        db::messages::delete_message(conn, &from_folder, body.uid)?;

        // Refresh source folder unread count (now accurate since the row is gone).
        db::folders::refresh_unread_count(conn, &from_folder)?;

        // Bump destination folder unread count if the moved message was unread.
        if was_unread {
            db::folders::adjust_unread_count(conn, &to_folder, 1)?;
        }

        // Invalidate destination folder cache so the next list request forces
        // an IMAP resync and picks up the moved message with its new UID.
        db::folders::invalidate_folder_freshness(conn, &to_folder)?;

        Ok(())
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    let suggestion = crate::filter_suggest::after_user_action(
        &session,
        &config,
        &db_pool_manager,
        senders,
        crate::filter_suggest::Kind::Folder,
        filed_into,
    )
    .await;
    let mut answer = serde_json::json!({ "status": "ok", "new_uid": new_uid });
    if let Some(s) = suggestion {
        answer["filter_suggestion"] = serde_json::to_value(s).unwrap_or_default();
    }
    Ok(Json(answer).into_response())
}

/// `POST /api/messages/move/bulk` (`messages::move_messages`)
pub async fn bulk_move_messages(
    Extension(session): Extension<SessionState>,
    services: crate::routes::AppServices,
    Json(body): Json<BulkMoveMessagesRequest>,
) -> Result<Response, AppError> {
    let from_folder = folder_to_change(&session, &body.from_folder)?;
    let to_folder = folder_to_change(&session, &body.to_folder)?;
    Ok(Json(crate::messages::move_messages(&session, &services, &from_folder, &to_folder, body.uids).await?).into_response())
}

/// `GET /api/messages/:folder/:uid/attachments/:attachment_id`
///
/// Downloads an attachment by its index from the message.
pub async fn download_attachment(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path((folder_id, uid, attachment_id)): Path<(FolderId, u32, String)>,
) -> Result<Response, AppError> {
    let (index, attachment) = fetch_attachment(&session, &imap_client, &db_pool_manager, &folder_id, uid, &attachment_id).await?;

    // Build the response with appropriate headers.
    let raw_filename = attachment
        .filename
        .unwrap_or_else(|| format!("attachment_{index}"));
    // Strip ASCII control characters (U+0000-U+001F and U+007F). MIME
    // decoders can surface them via quoted-pair escapes in malformed emails,
    // and HeaderValue rejects those bytes. HeaderValue::from_str routes
    // through is_valid (accepts 0x09, 0x20-0x7E, 0x80-0xFF; rejects
    // 0x00-0x08, 0x0A-0x1F, 0x7F), so non-ASCII UTF-8 bytes are fine.
    let filename: String = raw_filename
        .chars()
        .filter(|c| !c.is_ascii_control())
        .collect();
    // Fall back to a safe default if stripping left nothing (e.g. the
    // original filename was composed entirely of control characters).
    let filename = if filename.is_empty() {
        format!("attachment_{index}")
    } else {
        filename
    };
    let content_type = attachment_content_type(&attachment.content_type, Some(&filename), &attachment.data);

    // The sender's file and type: inline only for plain images, PDF and
    // text, always nosniff and sandboxed (an SVG or HTML file opened in a tab
    // of its own must not run script with this origin).
    Ok(crate::routes::untrusted::file_response(attachment.data, &content_type, &filename))
}

/// `DELETE /api/messages/:folder/:uid`
///
/// Permanently removes a message from the IMAP server, SQLite cache and
/// search index.
pub async fn delete_message_handler(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(search_engine): Extension<Arc<SearchEngine>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
) -> Result<Response, AppError> {
    let folder = folder_to_change(&session, &folder_id)?;
    let creds = build_creds(&session);

    // Expunge on IMAP server.
    imap_client
        .expunge_message(&creds, &folder, uid)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

    remove_from_search_index(&search_engine, &session.user_hash, &folder, vec![uid]).await;

    // Delete from SQLite cache, noting the deletion of fetched mail (for
    // cleanup at the other account, see `fetch::cleanup`).
    let (stats, user) = (db_pool_manager.stats().clone(), session.user_hash.clone());
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        stats.removed(conn, &user, &folder, None, 1);
        db::snooze::cancel_for_uids(conn, &folder, &[uid])?;
        db::fetch_accounts::record_deleted(conn, &folder, Some(&[uid]), db::fetch_accounts::origin::USER, crate::body_cache::now())?;
        db::messages::delete_message(conn, &folder, uid)?;
        // Refresh unread count for folder.
        db::folders::refresh_unread_count(conn, &folder)?;
        Ok(())
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// `POST /api/messages/:folder/delete/bulk`
///
/// Permanently removes multiple messages from the IMAP server and SQLite
/// cache in one IMAP command and one DB transaction, instead of one request
/// per message.
pub async fn bulk_delete_messages(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(search_engine): Extension<Arc<SearchEngine>>,
    Path(folder_id): Path<FolderId>,
    Json(body): Json<BulkDeleteMessagesRequest>,
) -> Result<Response, AppError> {
    let folder = folder_to_change(&session, &folder_id)?;

    if body.uids.is_empty() {
        return Ok(Json(BulkMessageOpResponse { failed_uids: vec![], filter_suggestion: None, moved: None }).into_response());
    }

    let creds = build_creds(&session);

    // Expunge on IMAP server. IMAP UID commands silently skip UIDs that
    // don't exist in the mailbox, so it's safe to send the full
    // (possibly-bogus) UID set in one command.
    imap_client
        .expunge_message_bulk(&creds, &folder, &body.uids)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

    remove_from_search_index(&search_engine, &session.user_hash, &folder, body.uids.clone()).await;

    let uids = body.uids.clone();
    let (stats, user) = (db_pool_manager.stats().clone(), session.user_hash.clone());
    let failed_uids = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let tx = crate::db::write_tx(conn).map_err(|e| format!("Transaction error: {e}"))?;

        let found = db::messages::filter_existing_uids(&tx, &folder, &uids)?;
        stats.removed(&tx, &user, &folder, None, found.len() as u64);
        let mut failed_uids: Vec<u32> = uids.iter().copied().filter(|u| !found.contains(u)).collect();
        failed_uids.sort_unstable();

        db::snooze::cancel_for_uids(&tx, &folder, &uids)?;
        let deleted: Vec<u32> = uids.iter().copied().filter(|u| found.contains(u)).collect();
        db::fetch_accounts::record_deleted(&tx, &folder, Some(&deleted), db::fetch_accounts::origin::USER, crate::body_cache::now())?;
        for uid in &deleted {
            db::messages::delete_message(&tx, &folder, *uid)?;
        }
        db::folders::refresh_unread_count(&tx, &folder)?;

        tx.commit()
            .map_err(|e| format!("Transaction commit error: {e}"))?;
        Ok(failed_uids)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(BulkMessageOpResponse { failed_uids, filter_suggestion: None, moved: None }).into_response())
}

/// `POST /api/folders/{folder}/empty`
///
/// Deletes every message of the trash or the spam folder for good (only
/// those: anything else is refused), on the server and in the cache. Mail
/// arriving meanwhile (a higher UID) stays. Like deleting for good one by one,
/// fetched mail among it is noted for cleanup at the other account. Returns
/// how many messages the server had.
pub async fn empty_folder(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(folder_id): Path<FolderId>,
) -> Result<Response, AppError> {
    let folder = folder_to_change(&session, &folder_id)?;
    // Only the trash or spam folder: by its special-use flag, or by its whole
    // name when no folder has that flag (as the web app decides).
    let folders: Vec<(String, String)> = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        let mut stmt = conn.prepare("SELECT name, flags FROM folders").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    if crate::folder_kind::emptiable(&folder, &folders).is_none() {
        return Err(AppError::BadRequest("Only the trash and the spam folder can be emptied".into()));
    }
    let creds = build_creds(&session);
    let uids = imap_client
        .fetch_uids_and_flags(&creds, &folder)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    let deleted = uids.len();
    let last = uids.iter().map(|(uid, _)| *uid).max();
    // Every UID up to the last one listed, as the range `1:last`: a short
    // command however fragmented the folder is, and mail arriving meanwhile
    // (a higher UID) stays.
    if let Some(last) = last {
        imap_client
            .expunge_through(&creds, &folder, last)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    }
    // Trash and spam are not in the search index; the cache up to the last
    // UID listed goes (also rows the server no longer had).
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let tx = crate::db::write_tx(conn).map_err(|e| format!("Transaction error: {e}"))?;
        let cached: Vec<u32> = db::messages::get_all_uids_and_flags(&tx, &folder)?
            .into_iter()
            .map(|(uid, _)| uid)
            .filter(|uid| last.is_none_or(|last| *uid <= last))
            .collect();
        db::snooze::cancel_for_uids(&tx, &folder, &cached)?;
        db::fetch_accounts::record_deleted(&tx, &folder, Some(&cached), db::fetch_accounts::origin::USER, crate::body_cache::now())?;
        for uid in &cached {
            db::messages::delete_message(&tx, &folder, *uid)?;
        }
        db::folders::refresh_unread_count(&tx, &folder)?;
        tx.commit().map_err(|e| format!("Transaction commit error: {e}"))
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(Json(serde_json::json!({ "deleted": deleted })).into_response())
}

/// `POST /api/folders/{folder}/mark-all-read`
///
/// Marks every message in the folder as read via IMAP UID STORE 1:* +FLAGS (\Seen),
/// then updates the SQLite cache and refreshes the unread count.
pub async fn mark_all_read(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(folder_id): Path<FolderId>,
) -> Result<Response, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let creds = build_creds(&session);

    imap_client
        .mark_all_read(&creds, &folder)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;

    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| mark_cached_folder_read(conn, &folder))
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// The cache after a folder was marked read on the server: every row seen,
/// and the folder's unread count recounted.
fn mark_cached_folder_read(conn: &rusqlite::Connection, folder: &str) -> DbResult<()> {
    conn.execute(
        "UPDATE messages SET flags = CASE WHEN flags = '' THEN '\\Seen' ELSE flags || ',\\Seen' END WHERE folder = ?1 AND flags NOT LIKE '%\\Seen%'",
        rusqlite::params![folder],
    ).context("Database error")?;
    db::folders::refresh_unread_count(conn, folder)
}

/// `POST /api/folders/mark-all-read` → `{folders, marked, failed}`
///
/// Marks read every folder the unread badge counts (`crate::unread_badge`:
/// subscribed, not spam, trash, drafts or sent) that has unread mail in the
/// cache, one folder after another, as the per-folder route does. `folders`
/// is how many were marked, `marked` how many unread messages they had,
/// `failed` how many the server refused (the others are marked all the
/// same; all refused is an error).
pub async fn mark_all_folders_read(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let creds = build_creds(&session);
    let folders: Vec<(String, u32)> = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::folders::refresh_unread_counts(conn)?;
        Ok(db::folders::get_all_folders(conn)?
            .into_iter()
            .filter(|f| f.unread_count > 0 && crate::unread_badge::counts(f))
            .map(|f| (f.name, f.unread_count))
            .collect())
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    let (mut done, mut marked, mut failed) = (0u32, 0u32, 0u32);
    for (folder, unread) in folders {
        if let Err(e) = imap_client.mark_all_read(&creds, &folder).await {
            tracing::warn!(error = %e, "Mark all read: the server refused a folder");
            failed += 1;
            continue;
        }
        db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| mark_cached_folder_read(conn, &folder))
            .await
            .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
        done += 1;
        marked += unread;
    }
    if failed > 0 && done == 0 {
        return Err(AppError::ServiceUnavailable("IMAP error: could not mark the folders read".to_string()));
    }
    Ok(Json(serde_json::json!({ "folders": done, "marked": marked, "failed": failed })).into_response())
}

/// Request body for `POST /api/folders/oldest-unread`.
#[derive(serde::Deserialize, Default)]
pub struct OldestUnreadBody {
    /// The message open now (plaintext folder name and uid): skipped, as it
    /// may still be unread only because the read delay has not run out.
    #[serde(default)]
    pub skip: Option<OldestUnreadSkip>,
    /// Messages opened by the taps before (still unread when the read delay
    /// is long or off), so repeated taps go on instead of back. At most
    /// [`MAX_SKIPS`] are used.
    #[serde(default)]
    pub skips: Vec<OldestUnreadSkip>,
}

const MAX_SKIPS: usize = 100;

#[derive(serde::Deserialize)]
pub struct OldestUnreadSkip {
    pub folder: String,
    pub uid: u32,
}

/// `POST /api/folders/oldest-unread` → `{folder, uid}` or `null`
///
/// The oldest unread message (by date) in the folders the Mail icon counts
/// (`crate::unread_badge`): what tapping the icon opens, so repeated taps
/// work through the unread mail oldest first.
pub async fn oldest_unread(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    body: Option<Json<OldestUnreadBody>>,
) -> Result<Response, AppError> {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mut skips: Vec<OldestUnreadSkip> = b.skips.into_iter().take(MAX_SKIPS).collect();
    skips.extend(b.skip);
    let found = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let folders: Vec<String> = db::folders::get_all_folders(conn)?
            .into_iter()
            .filter(crate::unread_badge::counts)
            .map(|f| f.name)
            .collect();
        oldest_unread_in(conn, &folders, &skips)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    let json = match found {
        Some((folder, uid)) => serde_json::json!({ "folder": folder, "uid": uid }),
        None => serde_json::Value::Null,
    };
    Ok(Json(json).into_response())
}

/// The oldest unread cached message among `folders`, except `skip`.
fn oldest_unread_in(
    conn: &rusqlite::Connection,
    folders: &[String],
    skips: &[OldestUnreadSkip],
) -> DbResult<Option<(String, u32)>> {
    if folders.is_empty() {
        return Ok(None);
    }
    let marks = vec!["?"; folders.len()].join(",");
    let not_skipped = " AND NOT (folder = ? AND uid = ?)".repeat(skips.len());
    let sql = format!(
        "SELECT folder, uid FROM messages WHERE folder IN ({marks}) AND flags NOT LIKE '%\\Seen%'{not_skipped} \
         ORDER BY date_epoch ASC, uid ASC LIMIT 1"
    );
    let mut params: Vec<rusqlite::types::Value> = folders.iter().map(|f| f.clone().into()).collect();
    for s in skips {
        params.push(s.folder.clone().into());
        params.push(i64::from(s.uid).into());
    }
    let mut stmt = conn.prepare(&sql).context("Database error")?;
    let mut rows = stmt
        .query_map(rusqlite::params_from_iter(params), |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?)))
        .context("Database error")?;
    rows.next().transpose().context("Database error")
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, patch, delete};

    Routes::new()
        .route("/folders/{folder}/messages", get(list_messages))
        .route("/folders/{folder}/years", get(list_folder_years))
        .route("/folders/{folder}/sources", get(list_folder_sources))
        .route("/folders/mark-all-read", post(mark_all_folders_read))
        .demo(Method::POST, Demo::Write)
        .route("/folders/oldest-unread", post(oldest_unread))
        .demo(Method::POST, Demo::Search)
        .route("/folders/{folder}/mark-all-read", post(mark_all_read))
        .demo(Method::POST, Demo::Write)
        .route("/folders/{folder}/empty", post(empty_folder))
        .route("/messages/by-message-id", post(get_message_by_message_id))
        .demo(Method::POST, Demo::Write)
        .route("/messages/{folder}/{uid}/unsubscribe", post(unsubscribe::unsubscribe))
        .route(
            "/messages/{folder}/{uid}/sender-trust",
            post(sender_trust::trust_server).delete(sender_trust::untrust_server),
        )
        .route("/messages/{folder}/{uid}", get(get_message))
        .route("/messages/{folder}/{uid}/raw", get(raw::download_raw))
        // Export as mbox: prepared by the POST, downloaded by a plain link
        // (no CSRF header; the one-time ticket stands in for it).
        .route("/export/mbox", post(mbox::start_mbox_export))
        .demo_hidden()
        .route("/export/mbox/{token}", get(mbox::download_mbox_export))
        .demo_hidden()
        .route("/messages/{folder}/{uid}/thread", get(get_thread))
        .route("/messages/{folder}/conversations", post(conversation_uids))
        .demo(Method::POST, Demo::Search)
        .route(
            "/messages/{folder}/{uid}/invite",
            get(invite::get_invite).post(invite::reply_invite),
        )
        .demo(Method::POST, Demo::Send)
        .route(
            "/messages/{folder}/{uid}/flags",
            patch(update_flags),
        )
        .demo(Method::PATCH, Demo::Write)
        .route(
            "/messages/{folder}/flags/bulk",
            patch(bulk_update_flags),
        )
        .demo(Method::PATCH, Demo::Write)
        .route(
            "/messages/{folder}/{uid}/attachments/{attachment_id}",
            get(download_attachment),
        )
        .route(
            "/messages/{folder}/{uid}/attachments/{attachment_id}/preview.pdf",
            get(office_preview::preview_pdf),
        )
        // HEIC/HEIF pictures as JPEG (capability heic_preview).
        .route(
            "/messages/{folder}/{uid}/attachments/{attachment_id}/preview.jpg",
            get(heic_preview::preview_jpg),
        )
        // A video the browser cannot play, as H.264 (capability video_transcode).
        .route("/messages/{folder}/{uid}/attachments/{attachment_id}/video.mp4", get(super::video_preview::attachment))
        // A picture's, HEIC photo's or PDF's thumbnail (Files → Mail attachments, #115).
        .route(
            "/messages/{folder}/{uid}/attachments/{attachment_id}/thumb",
            get(attachment_thumb::thumb),
        )
        .route(
            "/inline/{key}/{part}/{name}",
            get(inline_image::inline_image),
        )
        .route("/messages/move", post(move_message_handler))
        .demo(Method::POST, Demo::Write)
        .route("/messages/move/bulk", post(bulk_move_messages))
        .demo(Method::POST, Demo::Write)
        .route(
            "/messages/{folder}/{uid}",
            delete(delete_message_handler),
        )
        .demo(Method::DELETE, Demo::Write)
        .route(
            "/messages/{folder}/delete/bulk",
            post(bulk_delete_messages),
        )
        .demo(Method::POST, Demo::Write)
        .authed()
}
