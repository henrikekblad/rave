//! The scopes of app tokens and what they make a token (an agent token, an
//! app password, a badge token), with the rules on how long each lasts: what
//! the queries on `app_tokens` need. The server's `auth::app_tokens` (making,
//! checking and revoking tokens) re-exports them.

use std::sync::atomic::{AtomicI64, Ordering};

pub const PREFIX: &str = "rave_";
/// Badge tokens: read the unread count (`/api/badge`), nothing else.
pub const SCOPE_UNREAD: &str = "unread:read";
/// App passwords for WebDAV (`/dav/files/`, see `crate::webdav`): read and
/// change the user's Files from a mounted drive. Alone on its token, never
/// with MCP scopes, so no agent token reaches WebDAV and no app password
/// reaches MCP or the badge.
pub const SCOPE_FILES_WEBDAV: &str = "files:webdav";
/// App passwords for CalDAV (`/dav/calendars/`, see `crate::caldav_server`):
/// read and change the user's own calendars and those shared with them from
/// a phone or desktop calendar app. May share a token with
/// [`SCOPE_FILES_WEBDAV`] (one DAVx⁵ account for both), never with MCP or
/// badge scopes.
pub const SCOPE_CALENDAR_DAV: &str = "calendar:dav";
/// App passwords for CardDAV (`/dav/addressbooks/`, see `crate::carddav_server`):
/// read and change the user's contacts from a phone or desktop address
/// book. May share a token with [`SCOPE_CALENDAR_DAV`] and
/// [`SCOPE_FILES_WEBDAV`] (one DAVx⁵ account for all), never with MCP or
/// badge scopes.
pub const SCOPE_CONTACTS_DAV: &str = "contacts:dav";
/// The app-password scopes, in the order a stored scope list has them.
pub const DAV_SCOPES: &[&str] = &[SCOPE_FILES_WEBDAV, SCOPE_CALENDAR_DAV, SCOPE_CONTACTS_DAV];

/// MCP tokens (`/api/mcp`, see `crate::mcp`): what an AI agent may do. A
/// token has either [`SCOPE_UNREAD`] alone or one or more of these, never
/// both, so a badge token never reaches MCP and an MCP token never the badge.
pub const SCOPE_MAIL_READ: &str = "mail.read";
pub const SCOPE_MAIL_DRAFT: &str = "mail.draft";
pub const SCOPE_MAIL_ORGANIZE: &str = "mail.organize";
pub const SCOPE_MAIL_SEND: &str = "mail.send";
pub const SCOPE_CALENDAR_READ: &str = "calendar.read";
pub const SCOPE_CALENDAR_WRITE: &str = "calendar.write";
pub const SCOPE_TASKS_READ: &str = "tasks.read";
pub const SCOPE_TASKS_WRITE: &str = "tasks.write";
pub const SCOPE_CONTACTS_READ: &str = "contacts.read";
pub const SCOPE_CONTACTS_WRITE: &str = "contacts.write";
/// Reading the user's own settings (vacation reply, filters, tags).
pub const SCOPE_SETTINGS_READ: &str = "settings.read";
/// Making filters that file and tag (never forward, reply or delete), and
/// changing or deleting only the filters agents made.
pub const SCOPE_FILTERS_WRITE: &str = "filters.write";
/// Reading the user's Files (`FILES_ENABLED`): folders, search, details,
/// text and small files' bytes.
pub const SCOPE_FILES_READ: &str = "files.read";
/// Changing the user's Files without removing anything: new folders, new
/// small text files, moving and renaming, tags. Never deleting or trashing.
pub const SCOPE_FILES_WRITE: &str = "files.write";
/// Reading the user's notes (`NOTES_ENABLED`): the tree, search, a note's
/// text. Notes hidden from agents (and what is below them) are never seen.
pub const SCOPE_NOTES_READ: &str = "notes.read";
/// Making notes and changing them (each change kept as a revision first),
/// adding to day notes. Never deleting.
pub const SCOPE_NOTES_WRITE: &str = "notes.write";
/// Reading the user's chats (feature `matrix`).
#[cfg(feature = "matrix")]
pub const SCOPE_CHAT_READ: &str = "chat.read";
/// Sending chat messages as the user (feature `matrix`).
#[cfg(feature = "matrix")]
pub const SCOPE_CHAT_SEND: &str = "chat.send";
pub const MCP_SCOPES: &[&str] = &[
    SCOPE_MAIL_READ,
    SCOPE_MAIL_DRAFT,
    SCOPE_MAIL_ORGANIZE,
    SCOPE_MAIL_SEND,
    SCOPE_CALENDAR_READ,
    SCOPE_CALENDAR_WRITE,
    SCOPE_TASKS_READ,
    SCOPE_TASKS_WRITE,
    SCOPE_CONTACTS_READ,
    SCOPE_CONTACTS_WRITE,
    SCOPE_SETTINGS_READ,
    SCOPE_FILTERS_WRITE,
    SCOPE_FILES_READ,
    SCOPE_FILES_WRITE,
    SCOPE_NOTES_READ,
    SCOPE_NOTES_WRITE,
    #[cfg(feature = "matrix")]
    SCOPE_CHAT_READ,
    #[cfg(feature = "matrix")]
    SCOPE_CHAT_SEND,
];

