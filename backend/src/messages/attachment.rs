//! An attachment of a message fetched from the mail server, alone when the
//! server can give just that part. For the web's download and preview routes
//! and AI agents (`crate::mcp`).

use std::sync::Arc;

use super::access::{build_creds, folder_for};
use super::types::AttachmentMeta;
use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::ImapClient;

/// Attachment `attachment_id` (its index) of a message of the session's
/// account, fetched from IMAP: 400 for a bad index, 404 when the message or
/// the attachment is not there.
pub(crate) async fn fetch_attachment(
    session: &SessionState,
    imap_client: &Arc<dyn ImapClient>,
    db_pool_manager: &db::pool::DbPoolManager,
    folder_id: &FolderId,
    uid: u32,
    attachment_id: &str,
) -> Result<(usize, crate::imap::client::ImapAttachment), AppError> {
    let folder = folder_for(session, folder_id)?;
    let creds = build_creds(session);

    // Parse the attachment index.
    let index: usize = attachment_id
        .parse()
        .map_err(|_| AppError::BadRequest(format!("Invalid attachment id: {attachment_id}")))?;

    if let Some(attachment) = fetch_attachment_part(imap_client, db_pool_manager, &session.user_hash, &creds, &folder, uid, index).await {
        return Ok((index, attachment));
    }

    // Fetch the full message body from IMAP.
    let body = imap_client
        .fetch_body(&creds, &folder, uid)
        .await
        .map_err(|e| match e {
            crate::imap::client::ImapError::MessageNotFound { .. } => {
                AppError::NotFound(format!("Message UID {uid} not found in folder {folder}"))
            }
            other => AppError::ServiceUnavailable(format!("IMAP error: {other}")),
        })?;

    // Find the attachment by index.
    let attachment = body
        .attachments
        .into_iter()
        .nth(index)
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "Attachment {attachment_id} not found on message UID {uid}"
            ))
        })?;

    Ok((index, attachment))
}

/// Attachment `index` alone (`BODY.PEEK[<section>]`) instead of the whole
/// message, when the message's attachment list as cached with its body
/// (which the ids the client has come from) lists the same attachments in the
/// same order as its BODYSTRUCTURE. `None` (fetch the whole message) when
/// there is no cached list, they differ, or the server could not be asked.
async fn fetch_attachment_part(
    imap_client: &Arc<dyn ImapClient>,
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    creds: &crate::imap::client::ImapCredentials,
    folder: &str,
    uid: u32,
    index: usize,
) -> Option<crate::imap::client::ImapAttachment> {
    let cached: Vec<AttachmentMeta> = {
        let folder = folder.to_string();
        let json = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
            Ok::<_, db::DbError>(db::messages::get_cached_body(conn, &folder, uid)?.and_then(|b| b.attachments_json))
        })
        .await
        .ok()??;
        serde_json::from_str(&json).ok()?
    };
    if index >= cached.len() {
        return None;
    }
    // Called once per part, in order: take only the one asked for.
    let seen = std::sync::atomic::AtomicUsize::new(0);
    let want = |_: &str, _: Option<&str>, _: u64| seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == index;
    let mut parts = imap_client.fetch_attachments(creds, folder, uid, &want).await.ok()?;
    let same = parts.len() == cached.len()
        && parts.iter().zip(&cached).all(|(p, c)| p.filename == c.filename && p.content_id == c.content_id);
    if !same || parts[index].data.is_empty() {
        tracing::debug!(folder, uid, "attachment: the parts differ from the cached list, fetching the whole message");
        return None;
    }
    Some(parts.swap_remove(index))
}

