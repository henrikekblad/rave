//! What sharing (Files, and calendars shared with others) asks the server
//! database about the user who shares: whether they still may, and whether
//! their data is bound to another mail server. Here so that both read it
//! without depending on each other.

use rusqlite::Connection;

use crate::{DbContext, DbError};

/// Whether the owner may still share: a login with that data directory that
/// is neither disabled nor being deleted.
pub fn owner_active(conn: &Connection, owner_hash: &str) -> Result<bool, DbError> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE user_hash = ?1 AND disabled_at IS NULL AND deletion_pending_at IS NULL)",
        [owner_hash],
        |r| r.get(0),
    )
    .context("Files sharing")
}

/// Whether the user's data is bound to another mail server.
pub fn on_custom_server(conn: &Connection, user_hash: &str) -> Result<bool, DbError> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM custom_host_dirs WHERE user_hash = ?1)", [user_hash], |r| r.get(0)).context("Files sharing")
}
