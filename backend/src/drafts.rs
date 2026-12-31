//! Drafts in the Drafts folder: saving a draft (the new copy appended, the
//! older ones removed) and discarding it, one at a time per draft
//! ([`DraftLocks`]). Here for every caller: the web's compose
//! window (`routes::drafts`) and AI agents (`crate::mcp`).

pub mod attachments;
pub mod paths;

use std::sync::Arc;

use dashmap::DashMap;
use serde::Deserialize;
use tokio::sync::Mutex as AsyncMutex;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;
use crate::imap::client::ImapClient;
use crate::realtime::events::{EventBus, MailEvent};
use crate::app::AppServices;
use paths as draft_paths;

/// Serializes concurrent save/delete requests for the same draft UUID.
///
/// Without this, two overlapping saves (autosave timer racing a manual
/// save, or a retried request) both read the same stale `imap_uid` from
/// `draft_staging`, both independently expunge+append against IMAP, and
/// whichever response writes `draft_staging` last "wins" — the other
/// request's freshly-appended IMAP message is orphaned forever (nothing
/// ever points at it to clean it up). Locking per `(user_hash, uuid)`
/// makes the whole expunge-append-upsert sequence atomic with respect to
/// itself.
#[derive(Default)]
pub struct DraftLocks {
    locks: DashMap<String, Arc<AsyncMutex<()>>>,
}

impl DraftLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn with_lock<F, Fut, T>(&self, user_hash: &str, uuid: &str, f: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let key = format!("{user_hash}:{uuid}");
        let mutex = self
            .locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone();

        let result = {
            let _guard = mutex.lock().await;
            f().await
        };

        // Best-effort cleanup so the map doesn't grow forever: only remove
        // the entry if nobody else has claimed a reference to it in the
        // meantime (e.g. a request that's queued up behind us).
        drop(mutex);
        self.locks.remove_if(&key, |_, v| Arc::strong_count(v) <= 1);

        result
    }

    /// For tests: how many callers hold or wait for the draft's lock (each
    /// takes its handle on the lock before it waits), so a test can tell
    /// when a second caller is queued behind the first without sleeping.
    #[cfg(test)]
    pub(crate) fn queued(&self, user_hash: &str, uuid: &str) -> usize {
        self.locks.get(&format!("{user_hash}:{uuid}")).map_or(0, |m| Arc::strong_count(m.value()) - 1)
    }
}

/// A draft as the web's compose window and AI agents save it.
#[derive(Debug, Deserialize)]
pub struct SaveDraftRequest {
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text_body: String,
    pub html_body: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    /// The identity the draft is from (its From header); absent: the login.
    /// Kept in the draft so whoever opens it later (the web, or an AI agent's
    /// `send_draft`, see `crate::mcp`) sends it from the same address.
    #[serde(default)]
    pub from_identity_id: Option<i64>,
    /// OpenPGP picked in compose ("sign" or "encrypt", with " inline" for
    /// inline PGP), kept in the draft as [`crate::drafts::DRAFT_PGP_HEADER`] so reopening it
    /// keeps the choice. Anything else is not kept.
    #[serde(default)]
    pub pgp: Option<String>,
    /// A forward: the Message-ID of the message it forwards, kept in the
    /// draft as [`DRAFT_FORWARDED_HEADER`] so a forward sent after reopening
    /// it still marks the original `$Forwarded` (`send::original`).
    #[serde(default)]
    pub forwarded: Option<String>,
}

/// Header of a draft in Drafts with its OpenPGP choice (see
/// `SaveDraftRequest::pgp`). Only in the draft's own copy: a send builds the
/// message anew.
pub const DRAFT_PGP_HEADER: &str = "X-Rave-Pgp";

/// Header of a forward's draft with the Message-ID of the message it
/// forwards (see `SaveDraftRequest::forwarded`). Only in the draft's copy.
pub const DRAFT_FORWARDED_HEADER: &str = "X-Rave-Forwarded";

