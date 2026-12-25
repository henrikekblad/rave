//! What the queries need to know of Google accounts (`google_accounts`):
//! the scopes a grant may hold and how a refused sign-in is marked. The
//! server's `calendar::google` (connecting, refreshing, syncing) re-exports
//! them.

/// The calendar scope alone, added to a mail sign-in that also turns the
/// calendar on (one Google sign-in for both, see `adopt`).
pub const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar";

/// Google Tasks (`crate::tasks::google`), asked for incrementally when the
/// user turns Tasks on for an account (`include_granted_scopes`: the new
/// grant holds the calendar too, so existing tokens keep working).
pub const TASKS_SCOPE: &str = "https://www.googleapis.com/auth/tasks";

/// Google Contacts (`crate::contacts::google`), asked for incrementally as
/// Tasks is, when the user turns Contacts on for an account.
pub const CONTACTS_SCOPE: &str = "https://www.googleapis.com/auth/contacts";

/// Google Drive, read only (`crate::files_import::drive`), asked for
/// incrementally when the user imports the account's Drive into Files.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";

/// Gmail over IMAP and SMTP, the scope of a mail sign-in (`fetch::oauth`).
/// A grant that holds it also serves the connected account's mail: one
/// sign-in, one refresh token, kept in step in both places (`store_grant`,
/// `FetchService::google_signed_in`).
pub const MAIL_SCOPE: &str = "https://mail.google.com/";

/// `access_expires` of an account whose refresh token Google refused
/// (`invalid_grant`: access removed, or the Google password changed). All
/// of its parts have stopped until the user signs in again, which writes a
/// real expiry. No column of its own: the access token is useless then.
pub const REFUSED: i64 = -1;

/// Whether a Google sync's error says the sign-in was refused (the refresh
/// token revoked or expired, `invalid_grant`), or the account is marked so
/// (`access_expires`, [`REFUSED`]): only signing in again fixes it. Other
/// refusals of the token endpoint (`invalid_client` after the client secret
/// changed, 429) are not the user's to fix by signing in.
pub fn is_sign_in_error(error: Option<&str>, access_expires: i64) -> bool {
    access_expires == REFUSED || error.is_some_and(|e| e.contains("invalid_grant"))
}

/// Whether a grant holds the calendar (`None`: not known, an account
/// connected before scopes were kept, always for the calendar).
pub fn has_calendar_scope(scopes: Option<&str>) -> bool {
    scopes.is_none_or(|s| s.split_whitespace().any(|x| x == CALENDAR_SCOPE))
}
