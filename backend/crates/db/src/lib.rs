//! Rave's databases: the per-user SQLite database (one per data directory,
//! its pool and its migrations in `migrations/`) and the server's own
//! (`server`, migrations in `migrations_server/`), with the queries the
//! server runs on them. The server re-exports this crate as `crate::db`
//! (docs/development.md, "Backend layout"); the calendar's tables stay in the
//! server (`crate::calendar`), next to the iCalendar code they need.

pub mod error;
pub use error::{DbContext, DbError, DbResult};

pub mod activity_log;
pub mod app_tokens;
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub mod chat_links;
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub mod chat_snooze;
pub mod mcp_audit;
pub mod oauth;
pub mod mfa;
#[cfg(feature = "stickers")]
pub mod stickers;
pub mod attachment_index;
#[cfg(feature = "matrix")]
pub mod chat_index;
#[cfg(feature = "matrix")]
pub mod chat_kept;
pub mod contact_groups;
pub mod contacts;
pub mod auto_empty;
pub mod display_preferences;
pub mod drafts;
pub mod fetch_accounts;
pub mod fetch_flags;
pub mod fetch_import;
pub mod import_cleanup;
pub mod filters;
pub mod folders;
pub mod follow_up;
pub mod identities;
pub mod inline_parts;
pub mod messages;
pub mod mute;
pub mod notification_preferences;
pub mod outbox;
pub mod pdf_signatures;
pub mod pgp;
pub mod pool;
pub mod push;
pub mod server;
pub mod shared_mailboxes;
pub mod shared_assignments;
pub mod sessions;
pub mod snooze;
pub mod sync_problems;
pub mod tags;
pub mod vacation;
pub mod webhooks;
pub mod token_scopes;
pub mod google;
pub mod signature;
pub mod smime;
pub mod shared_mailbox_names;
pub mod internal_stats;
pub mod folder_kind;
pub mod user_data;
pub mod user_flags;
pub mod user_gate;

/// A transaction that writes: it takes the write lock at its start
/// (`BEGIN IMMEDIATE`), waiting out another connection's write (the busy
/// timeout). A deferred one that reads first and writes after fails at once
/// with "database is locked" when another connection wrote meanwhile (WAL:
/// its snapshot is stale, or the write lock is taken, and SQLite does not
/// wait). For every transaction that writes; one that only reads stays
/// deferred.
pub fn write_tx(conn: &rusqlite::Connection) -> rusqlite::Result<rusqlite::Transaction<'_>> {
    rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
}

/// Run `f` as one write: in a [`write_tx`] of its own, or as part of the
/// transaction already open on `conn` (the caller's, which commits it).
pub fn write_atomic<T>(conn: &rusqlite::Connection, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> {
    write_atomic_typed(conn, f)
}

/// [`write_atomic`] for a function with its own error type (one that can
/// carry a database failure given as text).
pub fn write_atomic_typed<T, E: From<String>>(conn: &rusqlite::Connection, f: impl FnOnce(&rusqlite::Connection) -> Result<T, E>) -> Result<T, E> {
    if !conn.is_autocommit() {
        return f(conn);
    }
    let tx = write_tx(conn).map_err(|e| E::from(format!("Failed to begin: {e}")))?;
    let out = f(&tx)?;
    tx.commit().map_err(|e| E::from(format!("Failed to commit: {e}")))?;
    Ok(out)
}

/// Two connections to one database, one writing while the other does: for
/// tests of writes that must wait for each other (`write_tx`).
#[cfg(any(test, feature = "test-support"))]
pub mod write_tx_tests;