/// A Message-ID as it may go into a draft's header: `<...>`, printable
/// ASCII without spaces (nothing else is a Message-ID Rave can look up).
fn draft_message_id(value: Option<&str>) -> Option<&str> {
    let v = value?.trim();
    let ok = v.len() > 2 && v.len() <= 998 && v.starts_with('<') && v.ends_with('>') && v.bytes().all(|b| b.is_ascii_graphic());
    ok.then_some(v)
}

/// The draft's OpenPGP choice when it is one compose makes.
fn draft_pgp(value: Option<&str>) -> Option<&'static str> {
    match value?.trim() {
        "sign" => Some("sign"),
        "encrypt" => Some("encrypt"),
        "sign inline" => Some("sign inline"),
        "encrypt inline" => Some("encrypt inline"),
        _ => None,
    }
}

/// A saved draft.
pub(crate) struct Saved {
    /// UID of the saved copy in the Drafts folder (None if the append failed).
    pub uid: Option<u32>,
}

/// Save the draft `uuid` to IMAP, replacing the previous copy, for the web
/// (`POST /api/drafts/{uuid}`) and AI agents. The UUID is client-generated
/// and stable across saves. It is embedded as the `Message-ID` in the RFC822
/// so the draft can be identified when reopened from IMAP.
pub(crate) async fn save(session: &SessionState, services: &AppServices, uuid: &str, req: SaveDraftRequest) -> Result<Saved, AppError> {
    let uuid = draft_paths::parse_draft_id(uuid)?.to_string();
    services
        .draft_locks
        .with_lock(&session.user_hash, &uuid.clone(), || save_locked(session.clone(), services.clone(), uuid, req))
        .await
}

/// [`save`] for a change made to a copy read earlier from Drafts at
/// `read_uid` (MCP `update_draft`): None, and nothing saved, when the draft
/// was saved again since (its stored UID moved on), so a compose autosave in
/// between is not overwritten by the older copy. The check and the save hold
/// the draft's lock together.
pub(crate) async fn save_if_at(
    session: &SessionState,
    services: &AppServices,
    uuid: &str,
    req: SaveDraftRequest,
    read_uid: u32,
) -> Result<Option<Saved>, AppError> {
    let uuid = draft_paths::parse_draft_id(uuid)?.to_string();
    services
        .draft_locks
        .with_lock(&session.user_hash, &uuid.clone(), || async move {
            let id = uuid.clone();
            let now = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
                Ok(db::drafts::get_staging(conn, &id)?.and_then(|s| s.imap_uid))
            })
            .await
            .map_err(AppError::InternalError)?;
            if now != Some(read_uid) {
                return Ok(None);
            }
            save_locked(session.clone(), services.clone(), uuid, req).await.map(Some)
        })
        .await
}

struct DraftPreState {
    existing_uid: Option<u32>,
    drafts_folder: String,
    /// The From mailbox (`Name <address>`), from `from_identity_id` or the login.
    from: String,
}

