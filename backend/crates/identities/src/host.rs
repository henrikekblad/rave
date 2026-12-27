//! What the identities' routes need of the server, which installs it at
//! start and with its router ([`install`]): the identities' own outgoing servers
//! (`smtp::identity`), the inbox's classification by account
//! (`fetch::source`) and its backfill (`realtime::sync`).

use std::sync::{Arc, OnceLock};

use rusqlite::Connection;
use serde_json::Value;

use crate::db::DbResult;
use crate::db::identities::Identity;

/// The server's side of the identities' routes.
pub trait IdentitiesHost: Send + Sync {
    /// The identities as JSON with each one's `smtp` (null: the default
    /// server), as `GET /api/identities` lists them.
    fn with_smtp(&self, conn: &Connection, identities: Vec<Identity>) -> DbResult<Vec<Value>>;
    /// Whether the identity has an outgoing server of its own.
    fn has_route(&self, conn: &Connection, identity_id: i64) -> DbResult<bool>;
    /// The identity `to` goes out as `from` does (its outgoing server, if
    /// it has one, copied).
    fn copy_route(&self, conn: &Connection, from: i64, to: i64) -> DbResult<()>;
    /// The connected account an identity's address belongs to.
    fn identity_account(&self, conn: &Connection, identity_id: i64) -> DbResult<Option<String>>;
    /// The inbox mail classified by recipient is classified again.
    fn reclassify(&self, conn: &Connection, accounts: &[&str]) -> DbResult<usize>;
    /// The backfill of the inbox's classification starts again.
    fn restart_source_backfill(&self, user_hash: &str);
}

static HOST: OnceLock<Arc<dyn IdentitiesHost>> = OnceLock::new();

/// Set the server's side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn IdentitiesHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

pub(crate) fn host() -> &'static dyn IdentitiesHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// No server: no outgoing servers of their own, nothing classified again.
struct NoServer;

impl IdentitiesHost for NoServer {
    fn with_smtp(&self, _: &Connection, identities: Vec<Identity>) -> DbResult<Vec<Value>> {
        Ok(identities
            .into_iter()
            .map(|i| {
                let mut v = serde_json::to_value(&i).unwrap_or_default();
                v["smtp"] = Value::Null;
                v
            })
            .collect())
    }
    fn has_route(&self, _: &Connection, _: i64) -> DbResult<bool> {
        Ok(false)
    }
    fn copy_route(&self, _: &Connection, _: i64, _: i64) -> DbResult<()> {
        Ok(())
    }
    fn identity_account(&self, _: &Connection, _: i64) -> DbResult<Option<String>> {
        Ok(None)
    }
    fn reclassify(&self, _: &Connection, _: &[&str]) -> DbResult<usize> {
        Ok(0)
    }
    fn restart_source_backfill(&self, _: &str) {}
}
