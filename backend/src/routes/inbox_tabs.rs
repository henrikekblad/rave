//! Split inbox endpoints (see `crate::inbox_tabs`).
//!
//! - `GET  /api/folders/:folder/tabs`  the tabs shown in a folder, with their unread counts
//! - `POST /api/inbox-tabs/move`       put messages in a tab (teaching their senders, by default)
//! - `POST /api/inbox-tabs/undo`       undo a move

use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::{FolderCipher, FolderId};
use crate::inbox_tabs::{Category, MAX_SENDERS, MessageBefore, MoveError, MoveUndo, RuleBefore};
use crate::realtime::events::{EventBus, MailEvent};

fn db_err(e: String) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

#[derive(Deserialize)]
pub struct TabsQuery {
    /// Counts of one connected account's mail (an account id, or `direct`),
    /// as the list's `source`.
    #[serde(default)]
    pub source: Option<String>,
}

/// One tab and its unread messages.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct InboxTabCount {
    pub tab: Category,
    pub unread: u32,
}

/// Response of `GET /api/folders/:folder/tabs`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct InboxTabsResponse {
    /// The split inbox is on and this folder has tabs.
    pub shown: bool,
    /// Primary, then the tabs chosen in Settings, in order. Primary's unread
    /// count includes the categories without a tab of their own. Empty when
    /// not `shown`.
    pub tabs: Vec<InboxTabCount>,
    /// Messages whose category is not known yet (cached before the split
    /// inbox; the sync worker fills them in, and the counts follow).
    pub unclassified: u32,
}

/// `GET /api/folders/:folder/tabs?source=`
pub async fn folder_tabs(
    Extension(session): Extension<SessionState>,
    services: crate::routes::AppServices,
    Path(folder_id): Path<FolderId>,
    Query(query): Query<TabsQuery>,
) -> Result<Response, AppError> {
    let folder = crate::routes::messages::folder_for(&session, &folder_id)?;
    let source = match query.source.as_deref() {
        None | Some("") => None,
        Some("direct") => Some(crate::routes::messages::types::ListSource::Direct),
        Some(id) => Some(crate::routes::messages::types::ListSource::Account(
            id.parse::<i64>().ok().filter(|id| *id > 0).ok_or_else(|| AppError::BadRequest("source must be an account id or direct".into()))?,
        )),
    };
    let response: InboxTabsResponse = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        let (on, shown_tabs) = crate::inbox_tabs::settings(conn)?;
        if !on || !crate::inbox_tabs::tab_folders(conn)?.contains(&folder) {
            return Ok(InboxTabsResponse { shown: false, tabs: Vec::new(), unclassified: 0 });
        }
        let source = match source {
            None => None,
            Some(crate::routes::messages::types::ListSource::Direct) => Some(String::new()),
            Some(crate::routes::messages::types::ListSource::Account(id)) => match db::fetch_accounts::get_account(conn, id)? {
                Some(a) => Some(crate::fetch::deliver::fetched_from_value(&a.name)),
                None => return Ok(InboxTabsResponse { shown: true, tabs: Vec::new(), unclassified: 0 }),
            },
        };
        let (unread, unclassified) = crate::inbox_tabs::unread_by_category(conn, &folder, source.as_deref())?;
        let primary: u32 = unread.iter().filter(|(c, _)| !shown_tabs.contains(c)).map(|(_, n)| *n).sum();
        let mut tabs = vec![InboxTabCount { tab: Category::Primary, unread: primary }];
        tabs.extend(shown_tabs.iter().map(|c| InboxTabCount { tab: *c, unread: unread.get(c).copied().unwrap_or(0) }));
        Ok(InboxTabsResponse { shown: true, tabs, unclassified })
    })
    .await
    .map_err(db_err)?;
    if response.unclassified > 0 {
        // Mail the backfill has not read (yet): it goes round again if it was done.
        crate::realtime::sync::rearm_category_backfill(&session.user_hash);
    }
    Ok(Json(response).into_response())
}

/// Request body of `POST /api/inbox-tabs/move`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MoveToTabRequest {
    pub folder_id: FolderId,
    pub uids: Vec<u32>,
    pub tab: Category,
    /// Just these messages; otherwise (the default) their senders' mail
    /// follows, now and later.
    #[serde(default)]
    pub only_message: bool,
}

/// A sender rule before a move (None: there was none).
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct TabRuleBefore {
    pub sender: String,
    pub tab: Option<Category>,
}