async fn save_locked(
    session: SessionState,
    services: AppServices,
    uuid: String,
    req: SaveDraftRequest,
) -> Result<Saved, AppError> {
    let AppServices { imap_client, event_bus, db_pool_manager, search_engine, .. } = services;
    if session.imap_host.is_empty() {
        return Err(AppError::InternalError("IMAP not configured".to_string()));
    }

    let identity_id = req.from_identity_id;
    let login = session.email.clone();
    let DraftPreState { existing_uid, drafts_folder, from } = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let uuid = uuid.clone();
        move |conn| {
            let from = match identity_id {
                None => Some(login),
                Some(id) => db::identities::get_identity(conn, id)?.map(|i| draft_from(&i.display_name, &i.email)),
            };
            let existing_uid = db::drafts::get_staging(conn, &uuid)
                .ok()
                .flatten()
                .and_then(|s| s.imap_uid);
            let drafts_folder = db::folders::find_folder_by_attribute(conn, "\\Drafts")
                .ok()
                .flatten()
                .unwrap_or_else(|| "Drafts".to_string());
            Ok(from.map(|from| DraftPreState { existing_uid, drafts_folder, from }))
        }
    })
    .await
    .map_err(AppError::InternalError)?
    .ok_or_else(|| AppError::BadRequest("No such identity".to_string()))?;

    let imap_creds = session.imap_creds();

    // Write the new copy first and remove older ones only once it is on the
    // server: removing first lost the last good draft whenever the append failed
    // (over quota, a dropped connection), while the client was told "saved".
    let message_id = format!("<{}@draft>", uuid);
    let bytes = build_draft_rfc822(&req, &from, &message_id)
        .map_err(|e| AppError::BadRequest(format!("Could not build the draft: {e}")))?;
    let appended = imap_client
        .append_message(&imap_creds, &drafts_folder, &bytes, &["\\Draft", "\\Seen"], Some(&message_id))
        .await
        .map_err(|e| {
            let code = crate::error::imap_error_code(&e, crate::error::codes::DRAFT_SAVE_FAILED);
            let err = AppError::ServiceUnavailable(format!("Could not save the draft on the server: {e}")).with_code(code);
            if code == crate::error::codes::DRAFT_SAVE_FAILED { err.with_detail(e.to_string()) } else { err }
        })?;

    // Every copy of this draft in Drafts (found by its Message-ID). Without
    // UIDPLUS the append gives no UID; the newest copy is then the one just written.
    let copies = imap_client
        .find_uids_by_message_id(&imap_creds, &drafts_folder, &message_id)
        .await
        .unwrap_or_default();
    let new_uid = appended.or_else(|| copies.iter().copied().max());

    // The previous copy and any older ones left behind (a save whose old UID was
    // lost) go, so the folder holds one copy and Discard can find it.
    let mut stale_uids: Vec<u32> = copies
        .into_iter()
        .chain(existing_uid)
        .filter(|u| Some(*u) != new_uid)
        .collect();
    stale_uids.sort_unstable();
    stale_uids.dedup();
    if new_uid.is_some()
        && !stale_uids.is_empty()
        && let Err(e) = imap_client.expunge_message_bulk(&imap_creds, &drafts_folder, &stale_uids).await
    {
        tracing::warn!(error = %e, uids = ?stale_uids, "Failed to expunge old draft copies");
    }
    if new_uid.is_none() {
        // Cannot tell the copies apart: keep them all rather than risk the new one.
        stale_uids.clear();
    }

    // Put the new copy in the local cache now (and drop the old ones), so the
    // Drafts list shows and opens it at once instead of keeping the old UID
    // until the next sync: clicking that row found nothing.
    let new_headers = match new_uid {
        Some(uid) => imap_client
            .fetch_headers(&imap_creds, &drafts_folder, &format!("{uid}:{uid}"))
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };

    let _: Result<_, String> = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let drafts_folder = drafts_folder.clone();
        let search_engine = search_engine.clone();
        let user_hash = session.user_hash.clone();
        move |conn| {
            for &old_uid in &stale_uids {
                let _ = db::messages::delete_message(conn, &drafts_folder, old_uid);
            }
            let cached_new = !new_headers.is_empty()
                && crate::messages::upsert_and_index_headers(conn, &drafts_folder, &new_headers, &search_engine, &user_hash).is_ok();

            // Store the mapping so the next save can expunge the right UID.
            // reply_message_id is passed only on first save (COALESCE in the upsert preserves it).
            let reply_mid = req.in_reply_to.as_deref();
            if let Err(e) = db::drafts::upsert_staging(conn, &uuid, new_uid, reply_mid) {
                tracing::warn!(error = %e, "Failed to upsert draft_staging");
            }

            // Update total_count to thread count so the folder badge matches the list.
            // If this is a new draft (no prior IMAP copy) and the append succeeded,
            // add 1 because the new message isn't in the local cache yet.
            let thread_count = db::messages::count_threads(conn, &drafts_folder).unwrap_or(0);
            let adjusted = if existing_uid.is_none() && new_uid.is_some() && !cached_new {
                thread_count + 1
            } else {
                thread_count
            };
            let _ = db::folders::set_folder_total_count(conn, &drafts_folder, adjusted);

            // Invalidate the Drafts folder cache.
            let _ = db::folders::invalidate_folder_freshness(conn, &drafts_folder);
            Ok(())
        }
    })
    .await;

    event_bus.publish(&session.user_hash, MailEvent::FolderUpdated { folder: Some(drafts_folder) }).await;

    Ok(Saved { uid: new_uid })
}

