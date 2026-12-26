//! Imports into Files (Google Drive, a Takeout archive, Paperless-ngx): the
//! jobs and their ledger ([`db`]), and what an import of a Paperless server
//! made in its runs ([`Made`]). The importers themselves (the APIs, the
//! archive, the runs) are the server's `files_import`, which re-exports
//! these.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod db;

/// The rules and saved views (lower-case names) an import of a server made
/// in its runs: one deleted here since is not made again. Kept in the job's
/// options JSON (`made`), carried over when the import is started again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Made {
    #[serde(default)]
    pub rules: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub views: std::collections::BTreeSet<String>,
}

/// The `made` of a job's options JSON.
pub fn made_of(options: &str) -> Made {
    serde_json::from_str::<Value>(options).ok().and_then(|v| serde_json::from_value(v["made"].clone()).ok()).unwrap_or_default()
}

/// Options JSON `options` with `made` in it.
pub fn with_made(options: &str, made: &Made) -> String {
    let mut v: Value = serde_json::from_str(options).unwrap_or_else(|_| serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v["made"] = serde_json::to_value(made).unwrap_or_default();
    v.to_string()
}
