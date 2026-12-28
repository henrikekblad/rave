//! Matrix chat (feature `matrix`; docs/design/matrix-chat.md): rave-chat
//! (`crates/chat`) runs the clients, their sync, push and webhooks, external
//! accounts and the chat index's filling; here is the server around it
//! ([`host`]: events, Web Push, webhooks, the search index, secrets), its
//! start ([`init`]), the shared task boards' rooms ([`boards`]) and chat
//! search ([`chat_search`]).
//!
//! rave-chat's modules and items are re-exported here at their old paths
//! (`crate::matrix::rooms`, `crate::matrix::MatrixManager`, ...).

pub mod board_comments;
pub mod board_digest;
pub mod boards;
/// Chat search (rave-search), at its old path.
pub use rave_search::chat_search;
pub mod host;
pub mod media;
pub mod timing;

// What chat does (crates/chat), at its old paths. `media`, `timing` and
// `init` here are the server's: they add what needs the server.
pub use rave_chat::*;

use std::sync::Arc;

use crate::realtime::events::EventBus;
use crate::search::engine::SearchEngine;

/// Install the server's side of chat ([`host::ServerHost`]), then set up
/// the manager and start the clients of users who connected before.
pub async fn init(data_dir: &str, event_bus: Arc<EventBus>, db: Arc<crate::db::pool::DbPoolManager>, engine: Arc<SearchEngine>, demo: bool) -> Result<(), String> {
    host::install(event_bus, db.clone(), engine);
    rave_chat::index::init(db.clone());
    let file_key = crate::link_proxy::load_or_create_key_file(data_dir, rave_chat::manager::KEY_FILE)?;
    rave_chat::init(rave_chat::InitArgs {
        data_dir: data_dir.to_string(),
        db,
        demo,
        session_box: host::sealer(&file_key, "matrix-session"),
        page_box: host::sealer(&file_key, "matrix-page"),
        file_key,
        ext_guard: host::external_guard()?,
    })
    .await
}