/// Discard the draft `uuid`, for the web (`DELETE /api/drafts/{uuid}`) and
/// AI agents: every copy expunged from Drafts, its staging row and its
/// attachment files gone.
pub(crate) async fn delete(session: &SessionState, services: &AppServices, uuid: &str) -> Result<(), AppError> {
    let uuid = draft_paths::parse_draft_id(uuid)?.to_string();
    let s = services;
    s.draft_locks
        .with_lock(&session.user_hash, &uuid.clone(), || {
            delete_locked(session.clone(), s.config.clone(), s.imap_client.clone(), s.event_bus.clone(), s.db_pool_manager.clone(), uuid)
        })
        .await
}

async fn delete_locked(
    session: SessionState,
    config: Arc<AppConfig>,
    imap_client: Arc<dyn ImapClient>,
    event_bus: Arc<EventBus>,
    db_pool_manager: Arc<db::pool::DbPoolManager>,
    uuid: String,
) -> Result<(), AppError> {
    let imap_uid = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let uuid = uuid.clone();
        move |conn| {
            let imap_uid = db::drafts::get_staging(conn, &uuid)
                .ok()
                .flatten()
                .and_then(|s| s.imap_uid);
            db::drafts::delete_staging(conn, &uuid)?;
            Ok(imap_uid)
        }
    })
    .await
    .map_err(AppError::InternalError)?;
    db_pool_manager.stats().bump(&session.user_hash, crate::internal_stats::Key::DraftsDiscarded);

    // Expunge from IMAP: the UID we stored plus every copy carrying this
    // draft's Message-ID (the stored UID can be missing or stale).
    {
        let imap_creds = session.imap_creds();
        let drafts_folder = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
            Ok(db::folders::find_folder_by_attribute(conn, "\\Drafts")
                .ok()
                .flatten()
                .unwrap_or_else(|| "Drafts".to_string()))
        })
        .await
        .map_err(AppError::InternalError)?;
        let message_id = format!("<{uuid}@draft>");
        let mut uids = imap_client
            .find_uids_by_message_id(&imap_creds, &drafts_folder, &message_id)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "Failed to search Drafts for the draft's copies");
                Vec::new()
            });
        if let Some(uid) = imap_uid
            && !uids.contains(&uid)
        {
            uids.push(uid);
        }
        if !uids.is_empty() {
            if let Err(e) = imap_client.expunge_message_bulk(&imap_creds, &drafts_folder, &uids).await {
                tracing::warn!(error = %e, uids = ?uids, "Failed to expunge draft from IMAP on delete");
            }
            let _ = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
                let drafts_folder = drafts_folder.clone();
                move |conn| {
                    for uid in &uids {
                        let _ = db::messages::delete_message(conn, &drafts_folder, *uid);
                    }
                    if let Ok(count) = db::messages::count_threads(conn, &drafts_folder) {
                        let _ = db::folders::set_folder_total_count(conn, &drafts_folder, count);
                    }
                    db::folders::invalidate_folder_freshness(conn, &drafts_folder)
                }
            })
            .await;
            event_bus.publish(&session.user_hash, MailEvent::FolderUpdated { folder: Some(drafts_folder) }).await;
        }
    }

    // Clean up attachment files from disk. The UUID was validated at the
    // handler boundary; parse it again so this path cannot be built from an
    // arbitrary request string.
    let draft_uuid = draft_paths::parse_draft_id(&uuid)?;
    let att_dir = draft_paths::attachment_dir(&config.data_dir, &session.user_hash, draft_uuid)?;
    if att_dir.exists()
        && let Err(e) = tokio::fs::remove_dir_all(&att_dir).await
    {
        tracing::warn!(error = %e, path = %att_dir.display(), "Failed to clean up attachment directory");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// RFC822 builder
// ---------------------------------------------------------------------------

/// Build a minimal RFC822 message from draft fields for IMAP APPEND.
/// `message_id` is set as the `Message-ID` header so the UID can be retrieved
/// after APPEND via UID SEARCH, and so the UUID can be recovered when the
/// draft is reopened from the IMAP Drafts folder.
/// An identity as a draft's From (`Name <address>`, quoted as needed);
/// the bare address when the name is empty or the address does not parse
/// (`build_draft_rfc822` then refuses it).
fn draft_from(name: &str, email: &str) -> String {
    match email.trim().parse::<lettre::Address>() {
        Ok(addr) => {
            let name = name.trim();
            lettre::message::Mailbox::new((!name.is_empty()).then(|| name.to_string()), addr).to_string()
        }
        Err(_) => email.to_string(),
    }
}

pub fn build_draft_rfc822(req: &SaveDraftRequest, from_email: &str, message_id: &str) -> Result<Vec<u8>, String> {
    use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};

    let from_mailbox: Mailbox = from_email
        .parse()
        .map_err(|e: lettre::address::AddressError| e.to_string())?;

    // keep_bcc: these bytes are only stored in Drafts, never sent, and
    // reopening the draft reads Bcc back from them; lettre drops it otherwise.
    let mut builder = lettre::Message::builder()
        .keep_bcc()
        .message_id(Some(message_id.to_string()))
        .from(from_mailbox.clone())
        .subject(&req.subject);

    for addr in req.to.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(mailbox) = addr.parse::<Mailbox>() {
            builder = builder.to(mailbox);
        }
    }
    for addr in req.cc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(mailbox) = addr.parse::<Mailbox>() {
            builder = builder.cc(mailbox);
        }
    }
    for addr in req.bcc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(mailbox) = addr.parse::<Mailbox>() {
            builder = builder.bcc(mailbox);
        }
    }
    // A draft may have no recipients yet. lettre derives the SMTP envelope from
    // To/Cc/Bcc and refuses to build without one; a draft is never sent from these
    // bytes, so give it an envelope of its own (the sender) when none was parsed.
    let has_recipient = [&req.to, &req.cc, &req.bcc]
        .iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .any(|a| !a.is_empty() && a.parse::<Mailbox>().is_ok());
    if !has_recipient {
        let sender = from_mailbox.email.clone();
        let envelope = lettre::address::Envelope::new(Some(sender.clone()), vec![sender])
            .map_err(|e| e.to_string())?;
        builder = builder.envelope(envelope);
    }
    if let Some(ref irt) = req.in_reply_to {
        builder = builder.in_reply_to(irt.clone());
    }
    if let Some(ref refs) = req.references {
        builder = builder.references(refs.clone());
    }
    if let Some(pgp) = draft_pgp(req.pgp.as_deref()) {
        use lettre::message::header::{HeaderName, HeaderValue};
        let name = HeaderName::new_from_ascii_str(DRAFT_PGP_HEADER);
        builder = builder.raw_header(HeaderValue::new(name, pgp.to_string()));
    }
    if let Some(id) = draft_message_id(req.forwarded.as_deref()) {
        use lettre::message::header::{HeaderName, HeaderValue};
        let name = HeaderName::new_from_ascii_str(DRAFT_FORWARDED_HEADER);
        builder = builder.raw_header(HeaderValue::new(name, id.to_string()));
    }

    let email = if let Some(ref html) = req.html_body {
        builder
            .multipart(
                MultiPart::alternative()
                    .singlepart(
                        SinglePart::builder()
                            .content_type(ContentType::TEXT_PLAIN)
                            .body(req.text_body.clone()),
                    )
                    .singlepart(
                        SinglePart::builder()
                            .content_type(ContentType::TEXT_HTML)
                            .body(html.clone()),
                    ),
            )
            .map_err(|e| e.to_string())?
    } else {
        builder
            .body(req.text_body.clone())
            .map_err(|e| e.to_string())?
    };

    Ok(email.formatted())
}

