//! What keeps the notebook's search index (rave-search's `notebook_index`,
//! `crates/search`) in step with the notes' database: [`sync`] before every
//! search (cheap when nothing changed) and [`changed`] in the background
//! after changes.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Bring the user's index up to date with their database (blocking: call
/// it off the async runtime).
pub fn sync_blocking(engine: &crate::search::engine::SearchEngine, conn: &rusqlite::Connection, user: &str) -> Result<usize, String> {
    let ix = engine.open_notebook_index(user)?;
    let want = super::db::index_sigs(conn).map_err(|e| format!("{e:?}"))?;
    ix.reconcile(&want, |ids| super::db::index_docs(conn, ids).map_err(|e| format!("{e:?}")))
}

/// [`sync_blocking`] on the user's database.
pub async fn sync(engine: &Arc<crate::search::engine::SearchEngine>, pools: &crate::db::pool::DbPoolManager, user: &str) -> Result<usize, String> {
    let (engine, u) = (engine.clone(), user.to_string());
    crate::db::pool::with_user_db(pools, user, move |c| sync_blocking(&engine, c, &u)).await
}

/// Users whose index a background sync is under way for (one at a time).
fn pending() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static SET: std::sync::OnceLock<Mutex<HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The user's notes changed: sync their index in the background (a search
/// syncs first anyway; this keeps that cheap).
pub fn changed(engine: &Arc<crate::search::engine::SearchEngine>, pools: &Arc<crate::db::pool::DbPoolManager>, user: &str) {
    if !pending().insert(user.to_string()) {
        return;
    }
    let (engine, pools, user) = (engine.clone(), pools.clone(), user.to_string());
    tokio::spawn(async move {
        // Saves come in bursts (typing): one pass after them.
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        pending().remove(&user);
        if let Err(e) = sync(&engine, &pools, &user).await {
            tracing::warn!(error = %e, "Notes: the search index could not be updated");
        }
    });
}

