//! `PUT /api/chat/rooms/{id}/typing`'s handler (the server's
//! `routes::chat_typing` registers it and has its contract).

use std::sync::Arc;

use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::json;

use crate::web::ChatUser;
use rave_db as db;
use crate::ChatError;

use crate::chat::joined;

#[derive(Deserialize)]
pub struct TypingBody {
    pub typing: bool,
}

pub async fn typing(
    ChatUser(session): ChatUser,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(b): Json<TypingBody>,
) -> Result<Response, ChatError> {
    let (_, room) = joined(&session.user_hash, &id).await?;
    if b.typing
        && !db::pool::with_user_db(&db_pool_manager, &session.user_hash, db::display_preferences::chat_send_typing)
            .await
            .map_err(|e| ChatError::InternalError(e.to_string()))?
    {
        return Ok(Json(json!({ "status": "off" })).into_response());
    }
    // Typing is a hint: a homeserver that refuses it is not the user's problem.
    if let Err(e) = room.typing_notice(b.typing).await {
        tracing::debug!(error = %e, "Matrix: typing notice");
    }
    Ok(Json(json!({ "status": "ok" })).into_response())
}