#[cfg(test)]
mod draft_build_tests {
    use super::*;

    fn req(to: &str) -> SaveDraftRequest {
        serde_json::from_value(serde_json::json!({
            "to": to, "cc": "", "bcc": "", "subject": "", "text_body": "Half a thought",
            "html_body": "<p>Half a thought</p>", "in_reply_to": null, "references": null
        }))
        .unwrap()
    }

    #[test]
    fn a_draft_without_recipients_builds() {
        let bytes = build_draft_rfc822(&req(""), "anna@example.com", "<x@draft>").unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Half a thought"));
        assert!(!text.contains("\r\nTo:"), "no To header for an empty recipient list");
    }

    #[test]
    fn a_draft_keeps_its_openpgp_choice() {
        for (pgp, header) in [
            (Some("encrypt inline"), Some("X-Rave-Pgp: encrypt inline")),
            (Some("sign"), Some("X-Rave-Pgp: sign")),
            (Some("sign inline"), Some("X-Rave-Pgp: sign inline")),
            (Some("off"), None),
            (Some("encrypt\r\nBcc: eve@example.com"), None),
            (None, None),
        ] {
            let mut r = req("bob@example.com");
            r.pgp = pgp.map(str::to_string);
            let bytes = build_draft_rfc822(&r, "anna@example.com", "<x@draft>").unwrap();
            let text = String::from_utf8_lossy(&bytes);
            match header {
                Some(h) => assert!(text.contains(&format!("{h}\r\n")), "{pgp:?}: {text}"),
                None => assert!(!text.contains("X-Rave-Pgp"), "{pgp:?}: {text}"),
            }
        }
    }

