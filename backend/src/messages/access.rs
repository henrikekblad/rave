//! Who may read or change mail: the IMAP login of a session, folder ids
//! and names checked against shared mailboxes and agents' sessions, and
//! flags from the client. For the web (`routes::messages` and the other
//! mail routes), AI agents (`crate::mcp`) and the features both use.

use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::imap::client::ImapCredentials;

// ---------------------------------------------------------------------------
// Helper: build IMAP credentials from session + config
// ---------------------------------------------------------------------------

pub(crate) fn build_creds(session: &SessionState) -> ImapCredentials {
    session.imap_creds()
}

// ---------------------------------------------------------------------------
// Helper: validate IMAP flags from client input
// ---------------------------------------------------------------------------

/// Returns `true` if `flag` is a syntactically valid IMAP flag.
///
/// Accepts RFC 3501 system flags (`\Seen`, `\Answered`, `\Flagged`,
/// `\Deleted`, `\Draft`, `\Recent`) and keyword atoms (`Junk`,
/// `$Forwarded`, `$MDNSent`, etc.).
///
/// This is a restricted safe subset of the RFC 3501 §9 atom grammar:
/// an optional leading `\` followed by `[A-Za-z0-9$_\-.+]`, capped at
/// 64 characters. The cap is well above any flag seen in practice and
/// keeps the set narrow enough to exclude whitespace, parentheses, and
/// control characters without needing to enumerate every RFC exclusion.
fn is_valid_flag(flag: &str) -> bool {
    if flag.is_empty() || flag.len() > 64 {
        return false;
    }
    // Strip optional leading backslash (system flags like \Seen).
    let atom = flag.strip_prefix('\\').unwrap_or(flag);
    !atom.is_empty()
        && atom
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'$' | b'_' | b'-' | b'+' | b'.'))
}

pub(crate) fn validate_flags(flags: &[String]) -> Result<(), AppError> {
    for flag in flags {
        if !is_valid_flag(flag) {
            return Err(AppError::BadRequest("invalid flag".to_string()));
        }
    }
    Ok(())
}

pub(crate) fn cipher_for(session: &SessionState) -> crate::folder_cipher::FolderCipher {
    crate::folder_cipher::FolderCipher::new(&session.folder_key)
}

/// The folder a request names: its id decrypted, refused (404) when it is a
/// shared mailbox's the user is not a member of (any more), or an agent's
/// session asks for a shared mailbox's its token does not reach.
pub(crate) fn folder_for(session: &SessionState, folder_id: &crate::folder_cipher::FolderId) -> Result<String, AppError> {
    let folder = cipher_for(session).decrypt(folder_id)?;
    may_read(session, &folder)?;
    Ok(folder)
}

/// [`folder_for`] for a change to the folder: a shared mailbox's needs the
/// right to change it (`shared_mailbox::guard_change`).
pub(crate) fn folder_to_change(session: &SessionState, folder_id: &crate::folder_cipher::FolderId) -> Result<String, AppError> {
    let folder = cipher_for(session).decrypt(folder_id)?;
    may_change(session, &folder)?;
    Ok(folder)
}

/// Whether the session may read `folder` (a name, not an id): refused (404)
/// in a shared mailbox the user is not a member of (any more), or for an
/// agent's session in a shared mailbox its token does not reach
/// (`shared_mailbox::agents`). A change there also needs the member's role
/// ([`may_change`]): an agent never does more than its member.
pub(crate) fn may_read(session: &SessionState, folder: &str) -> Result<(), AppError> {
    crate::shared_mailbox::guard(&session.email, folder)?;
    // An agent reaches a shared mailbox only through its token's reach
    // (ticked, allowed by an administrator, the user a member).
    if session.is_agent() && crate::shared_mailbox::is_shared(folder) && session.agent_reaches(folder).is_none() {
        return Err(AppError::NotFound("Folder not found".into()));
    }
    Ok(())
}

/// Flags on mail in `folder`: `\Seen` alone is reading (every member of a
/// shared mailbox may), any other flag a change.
pub(crate) fn may_set_flags(session: &SessionState, folder: &str, flags: &[String]) -> Result<(), AppError> {
    if flags.iter().all(|f| f.eq_ignore_ascii_case("\\Seen")) {
        may_read(session, folder)
    } else {
        may_change(session, folder)
    }
}

/// [`may_read`], and the right to change a shared mailbox's folder (403
/// `SHARED_MAILBOX_READ_ONLY` for a member who only reads).
pub(crate) fn may_change(session: &SessionState, folder: &str) -> Result<(), AppError> {
    may_read(session, folder)?;
    crate::shared_mailbox::guard_change(&session.email, folder)
}
