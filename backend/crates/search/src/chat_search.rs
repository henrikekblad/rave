//! Chat search (feature `matrix`): [`search`] over the chat index
//! ([`crate::search::chat`]) for `GET /api/chat/search`, the agents'
//! `chat_search` (rave-mcp) and the all-in-one search. See the server's
//! `routes::chat_search` for the query syntax and the answer. The server
//! re-exports it as `crate::matrix::chat_search`.

use serde::Deserialize;
use serde_json::{json, Value};

use rave_core::error::AppError;
/// Chat (rave-chat), as `crate::matrix` in the server.
use rave_chat as matrix;
use crate::search::chat::{parse_query, ChatQuery, MAX_LIMIT};
use crate::search::engine::SearchEngine;

/// Default page size.
const DEFAULT_LIMIT: usize = 20;
/// Longest query accepted.
const MAX_QUERY: usize = 1000;

#[derive(Deserialize, Default)]
pub struct SearchParams {
    #[serde(default)]
    pub q: String,
    pub account: Option<String>,
    pub room: Option<String>,
    pub network: Option<String>,
    pub sender: Option<String>,
    pub after: Option<i64>,
    pub before: Option<i64>,
    #[serde(default)]
    pub offset: usize,
    pub limit: Option<usize>,
    pub order: Option<String>,
}

fn nonempty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The chat messages `p` finds, newest first unless `order=relevance`:
/// `{hits, total, offset, limit, mail_only}`.
pub async fn search(user: &str, engine: std::sync::Arc<SearchEngine>, p: SearchParams) -> Result<Value, AppError> {
    if p.q.len() > MAX_QUERY {
        return Err(AppError::BadRequest("The search is too long".to_string()));
    }
    let account = nonempty(p.account);
    if account.as_deref().is_some_and(|a| a != "main" && a != "external") {
        return Err(AppError::BadRequest("unknown account".to_string()));
    }
    let limit = p.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let offset = p.offset.min(10_000);
    let mail_only = parse_query(&p.q).mail_only;
    let query = ChatQuery {
        text: p.q,
        account,
        room: nonempty(p.room),
        network: nonempty(p.network),
        sender: nonempty(p.sender),
        after: p.after,
        before: p.before,
        offset,
        limit,
        relevance: p.order.as_deref() == Some("relevance"),
    };
    let owner = user.to_string();
    let (mut hits, mut total) = if mail_only || !engine.has_chat_index(user) {
        (Vec::new(), 0)
    } else {
        matrix::timing::phase("index", tokio::task::spawn_blocking(move || engine.open_chat_index(&owner)?.search(&query)))
            .await
            .map_err(|e| AppError::InternalError(e.to_string()))?
            .map_err(AppError::InternalError)?
    };
    if !hits.is_empty() && let Some(manager) = matrix::global() {
        // Recheck hits from an index opened before a removal or built by a
        // previous version of the history filter.
        let before = hits.len();
        for client in manager.all(user).await {
            let account = client.account.as_str();
            let events: Vec<_> = hits.iter().filter(|hit| hit.account == account)
                .map(|hit| hit.event_id.clone()).collect();
            if events.is_empty() { continue }
            match matrix::timing::phase("history", matrix::history::for_events(user, &client.client, events)).await {
                Ok(histories) => hits.retain(|hit| hit.account != account
                    || matrix::history::visible(histories.get(&hit.room), Some(&hit.event_id))),
                Err(error) => {
                    tracing::warn!(%error, "Chat: could not verify search visibility");
                    hits.retain(|hit| hit.account != account);
                }
            }
        }
        total = total.saturating_sub(before - hits.len());
    }
    let mut hits = linked_names(user, hits).await;
    mark_kept(user, &mut hits).await;
    Ok(json!({ "hits": hits, "total": total, "offset": offset, "limit": limit, "mail_only": mail_only }))
}

/// Hits from people linked to a contact (and chats with one) get the
/// contact's name: the index keeps the names messages had when indexed.
async fn linked_names(user: &str, mut hits: Vec<crate::search::chat::ChatHit>) -> Vec<crate::search::chat::ChatHit> {
    let Some(m) = matrix::global() else { return hits };
    let clients = m.all(user).await;
    for hit in &mut hits {
        let Some(c) = clients.iter().find(|c| c.account.as_str() == hit.account) else { continue };
        if !hit.own
            && let Some(n) = c.meta.linked_name(&hit.sender).await
            && n != hit.sender_name
        {
            hit.sender_name = n;
            hit.sender_highlights.clear();
        }
        if let Some(room) = c.handle().room(&hit.room)
            && let Some(n) = c.linked_room_name(&room).await
        {
            hit.room_name = n;
        }
    }
    hits
}

/// Hits that are messages others deleted, kept by the user: marked.
async fn mark_kept(user: &str, hits: &mut [crate::search::chat::ChatHit]) {
    for account in [matrix::Account::Main, matrix::Account::External] {
        let ids: Vec<String> = hits.iter().filter(|h| h.account == account.as_str()).map(|h| h.event_id.clone()).collect();
        if ids.is_empty() {
            continue;
        }
        let kept = matrix::index::kept_for(user, account, ids).await;
        for h in hits.iter_mut().filter(|h| h.account == account.as_str()) {
            if let Some(k) = kept.get(&h.event_id) {
                h.deleted = Some(k.kind.clone());
            }
        }
    }
}