/// Scopes an agent gets only right after the user signed in again, whether
/// as a new token or through an app's OAuth consent: sending in the user's
/// name, changing their files (adding any scope to an existing token asks
/// too). `chat.send` by name, so builds without chat refuse it all the same.
pub const RECENT_SIGN_IN_SCOPES: &[&str] = &[SCOPE_MAIL_SEND, "chat.send", SCOPE_FILES_WRITE];

/// Whether a scope list has any of [`RECENT_SIGN_IN_SCOPES`].
pub fn needs_recent_sign_in<'a>(mut scopes: impl Iterator<Item = &'a str>) -> bool {
    scopes.any(|s| RECENT_SIGN_IN_SCOPES.contains(&s))
}

/// Whether a token's scope list makes it an MCP token.
pub fn is_mcp(scope: &str) -> bool {
    scope.split_whitespace().any(|s| MCP_SCOPES.contains(&s))
}

/// Whether a token is an app password for Files over WebDAV.
pub fn is_webdav(scope: &str) -> bool {
    has_scope(scope, SCOPE_FILES_WEBDAV)
}

/// Whether a token is an app password for calendars over CalDAV.
pub fn is_caldav(scope: &str) -> bool {
    has_scope(scope, SCOPE_CALENDAR_DAV)
}

/// Whether a token is an app password for contacts over CardDAV.
pub fn is_carddav(scope: &str) -> bool {
    has_scope(scope, SCOPE_CONTACTS_DAV)
}

/// Whether a token is an app password (Files, calendars, contacts or any of
/// them together): what `/dav/` accepts as a Basic password.
pub fn is_app_password(scope: &str) -> bool {
    is_webdav(scope) || is_caldav(scope) || is_carddav(scope)
}

/// The stored scope list of a new app password: the DAV scopes asked for
/// (a space-separated list), in canonical order without duplicates. Err for
/// an empty list or any other scope.
pub fn dav_scope_list(requested: &str) -> Result<String, String> {
    let asked: Vec<&str> = requested.split_whitespace().collect();
    if let Some(bad) = asked.iter().find(|s| !DAV_SCOPES.contains(s)) {
        return Err(format!("Unknown scope: {bad}"));
    }
    let list: Vec<&str> = DAV_SCOPES.iter().copied().filter(|s| asked.contains(s)).collect();
    if list.is_empty() {
        return Err("Choose at least one scope".to_string());
    }
    Ok(list.join(" "))
}

/// Whether the user's own password change revokes the token: agent tokens
/// (they read mail) and app passwords (they read and change files and
/// calendars and contacts), not badge tokens (the unread count only).
pub fn revoked_by_password_change(scope: &str) -> bool {
    is_mcp(scope) || is_app_password(scope)
}