/// A moved message before the move.
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct TabMessageBefore {
    pub uid: u32,
    pub tab: Category,
    /// It was put in its tab on its own ("Only this message").
    #[serde(default)]
    pub manual: bool,
}

/// What `POST /api/inbox-tabs/undo` needs to put a move back: given by the
/// move, sent back as it is.
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MoveToTabUndo {
    pub folder_id: FolderId,
    pub rules: Vec<TabRuleBefore>,
    pub messages: Vec<TabMessageBefore>,
}

/// Response of `POST /api/inbox-tabs/move`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MoveToTabResponse {
    /// Messages moved.
    pub moved: u32,
    /// The senders whose mail follows (none with `only_message`).
    pub senders: Vec<String>,
    pub undo: MoveToTabUndo,
}

/// The most messages one move takes (and the most distinct senders a sender
/// move teaches is `inbox_tabs::MAX_SENDERS`).
const MAX_UIDS: usize = 5000;

/// `POST /api/inbox-tabs/move`
pub async fn move_to_tab(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Json(body): Json<MoveToTabRequest>,
) -> Result<Response, AppError> {
    if body.uids.is_empty() || body.uids.len() > MAX_UIDS {
        return Err(AppError::BadRequest(format!("Give 1 to {MAX_UIDS} messages")));
    }
    let folder = FolderCipher::new(&session.folder_key).decrypt(&body.folder_id)?;
    crate::routes::messages::may_read(&session, &folder)?;
    crate::shared_mailbox::personal_only(&folder)?;
    let now = chrono::Utc::now().timestamp();
    let (tab, only) = (body.tab, body.only_message);
    let name = folder.clone();
    let uids = body.uids.clone();
    let undo = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let folders = crate::inbox_tabs::tab_folders(conn)?;
        let messages: Vec<(String, u32)> = uids.into_iter().map(|u| (name.clone(), u)).collect();
        // A refused move is not a database failure: Ok(Err(…)).
        match crate::inbox_tabs::move_to(conn, &folders, &messages, tab, only, now) {
            Ok(undo) => Ok(Ok(undo)),
            Err(MoveError::TooManySenders(n)) => Ok(Err(n)),
            Err(MoveError::Db(e)) => Err(e),
        }
    })
    .await
    .map_err(db_err)?
    .map_err(|n| AppError::BadRequest(format!("These messages have {n} senders; move messages from at most {MAX_SENDERS} senders at a time")))?;
    let changed = if undo.rules.is_empty() { Some(folder) } else { None };
    event_bus.publish(&session.user_hash, MailEvent::FolderUpdated { folder: changed }).await;
    Ok(Json(MoveToTabResponse {
        moved: undo.messages.len() as u32,
        senders: undo.rules.iter().map(|r| r.sender.clone()).collect(),
        undo: MoveToTabUndo {
            folder_id: body.folder_id,
            rules: undo.rules.into_iter().map(|r| TabRuleBefore { sender: r.sender, tab: r.category }).collect(),
            messages: undo.messages.into_iter().map(|m| TabMessageBefore { uid: m.uid, tab: m.category, manual: m.manual }).collect(),
        },
    })
    .into_response())
}

/// `POST /api/inbox-tabs/undo`
pub async fn undo_move_to_tab(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Json(body): Json<MoveToTabUndo>,
) -> Result<Response, AppError> {
    if body.messages.len() > MAX_UIDS || body.rules.len() > MAX_SENDERS {
        return Err(AppError::BadRequest("Too much to undo".into()));
    }
    let folder = FolderCipher::new(&session.folder_key).decrypt(&body.folder_id)?;
    crate::routes::messages::may_read(&session, &folder)?;
    crate::shared_mailbox::personal_only(&folder)?;
    let before = MoveUndo {
        rules: body.rules.into_iter().map(|r| RuleBefore { sender: r.sender, category: r.tab }).collect(),
        messages: body.messages.into_iter().map(|m| MessageBefore { folder: folder.clone(), uid: m.uid, category: m.tab, manual: m.manual }).collect(),
    };
    let rules = !before.rules.is_empty();
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let folders = crate::inbox_tabs::tab_folders(conn)?;
        crate::inbox_tabs::undo(conn, &folders, &before)
    })
    .await
    .map_err(|e| db_err(e.to_string()))?;
    event_bus.publish(&session.user_hash, MailEvent::FolderUpdated { folder: if rules { None } else { Some(folder) } }).await;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/folders/{folder}/tabs", get(folder_tabs))
        .route("/inbox-tabs/move", post(move_to_tab))
        .route("/inbox-tabs/undo", post(undo_move_to_tab))
        .authed()
}
