//! Chat search (feature `matrix`): `/api/chat/search*`. See
//! [`crate::search::chat`] (the index) and [`crate::matrix::index`] (what
//! fills it).
//!
//! - `GET /chat/search?q=&account=main|external&room=&network=&sender=&after=
//!   <ms>&before=<ms>&offset=&limit=&order=recent|relevance` → `{hits,
//!   total, offset, limit, mail_only}`; `hits` as
//!   [`crate::search::chat::ChatHit`] (`snippet`, `file_snippet` plain
//!   text with `*_highlights` `[start, end)` in UTF-16 code units;
//!   `sender_highlights` over `sender_name`). `q` takes the mail search
//!   syntax plus `from:`, `after:`/`before:` (YYYY-MM-DD), `filename:` and
//!   `has:` (`file`, `image`, `video`, `audio`, `media`, `attachment`; `-has:`
//!   leaves them out); with a mail-only operator (`in:`, `is:`, `has:invite`,
//!   ...) the answer is empty and
//!   `mail_only` true. Newest first unless `order=relevance`; `limit` at
//!   most 100 (default 20). Every room the index holds is searched, muted
//!   and low-priority ones too.
//! - `GET /chat/search/status` → `{rooms_total, rooms_done, percent,
//!   messages, pending_decrypt, pending_files, history_scans, done}`: how
//!   far history has been read into the index; `history_scans` counts removed
//!   conversations still scanning for where their removal ends (their new
//!   messages show when that is done).

use axum::extract::Query;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde_json::json;

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::matrix::chat_search::{self, SearchParams};
use crate::search::engine::SearchEngine;

/// `GET /api/chat/search`.
pub async fn search(
    Extension(session): Extension<SessionState>,
    Extension(engine): Extension<std::sync::Arc<SearchEngine>>,
    Query(p): Query<SearchParams>,
) -> Result<Response, AppError> {
    Ok(Json(chat_search::search(&session.user_hash, engine, p).await?).into_response())
}

/// `GET /api/chat/search/status`.
pub async fn status(
    Extension(session): Extension<SessionState>,
    Extension(engine): Extension<std::sync::Arc<SearchEngine>>,
    Extension(db_pool_manager): Extension<std::sync::Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let user = session.user_hash.clone();
    let clients = match crate::matrix::global() {
        Some(m) => m.all(&user).await,
        None => Vec::new(),
    };
    let accounts: Vec<&'static str> = clients.iter().map(|c| c.account.as_str()).collect();
    // The rooms the index reads: not task boards, not bridge management rooms.
    let mut joined: i64 = 0;
    for c in &clients {
        for r in c.client.joined_rooms() {
            if !crate::matrix::boards::is_board(&r) && c.meta.bridge_room(&r).await.is_none() {
                joined += 1;
            }
        }
    }
    let progress = db::pool::with_user_db(&db_pool_manager, &user, move |c| db::chat_index::progress(c, &accounts))
        .await
        .map_err(AppError::InternalError)?;
    let messages = if engine.has_chat_index(&user) {
        let u = user.clone();
        tokio::task::spawn_blocking(move || engine.open_chat_index(&u).map(|ix| ix.num_docs()).unwrap_or(0)).await.unwrap_or(0)
    } else {
        0
    };
    let (percent, done) = percent_done(progress.rooms_total, progress.rooms_done, joined);
    Ok(Json(json!({
        "rooms_total": progress.rooms_total.max(joined),
        "rooms_done": progress.rooms_done,
        "percent": percent,
        "messages": messages,
        "pending_decrypt": progress.pending_decrypt,
        "pending_files": progress.pending_files,
        "history_scans": progress.history_scans,
        "done": done,
    }))
    .into_response())
}

/// History read, in percent of the rooms, and whether all of it is. Joined
/// rooms the backfill has not noted yet count as not done.
fn percent_done(noted: i64, done: i64, joined: i64) -> (i64, bool) {
    let total = noted.max(joined);
    if total == 0 {
        return (100, true);
    }
    let done = done.min(total);
    (done * 100 / total, done == total)
}

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        .route("/chat/search", get(search))
        .route("/chat/search/status", get(status))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_counts_rooms_not_noted_yet() {
        assert_eq!(percent_done(0, 0, 0), (100, true));
        assert_eq!(percent_done(0, 0, 4), (0, false));
        assert_eq!(percent_done(5, 2, 4), (40, false));
        assert_eq!(percent_done(5, 5, 5), (100, true));
    }
}