/// The stored scope list of a new MCP token: the requested MCP scopes in
/// canonical order, without duplicates. Err for an empty list or an unknown
/// (or badge) scope.
pub fn mcp_scope_list(requested: &[String]) -> Result<String, String> {
    if let Some(bad) = requested.iter().find(|s| !MCP_SCOPES.contains(&s.as_str())) {
        return Err(format!("Unknown scope: {bad}"));
    }
    let list: Vec<&str> = MCP_SCOPES.iter().copied().filter(|s| requested.iter().any(|r| r == s)).collect();
    if list.is_empty() {
        return Err("Choose at least one scope".to_string());
    }
    Ok(list.join(" "))
}
/// Whether going from scope list `old` to `new` adds a scope.
pub fn widens(old: &str, new: &str) -> bool {
    new.split_whitespace().any(|s| !has_scope(old, s))
}

/// Tokens one user may have: badge tokens, agent tokens and WebDAV app
/// passwords together.
pub const MAX_PER_USER: u32 = 25;

/// An agent (MCP) token unused this long stops working (seconds; 90 days).
/// Badge tokens do not expire: they read only the unread count.
pub const MCP_IDLE_EXPIRY_SECS: i64 = 90 * 24 * 3600;

/// How long an app password (Files, calendars or contacts) may go unused before it
/// stops working (seconds; `FILES_WEBDAV_IDLE_DAYS`, 90 days by default; 0:
/// never). An app password left on a laptop or phone that was sold or lost
/// should not work for ever.
static WEBDAV_IDLE_SECS: AtomicI64 = AtomicI64::new(90 * 24 * 3600);

/// Set from `FILES_WEBDAV_IDLE_DAYS` at start.
pub fn set_webdav_idle_days(days: u64) {
    WEBDAV_IDLE_SECS.store(i64::try_from(days).unwrap_or(i64::MAX / 86_400).saturating_mul(86_400), Ordering::Relaxed);
}

/// Whether a token has expired for lack of use: an MCP token or a WebDAV app
/// password whose last use (or creation, if never used) is longer ago than
/// its limit ([`MCP_IDLE_EXPIRY_SECS`], `FILES_WEBDAV_IDLE_DAYS`). Badge
/// tokens never expire.
pub fn idle_expired(scope: &str, created_at: i64, last_used_at: Option<i64>, now: i64) -> bool {
    idle_expired_after(scope, created_at, last_used_at, now, WEBDAV_IDLE_SECS.load(Ordering::Relaxed))
}

pub fn idle_expired_after(scope: &str, created_at: i64, last_used_at: Option<i64>, now: i64, webdav_secs: i64) -> bool {
    let limit = if is_mcp(scope) {
        MCP_IDLE_EXPIRY_SECS
    } else if is_app_password(scope) && webdav_secs > 0 {
        webdav_secs
    } else {
        return false;
    };
    last_used_at.unwrap_or(created_at).max(created_at) < now.saturating_sub(limit)
}

/// What kind of access a token is, as Settings → Apps & access lists it:
/// `agent` (an MCP token made by hand), `connection` (an app that connected
/// with OAuth), `caldav` (an app password for a phone: calendars, contacts
/// or both, maybe Files too),
/// `webdav` (an app password for Files) or `badge` (the unread count).
pub fn kind(scope: &str, oauth: bool) -> &'static str {
    if oauth {
        "connection"
    } else if is_mcp(scope) {
        "agent"
    } else if is_caldav(scope) || is_carddav(scope) {
        "caldav"
    } else if is_webdav(scope) {
        "webdav"
    } else {
        "badge"
    }
}

/// Whether a token's own end date (`expires_at`, any kind) has come.
pub fn past_expiry(expires_at: Option<i64>, now: i64) -> bool {
    expires_at.is_some_and(|at| at <= now)
}

/// Whether a scope list has `wanted`.
pub fn has_scope(scope: &str, wanted: &str) -> bool {
    scope.split_whitespace().any(|s| s == wanted)
}
