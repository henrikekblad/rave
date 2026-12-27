//! Telling the user about what gets into their Rave without their password
//! (Settings → Apps & access): every new agent token, OAuth connection, app
//! password and badge token is announced with a Web Push and an Activity log
//! entry, so a stolen session that mints a token does not go unseen; a token
//! with an end date is announced once more three days before it stops
//! working. An hourly sweep also deletes tokens 30 days after their end date
//! (they stay listed as expired until then).
//!
//! Pushes are in the user's language ([`crate::push_text`]) and open the
//! tab; Activity log entries are in English. Announcing never fails what was made: a failure is logged.

use std::sync::Arc;

use crate::auth::app_tokens::{EXPIRED_KEEP_SECS, EXPIRY_WARNING_SECS};
use crate::db;
use crate::db::pool::DbPoolManager;
use crate::db::server::{ServerDb, with_server_db};

/// Where the pushes lead.
pub const TAB_HASH: &str = "#/settings/access";

/// A token just made.
pub struct Made<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// `crate::auth::app_tokens::kind`.
    pub kind: &'a str,
    pub scope: &'a str,
}

/// How the Activity log names a kind.
fn kind_text(kind: &str) -> &'static str {
    match kind {
        "agent" => "AI agent token",
        "connection" => "app connected with sign-in",
        "caldav" => "calendar app password",
        "webdav" => "Files app password",
        _ => "unread-count token",
    }
}

/// The Activity log entry for a new token: source `access` (one source for
/// all of them), the token's name where an account's folder goes, and what
/// it may do in `details.access` (its scopes; never a secret).
pub fn entry(made: &Made) -> db::activity_log::NewEntry {
    use crate::activity_log::{kind, outcome, source, trigger};
    let scopes: Vec<&str> = made.scope.split_whitespace().collect();
    db::activity_log::NewEntry {
        source: source::ACCESS.to_string(),
        source_id: String::new(),
        source_name: "Apps & access".to_string(),
        folder: Some(made.name.chars().take(200).collect()),
        kind: kind::NEW_ACCESS.to_string(),
        trigger: trigger::MANUAL.to_string(),
        outcome: outcome::OK.to_string(),
        summary: format!("New {}: {}", kind_text(made.kind), made.name),
        details: serde_json::json!({ "access": { "kind": made.kind, "token_id": made.id, "scopes": scopes } }),
        ..Default::default()
    }
}

/// Announce a new token to its owner: Activity log entry and Web Push.
pub async fn announce(pool: &DbPoolManager, user_hash: &str, made: &Made<'_>) {
    if pool.has_user_db(user_hash) {
        crate::activity_log::record(pool, user_hash, entry(made)).await;
    }
    if let Some(push) = crate::web_push::global() {
        let notice = crate::push_text::Notice::NewAccess { name: made.name, kind: made.kind };
        if let Err(e) = push.push_notice(user_hash, &format!("rav-access-{}", made.id), &notice, TAB_HASH).await {
            tracing::debug!(error = %e, "Apps & access: notice push failed");
        }
    }
}

/// The day `at` falls on in the user's time zone (the one their browser
/// last told the calendar), else in UTC.
async fn local_day(pool: &DbPoolManager, user_hash: &str, at: i64) -> String {
    let tz = if pool.has_user_db(user_hash) {
        db::pool::with_user_db(pool, user_hash, |c| Ok::<_, db::DbError>(db::calendar::saved_time_zone(c))).await.ok().flatten()
    } else {
        None
    };
    let utc = chrono::DateTime::from_timestamp(at, 0).unwrap_or_default();
    match tz.and_then(|tz| tz.parse::<chrono_tz::Tz>().ok()) {
        Some(tz) => utc.with_timezone(&tz).format("%Y-%m-%d").to_string(),
        None => utc.format("%Y-%m-%d").to_string(),
    }
}

/// Tell the owners of tokens ending within three days, once each.
async fn warn_expiring(server_db: &ServerDb, pool: &DbPoolManager, now: i64) {
    let found = match with_server_db(server_db, move |c| db::app_tokens::take_expiring(c, now, EXPIRY_WARNING_SECS)).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(error = %e, "Apps & access: could not look for tokens ending soon");
            return;
        }
    };
    let Some(push) = crate::web_push::global() else { return };
    for t in found {
        let day = local_day(pool, &t.user_hash, t.expires_at).await;
        let notice = crate::push_text::Notice::AccessEnds { name: &t.name, kind: crate::auth::app_tokens::kind(&t.scope, t.oauth), day: &day };
        if let Err(e) = push.push_notice(&t.user_hash, &format!("rav-access-end-{}", t.id), &notice, TAB_HASH).await {
            tracing::debug!(error = %e, "Apps & access: notice push failed");
        }
    }
}

/// Every hour: warn of tokens ending soon, delete those long past their end.
pub fn spawn_sweep(server_db: Arc<ServerDb>, pool: Arc<DbPoolManager>) {
    tracing::info!("Apps & access: expiring tokens are checked every hour");
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            let now = chrono::Utc::now().timestamp();
            warn_expiring(&server_db, &pool, now).await;
            match with_server_db(&server_db, move |c| db::app_tokens::delete_expired(c, now - EXPIRED_KEEP_SECS)).await {
                Ok(ids) if !ids.is_empty() => tracing::info!(tokens = ids.len(), "Apps & access: tokens past their end date for 30 days deleted"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "Apps & access: could not delete expired tokens"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_activity_entry_names_the_token_and_what_it_may_do_never_a_secret() {
        let e = entry(&Made { id: "0a1b", name: "Claude on laptop", kind: "agent", scope: "mail.read mail.send" });
        assert_eq!((e.source.as_str(), e.kind.as_str(), e.outcome.as_str()), ("access", "new_access", "ok"));
        assert_eq!(e.folder.as_deref(), Some("Claude on laptop"));
        assert_eq!(e.details["access"]["kind"], "agent");
        assert_eq!(e.details["access"]["scopes"], serde_json::json!(["mail.read", "mail.send"]));
        assert!(e.summary.contains("AI agent token") && e.summary.contains("Claude on laptop"));
        let e = entry(&Made { id: "0c", name: "Phone", kind: "caldav", scope: "calendar:dav" });
        assert_eq!(e.details["access"]["scopes"], serde_json::json!(["calendar:dav"]));
        assert!(e.summary.contains("calendar app password"));
    }
}
