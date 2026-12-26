//! Tags on messages: IMAP keywords on the server, or rows only Rave sees
//! where the server refuses new keywords. Tagging messages is here for
//! every caller: the web (`routes::tags`), filters, bulk and tag jobs, and
//! AI agents (`crate::mcp`).

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::db::tags::MessageTag;
use crate::error::AppError;
use crate::filter_suggest::{self, FilterSuggestion, Kind};
use crate::imap::client::{ImapClient, ImapCredentials};

/// A new tag's name as given (the web's tag creation, and agents' before
/// their own checks): trimmed; `None` when nothing is left. Any other text is
/// a valid name: its IMAP keyword is derived from it (`crate::tag_keywords`).
pub fn new_tag_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// What tagging messages needs: the server and the user's cache.
#[derive(Clone, Copy)]
pub(crate) struct TagCtx<'a> {
    pub imap_client: &'a dyn ImapClient,
    pub creds: &'a ImapCredentials,
    pub db_pool_manager: &'a db::pool::DbPoolManager,
    pub user_hash: &'a str,
}

/// Add or remove a tag on messages in one folder: the tag's keyword on the
/// server and in the cached flags or, where the server refuses new keywords,
/// a row in `message_tags` that only Rav sees. Returns true when the tag was
/// kept locally.
pub(crate) async fn set_tag_on_messages(
    ctx: TagCtx<'_>,
    tag: &MessageTag,
    folder: &str,
    uids: Vec<u32>,
    add: bool,
) -> Result<bool, String> {
    let TagCtx { imap_client, creds, db_pool_manager, user_hash } = ctx;
    if uids.is_empty() {
        return Ok(false);
    }
    let stored = imap_client
        .store_keywords(creds, folder, &uids, &[tag.keyword.as_str()], add)
        .await
        .map_err(|e| format!("IMAP error: {e}"))?;
    let (tag_id, keyword, folder_name) = (tag.id.clone(), tag.keyword.clone(), folder.to_string());
    db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        if stored {
            db::tags::set_keyword_in_cache(conn, &folder_name, &uids, &keyword, add)?;
        }
        for uid in &uids {
            if !add {
                db::tags::remove_tag_from_message(conn, &tag_id, *uid, &folder_name)?;
            } else if !stored {
                db::tags::add_tag_to_message(conn, &tag_id, *uid, &folder_name)?;
            }
        }
        Ok::<_, db::DbError>(())
    })
    .await?;
    if !stored {
        tracing::info!(folder = %folder, "Server refuses new keywords here; tag kept in Rav only");
    }
    Ok(!stored)
}

pub(crate) async fn load_tag(
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    id: &str,
) -> Result<MessageTag, AppError> {
    let id_owned = id.to_string();
    db::pool::with_user_db(db_pool_manager, user_hash, move |conn| db::tags::get_tag(conn, &id_owned))
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?
        .ok_or_else(|| AppError::NotFound(format!("Tag '{id}' not found")))
}

/// Tag or untag messages grouped by folder; true if any folder kept it locally.
async fn by_folder(
    ctx: TagCtx<'_>,
    tag: &MessageTag,
    messages: Vec<(u32, String)>,
    add: bool,
) -> Result<bool, AppError> {
    let mut by_folder: std::collections::BTreeMap<String, Vec<u32>> = std::collections::BTreeMap::new();
    for (uid, folder) in messages {
        by_folder.entry(folder).or_default().push(uid);
    }
    let mut local_only = false;
    for (folder, uids) in by_folder {
        local_only |= set_tag_on_messages(ctx, tag, &folder, uids, add)
            .await
            .map_err(AppError::ServiceUnavailable)?;
    }
    Ok(local_only)
}

/// What tagging messages did.
pub(crate) struct Tagged {
    pub count: usize,
    /// The server refused new keywords for (some of) the messages' folders.
    pub local_only: bool,
    /// Tagged by the user: the filter to suggest for it (#89), if any.
    pub filter_suggestion: Option<FilterSuggestion>,
}

/// Add the tag `id` to messages (UID and folder name), or remove it, as the
/// web does: refused for a shared mailbox's message the user may not change,
/// and a user's tagging by hand counts towards filter suggestions (#89; an
/// agent's does not).
pub(crate) async fn tag_messages(
    session: &SessionState,
    config: &AppConfig,
    imap_client: &dyn ImapClient,
    db_pool_manager: &db::pool::DbPoolManager,
    id: &str,
    messages: Vec<(u32, String)>,
    add: bool,
) -> Result<Tagged, AppError> {
    for (_, folder) in &messages {
        // Tags are IMAP keywords on the message: a change to a shared mailbox.
        crate::messages::may_change(session, folder)?;
    }
    let count = messages.len();
    let tag = load_tag(db_pool_manager, &session.user_hash, id).await?;
    let creds = crate::messages::build_creds(session);
    // Tagged by hand: counted for filter suggestions (#89).
    let senders = if add {
        filter_suggest::senders_of(session, db_pool_manager, messages.clone(), Some(tag.id.clone())).await
    } else {
        Vec::new()
    };
    let ctx = TagCtx { imap_client, creds: &creds, db_pool_manager, user_hash: &session.user_hash };
    let local_only = by_folder(ctx, &tag, messages, add).await?;
    let filter_suggestion = filter_suggest::after_user_action(session, config, db_pool_manager, senders, Kind::Tag, tag.id.clone()).await;
    Ok(Tagged { count, local_only, filter_suggestion })
}
