//! A folder's *Keep files for N years* (bookkeeping): the rules are in the
//! rave-files crate (`rave_files::retention_lock`, re-exported here); the
//! Activity log's entry for a changed lock is here (rave-fetch's kinds).

pub use rave_files::retention_lock::*;

/// The Activity log entry for a lock changed on the folder at `path`
/// (English, as the log is; the years before and after).
pub fn activity_entry(folder_id: i64, path: &str, from: Option<u32>, to: Option<u32>, by: ChangedBy) -> crate::db::activity_log::NewEntry {
    use crate::activity_log::{kind, outcome, source, trigger};
    let summary = match (from, to, by) {
        (Some(f), None, ChangedBy::Admin) => format!("Retention lock lifted by an administrator (was {f} years)"),
        (None, Some(t), _) => format!("Retention lock set: keep files for {t} years"),
        (Some(f), Some(t), _) if t < f => format!("Retention lock shortened from {f} to {t} years"),
        (Some(f), Some(t), _) => format!("Retention lock changed from {f} to {t} years"),
        (Some(f), None, ChangedBy::Owner) => format!("Retention lock turned off (was {f} years)"),
        (None, None, _) => "Retention lock unchanged (none)".to_string(),
    };
    crate::db::activity_log::NewEntry {
        source: source::FILES.to_string(),
        source_id: String::new(),
        source_name: "Files".to_string(),
        folder: Some(path.chars().take(200).collect()),
        kind: kind::FILE_RETENTION.to_string(),
        trigger: if by == ChangedBy::Admin { trigger::ADMIN.to_string() } else { trigger::MANUAL.to_string() },
        outcome: outcome::OK.to_string(),
        summary,
        details: serde_json::json!({ "retention": { "folder_id": folder_id, "from": from, "to": to, "by": if by == ChangedBy::Admin { "admin" } else { "owner" } } }),
        ..Default::default()
    }
}