    #[test]
    fn a_forward_keeps_what_it_forwards() {
        for (forwarded, header) in [
            (Some("<orig@example.com>"), Some("X-Rave-Forwarded: <orig@example.com>")),
            (Some("<a@example.com>\r\nBcc: eve@example.com"), None),
            (Some("orig@example.com"), None),
            (None, None),
        ] {
            let mut r = req("bob@example.com");
            r.forwarded = forwarded.map(str::to_string);
            let bytes = build_draft_rfc822(&r, "anna@example.com", "<x@draft>").unwrap();
            let text = String::from_utf8_lossy(&bytes);
            match header {
                Some(h) => assert!(text.contains(&format!("{h}\r\n")), "{forwarded:?}: {text}"),
                None => assert!(!text.contains("X-Rave-Forwarded"), "{forwarded:?}: {text}"),
            }
        }
    }

    #[test]
    fn unparsable_recipients_alone_still_build() {
        assert!(build_draft_rfc822(&req("not an address"), "anna@example.com", "<x@draft>").is_ok());
    }

    #[test]
    fn recipients_are_kept() {
        let bytes = build_draft_rfc822(&req("bob@example.com"), "anna@example.com", "<x@draft>").unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("To: bob@example.com"));
    }

    #[test]
    fn a_draft_keeps_its_bcc() {
        let mut r = req("bob@example.com");
        r.bcc = "Carl <carl@example.org>, dana@example.net".into();
        let bytes = build_draft_rfc822(&r, "anna@example.com", "<x@draft>").unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let bcc = text.lines().find(|l| l.starts_with("Bcc:")).expect("Bcc header kept");
        assert!(bcc.contains("carl@example.org") && bcc.contains("dana@example.net"), "{bcc}");
    }

    #[test]
    fn an_identity_is_the_from_with_its_name() {
        let from = draft_from("Anna Example", "anna@example.com");
        let bytes = build_draft_rfc822(&req("bob@example.com"), &from, "<x@draft>").unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("From: \"Anna Example\" <anna@example.com>"), "{from}");
        assert_eq!(draft_from("", "anna@example.com"), "anna@example.com");
    }
}
