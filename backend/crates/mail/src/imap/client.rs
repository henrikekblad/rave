use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;

use super::connection::map_imap_error;
use super::parse::{
    envelope_text, flag_to_string, has_attachments, imap_address_to_email, name_attribute_to_string,
};
use super::message_id_cache::{Cached, FolderKey, FolderState, MessageIdCache};
pub use super::namespace::Namespaces;
use super::session_cache::{ImapSession, SessionCache};
use crate::mail_transport::MailTransport;

pub use super::error::ImapError;
pub use super::types::{
    EmailAddress, FolderStatus, FolderStatusExtended, ImapAttachment, ImapCredentials, ImapFolder,
    ImapMessageBody, ImapMessageHeader, MailboxQuota,
};

pub use super::connection::connect;

/// IMAP fetch items used for bulk header sync. Both the polling path (client.rs) and the
/// IDLE push path (idle.rs) must use this constant so the set of fetched attributes stays
/// in sync.
pub const HEADER_FETCH_ITEMS: &str =
    "(UID ENVELOPE INTERNALDATE FLAGS BODYSTRUCTURE RFC822.SIZE BODY.PEEK[HEADER.FIELDS \
     (Message-ID In-Reply-To References Content-Class x-ms-exchange-generated-message-class \
     X-Rave-Fetched-From Delivered-To X-Original-To \
     List-Id List-Unsubscribe List-Post Precedence Auto-Submitted X-Rave-Gmail-Category \
     Feedback-ID X-CSA-Complaints X-Mailgun-Sid X-SG-EID X-MC-User X-PM-Message-Id X-SES-Outgoing)])";

/// Fallback for `HEADER_FETCH_ITEMS` without BODYSTRUCTURE. Some messages have
/// a BODYSTRUCTURE the IMAP parser rejects (e.g. raw 8-bit bytes in an
/// attachment filename), which aborts the whole FETCH; fetching them without
/// it still yields a listable header, just without attachment detection.
pub const HEADER_FETCH_ITEMS_BASIC: &str =
    "(UID ENVELOPE INTERNALDATE FLAGS RFC822.SIZE BODY.PEEK[HEADER.FIELDS \
     (Message-ID In-Reply-To References Content-Class x-ms-exchange-generated-message-class \
     X-Rave-Fetched-From Delivered-To X-Original-To \
     List-Id List-Unsubscribe List-Post Precedence Auto-Submitted X-Rave-Gmail-Category \
     Feedback-ID X-CSA-Complaints X-Mailgun-Sid X-SG-EID X-MC-User X-PM-Message-Id X-SES-Outgoing)])";

#[cfg(any(test, feature = "test-support"))]
#[path = "mock.rs"]
pub mod mock;

/// How long `search_text` may run; what was found by then is returned.
pub const SEARCH_TEXT_BUDGET: std::time::Duration = std::time::Duration::from_secs(6);

/// Abstraction over IMAP operations.
///
/// Every method receives explicit connection parameters so that the trait
/// remains stateless — no persistent connections are held.
///
/// The `Send + Sync` bounds allow implementations to be shared across
/// Tokio tasks and stored in `Arc`.
#[allow(dead_code)]
#[async_trait]
pub trait ImapClient: Send + Sync {
    /// Close the connections kept for this login (see `crate::users::shutdown`).
    fn forget_account(&self, _email: &str) {}

    /// List all folders (mailboxes) on the server.
    async fn list_folders(&self, creds: &ImapCredentials) -> Result<Vec<ImapFolder>, ImapError>;

    /// The server's CAPABILITY list (`X-GM-EXT-1` on Gmail).
    async fn capabilities(&self, _creds: &ImapCredentials) -> Result<Vec<String>, ImapError> {
        Ok(Vec::new())
    }

    /// The server's namespaces (NAMESPACE, RFC 2342; see
    /// [`super::namespace`]), None for a server without the extension.
    async fn namespaces(&self, _creds: &ImapCredentials) -> Result<Option<Namespaces>, ImapError> {
        Ok(None)
    }

    /// Perform a lightweight `SELECT` on a folder to get its status
    /// (UIDVALIDITY, EXISTS count, UIDNEXT) without fetching any messages.
    async fn folder_status(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<FolderStatus, ImapError>;

    /// Fetch message headers (envelopes) for a range of UIDs in a folder.
    async fn fetch_headers(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<ImapMessageHeader>, ImapError>;

    /// Like `fetch_headers`, but without BODYSTRUCTURE (see
    /// `HEADER_FETCH_ITEMS_BASIC`). `has_attachments` is always false.
    async fn fetch_headers_basic(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<ImapMessageHeader>, ImapError>;

    /// The header facts the split inbox reads (`crate::signals`)
    /// of the messages in `uid_range`, by UID: only those header fields, no
    /// ENVELOPE or BODYSTRUCTURE (its backfill of older mail).
    async fn fetch_mail_signals(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<(u32, crate::signals::HeaderSignals)>, ImapError> {
        Ok(self
            .fetch_headers(creds, folder, uid_range)
            .await?
            .into_iter()
            .map(|h| (h.uid, h.signals.unwrap_or_default()))
            .collect())
    }

    /// Fetch the full body of a single message by UID.
    async fn fetch_body(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<ImapMessageBody, ImapError>;

    /// Add flags to a message (IMAP +FLAGS).
    async fn add_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError>;

    /// Remove flags from a message (IMAP -FLAGS).
    async fn remove_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError>;

    /// Set (replace) the flags on a message.
    async fn set_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError>;

    /// Move a message from one folder to another. Returns its UID in the
    /// destination when the server reports it (UIDPLUS `COPYUID`).
    async fn move_message(
        &self,
        creds: &ImapCredentials,
        from_folder: &str,
        uid: u32,
        to_folder: &str,
    ) -> Result<Option<u32>, ImapError>;

    /// UID of the message with this Message-ID in `folder` (the newest if several),
    /// e.g. to find a message again after a MOVE gave it a new UID.
    async fn find_uid_by_message_id(
        &self,
        _creds: &ImapCredentials,
        _folder: &str,
        _message_id: &str,
    ) -> Result<Option<u32>, ImapError> {
        Ok(None)
    }

    /// Messages matching all `words` (IMAP `SEARCH TEXT`, which Dovecot answers
    /// from its own full-text index), newest `per_folder` UIDs per folder,
    /// searched folder by folder over one connection. Folders that cannot be
    /// opened are skipped.
    async fn search_text(
        &self,
        _creds: &ImapCredentials,
        _folders: &[String],
        _words: &[String],
        _per_folder: usize,
    ) -> Result<Vec<(String, u32)>, ImapError> {
        Ok(Vec::new())
    }

    /// UIDs of every message in `folder` that has `keyword` (`UID SEARCH
    /// KEYWORD`), ascending. `keyword` must be a valid IMAP atom.
    async fn search_keyword(
        &self,
        _creds: &ImapCredentials,
        _folder: &str,
        _keyword: &str,
    ) -> Result<Vec<u32>, ImapError> {
        Ok(Vec::new())
    }

    /// UIDs of every message with this Message-ID in `folder`, oldest first
    /// (drafts are found by the Message-ID Rav gives them).
    async fn find_uids_by_message_id(
        &self,
        _creds: &ImapCredentials,
        _folder: &str,
        _message_id: &str,
    ) -> Result<Vec<u32>, ImapError> {
        Ok(Vec::new())
    }

    /// Permanently remove a message that has the `\Deleted` flag.
    async fn expunge_message(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<(), ImapError>;

    /// Add flags to multiple messages in one IMAP command.
    async fn add_flags_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        flags: &[&str],
    ) -> Result<(), ImapError>;

    /// Remove flags from multiple messages in one IMAP command.
    async fn remove_flags_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        flags: &[&str],
    ) -> Result<(), ImapError>;

    /// Add or remove keywords (tags) on messages in one IMAP command.
    ///
    /// Adding checks the folder's PERMANENTFLAGS first: when the server
    /// neither allows new keywords (`\*`) nor lists these ones, nothing is
    /// stored and `Ok(false)` comes back, so the caller can keep the tag
    /// locally instead. A server that sends no PERMANENTFLAGS is tried.
    /// Removing always runs and returns `Ok(true)`.
    async fn store_keywords(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        keywords: &[&str],
        add: bool,
    ) -> Result<bool, ImapError> {
        if add {
            self.add_flags_bulk(creds, folder, uids, keywords).await?;
        } else {
            self.remove_flags_bulk(creds, folder, uids, keywords).await?;
        }
        Ok(true)
    }

    /// Move multiple messages from one folder to another in one IMAP command.
    /// Returns (source UID, destination UID) pairs when the server reports
    /// them (UIDPLUS `COPYUID`), otherwise nothing.
    async fn move_message_bulk(
        &self,
        creds: &ImapCredentials,
        from_folder: &str,
        uids: &[u32],
        to_folder: &str,
    ) -> Result<Vec<(u32, u32)>, ImapError>;

    /// Permanently remove multiple messages that have the `\Deleted` flag,
    /// in one IMAP command.
    async fn expunge_message_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
    ) -> Result<(), ImapError>;

    /// Delete for good every message in the folder with a UID up to
    /// `last_uid` (emptying the trash or spam folder). The commands name the
    /// range `1:last_uid`, so they stay short however fragmented the folder
    /// is; mail that arrives meanwhile gets a higher UID and stays.
    async fn expunge_through(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        last_uid: u32,
    ) -> Result<(), ImapError>;

    /// Append a raw RFC822 message to a folder.
    ///
    /// If `message_id` is provided, the folder is selected after the append and a UID SEARCH
    /// by `Message-ID` header is performed to retrieve the assigned UID. Returns `Some(uid)`
    /// on success, `None` if the search returned no results or `message_id` was not given.
    async fn append_message(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        message_id: Option<&str>,
    ) -> Result<Option<u32>, ImapError>;

    /// Append a message and return where it went: (UIDVALIDITY, UID) when
    /// the server says (APPENDUID, UIDPLUS), else None.
    async fn append_located(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
    ) -> Result<Option<(u32, u32)>, ImapError> {
        self.append_message(creds, folder, message_bytes, flags, None).await.map(|_| None)
    }

    /// Append a message with an INTERNALDATE (`date`, a quoted IMAP date-time;
    /// `None`: the server's now). Used for mail fetched from other accounts.
    async fn append_dated(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        date: Option<&str>,
    ) -> Result<(), ImapError>;

    /// Create a new folder (mailbox) and subscribe to it.
    async fn create_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
    ) -> Result<(), ImapError>;

    /// Rename an existing folder.
    async fn rename_folder(
        &self,
        creds: &ImapCredentials,
        from: &str,
        to: &str,
    ) -> Result<(), ImapError>;

    /// Permanently delete a folder (mailbox).
    async fn delete_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
    ) -> Result<(), ImapError>;

    /// Subscribe to or unsubscribe from a folder.
    async fn subscribe_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
        subscribe: bool,
    ) -> Result<(), ImapError>;

    /// Fetch only UIDs and FLAGS for all messages in a folder.
    /// Used for periodic reconciliation to detect flag changes and deletions.
    async fn fetch_uids_and_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<Vec<(u32, Vec<String>)>, ImapError>;

    /// The UIDs of all messages in a folder (`UID FETCH 1:* (UID)`), for
    /// callers that only compare UIDs: no flags to send, parse and allocate.
    async fn fetch_uids(&self, creds: &ImapCredentials, folder: &str) -> Result<Vec<u32>, ImapError> {
        Ok(self.fetch_uids_and_flags(creds, folder).await?.into_iter().map(|(uid, _)| uid).collect())
    }

    /// Lightweight STATUS command to get folder metadata without SELECT.
    /// Returns UIDVALIDITY, EXISTS, UIDNEXT, UNSEEN, and HIGHESTMODSEQ.
    async fn folder_status_extended(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<FolderStatusExtended, ImapError>;

    /// Fetch only messages whose flags changed since `since_modseq` using CONDSTORE.
    /// Returns (vec of (uid, flags), new_highest_modseq).
    async fn fetch_changed_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        since_modseq: u64,
    ) -> Result<(Vec<(u32, Vec<String>)>, u64), ImapError>;

    /// Fetch mailbox quota via IMAP GETQUOTAROOT.
    /// Returns `None` if the server doesn't support quotas.
    async fn get_quota(
        &self,
        creds: &ImapCredentials,
    ) -> Result<Option<MailboxQuota>, ImapError>;

    /// Fetch the total size of all messages in a folder via UID FETCH 1:* (RFC822.SIZE).
    async fn fetch_folder_size(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<u64, ImapError>;

    /// Mark every message in a folder as read via UID STORE 1:* +FLAGS (\Seen).
    async fn mark_all_read(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<(), ImapError>;

    /// Fetch the raw RFC 822 bytes of a single message by UID.
    /// Used to submit the message to rspamd for spam/ham learning.
    async fn fetch_raw_bytes(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<Vec<u8>, ImapError>;

    /// A message's attachments for the search index: every attachment, with
    /// its data (decoded) only where `want(content_type, filename, size)`
    /// says so; the others come with empty data. The default fetches the
    /// whole message; the real client fetches only the wanted parts.
    async fn fetch_attachments(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        want: &WantPart<'_>,
    ) -> Result<Vec<ImapAttachment>, ImapError> {
        let body = self.fetch_body(creds, folder, uid).await?;
        Ok(keep_wanted(body.attachments, want))
    }

    /// Append an imported message (`crate::fetch::import`): as `append_dated`,
    /// and the UID the server gave it when it says so (APPENDUID, UIDPLUS).
    async fn append_import(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        date: Option<&str>,
    ) -> Result<Option<u32>, ImapError> {
        self.append_dated(creds, folder, message_bytes, flags, date).await.map(|()| None)
    }

    /// A folder's PERMANENTFLAGS (`\*`: new keywords can be stored there).
    async fn permanent_flags(&self, _creds: &ImapCredentials, _folder: &str) -> Result<Vec<String>, ImapError> {
        Ok(vec!["\\*".into()])
    }

    /// UIDs of the messages in `folder` whose header `name` has `value`
    /// (both plain atoms: letters, digits and `-`; used for X-GM-MSGID).
    async fn find_uids_by_header(&self, _creds: &ImapCredentials, _folder: &str, _name: &str, _value: &str) -> Result<Vec<u32>, ImapError> {
        Ok(Vec::new())
    }

    /// Of `uids` in `folder`, those whose header `name` contains `value`
    /// (plain atoms, as [`find_uids_by_header`](Self::find_uids_by_header)),
    /// searched among these messages only.
    async fn find_uids_by_header_in(&self, creds: &ImapCredentials, folder: &str, uids: &[u32], name: &str, value: &str) -> Result<Vec<u32>, ImapError> {
        let found = self.find_uids_by_header(creds, folder, name, value).await?;
        Ok(found.into_iter().filter(|u| uids.contains(u)).collect())
    }

    /// The messages of `folder` older than `before` (a day, see
    /// `crate::auto_empty`): counted from when they were put in the folder
    /// where the server knows that for the folder (SAVEDATE, RFC 8514:
    /// `SAVEDBEFORE`), else from their INTERNALDATE (`BEFORE`). With
    /// `remove` they are deleted for good, and only they: `\Deleted` +
    /// `UID EXPUNGE` of these UIDs (UIDPLUS). A server without UIDPLUS gets
    /// a plain EXPUNGE only while no other message in the folder is marked
    /// `\Deleted` (it would go too); otherwise nothing is removed and the
    /// error is [`EXPIRE_UNSAFE`]. Search and removal share one session, so
    /// the UIDs cannot have been renumbered in between.
    async fn expire_before(&self, _creds: &ImapCredentials, _folder: &str, _before: chrono::NaiveDate, _remove: bool) -> Result<Expiry, ImapError> {
        Err(ImapError::ProtocolError("Not supported".into()))
    }
}

/// What [`ImapClient::expire_before`] found (and removed, when asked to).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Expiry {
    /// The messages older than the day, ascending.
    pub uids: Vec<u32>,
    /// Counted from when they were put in the folder (SAVEDATE); false: from
    /// their INTERNALDATE.
    pub by_save_date: bool,
}

/// The server has no UIDPLUS and other messages in the folder are marked
/// `\Deleted`: a plain EXPUNGE would remove them as well, so nothing was.
pub const EXPIRE_UNSAFE: &str =
    "The mail server cannot remove only these messages (no UIDPLUS) while others in the folder are marked deleted: nothing was removed";

/// Whether a header name or value may go into a SEARCH unquoted.
fn plain_atom(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A folder name as an IMAP quoted string (`None` for line breaks or NUL).
fn quoted_folder(name: &str) -> Option<String> {
    (!name.is_empty() && !name.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)))
        .then(|| format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// APPEND that reads the tagged OK's APPENDUID (async-imap's `append` drops
/// it): (UIDVALIDITY, UID) of the new message.
async fn append_with_uid<T>(
    session: &mut async_imap::Session<T>,
    folder: &str,
    flags: &[&str],
    date: Option<&str>,
    content: &[u8],
) -> Result<Option<(u32, u32)>, async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    use async_imap::error::Error;
    use async_imap::imap_proto::types::{ResponseCode, Status, UidSetMember};
    use async_imap::imap_proto::Response;
    use tokio::io::AsyncWriteExt;
    let mailbox = quoted_folder(folder).ok_or(Error::Append)?;
    let flags = if flags.is_empty() { String::new() } else { format!(" ({})", flags.join(" ")) };
    let date = date.map(|d| format!(" {d}")).unwrap_or_default();
    let id = session.run_command(format!("APPEND {mailbox}{flags}{date} {{{}}}", content.len())).await?;
    let done = |status: &Status, text: String| match status {
        Status::No => Error::No(text),
        _ => Error::Bad(text),
    };
    loop {
        let Some(resp) = session.read_response().await? else { return Err(Error::ConnectionLost) };
        match resp.parsed() {
            Response::Continue { .. } => break,
            Response::Done { tag, status, information, .. } if *tag == id => {
                return Err(done(status, information.as_ref().map(|i| i.to_string()).unwrap_or_default()));
            }
            _ => {}
        }
    }
    session.get_mut().write_all(content).await?;
    session.get_mut().write_all(b"\r\n").await?;
    session.get_mut().flush().await?;
    loop {
        let Some(resp) = session.read_response().await? else { return Err(Error::ConnectionLost) };
        if let Response::Done { tag, status, code, information } = resp.parsed()
            && *tag == id
        {
            if *status != Status::Ok {
                return Err(done(status, information.as_ref().map(|i| i.to_string()).unwrap_or_default()));
            }
            return Ok(match code {
                Some(ResponseCode::AppendUid(validity, set)) => match set.as_slice() {
                    [UidSetMember::Uid(uid)] => Some((*validity, *uid)),
                    _ => None,
                },
                _ => None,
            });
        }
    }
}

/// Which attachment parts to fetch: `(content_type, filename, decoded size)`.
pub type WantPart<'w> = dyn for<'a, 'b> Fn(&'a str, Option<&'b str>, u64) -> bool + Send + Sync + 'w;

/// `attachments` with the data of those `want` does not accept dropped.
fn keep_wanted(attachments: Vec<ImapAttachment>, want: &WantPart<'_>) -> Vec<ImapAttachment> {
    attachments
        .into_iter()
        .map(|mut a| {
            if !want(&a.content_type, a.filename.as_deref(), a.data.len() as u64) {
                a.data = Vec::new();
            }
            a
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Real implementation backed by async-imap
// ---------------------------------------------------------------------------

/// Production IMAP client that uses `async-imap` and `mail-parser`.
///
/// Holds a session cache so that one authenticated connection per account is
/// reused across consecutive requests instead of creating a new TCP+TLS+LOGIN
/// sequence every time.
pub struct RealImapClient {
    cache: SessionCache,
    /// Shared by all of a login's connections, which a run opens and drops.
    message_ids: MessageIdCache,
    /// Each server and login's namespaces (`host:port/login` → None for a
    /// server without NAMESPACE), asked once: they change only with the
    /// server's configuration. A server that advertises NAMESPACE but
    /// refuses it or answers what the parser cannot read is taken as one
    /// without, until the time kept with it ([`NAMESPACE_RETRY`]).
    namespaces: std::sync::Mutex<std::collections::HashMap<String, KnownNamespaces>>,
    transport: Arc<MailTransport>,
}

impl RealImapClient {
    /// Put the session back after a command, also when the server refused it
    /// (`NO`/`BAD`: the connection is fine); drop it on any other error.
    fn finish<R>(&self, creds: &ImapCredentials, session: ImapSession, result: Result<R, async_imap::error::Error>) -> Result<R, ImapError> {
        if result.as_ref().is_ok() || result.as_ref().is_err_and(refused) {
            self.cache.release(creds, session);
        }
        result.map_err(map_imap_error)
    }

    /// `UID MOVE`, or on a server without MOVE but with UIDPLUS, `UID COPY`,
    /// `\Deleted` and `UID EXPUNGE` of just these UIDs. A server with
    /// neither is refused: a plain EXPUNGE would also remove every other
    /// message flagged `\Deleted` in the folder. Returns the (source,
    /// destination) UID pairs the server reported.
    async fn move_uids(
        &self,
        creds: &ImapCredentials,
        from_folder: &str,
        uid_set: &str,
        to_folder: &str,
    ) -> Result<Vec<(u32, u32)>, ImapError> {
        let mut session = self.session(creds).await?;
        session.select(from_folder).await.map_err(map_imap_error)?;
        let support = match session.capabilities().await {
            Ok(caps) => MoveCaps { moves: caps.has_str("MOVE"), uidplus: caps.has_str("UIDPLUS") },
            Err(e) => return Err(map_imap_error(e)),
        };
        let result = move_uid_set(&mut session, support, uid_set, to_folder).await;
        match result {
            Ok(pairs) => {
                self.cache.release(creds, session);
                Ok(pairs)
            }
            Err(MoveFailure::Imap(e)) => self.finish(creds, session, Err(e)),
            Err(MoveFailure::Unsupported) => {
                self.cache.release(creds, session);
                Err(ImapError::ProtocolError(MOVE_UNSUPPORTED.to_string()))
            }
            Err(MoveFailure::CopiedNotRemoved(e)) => {
                let detail = e.to_string();
                let _ = self.finish(creds, session, Err::<(), _>(e));
                Err(copied_not_removed(to_folder, &detail))
            }
        }
    }

    /// [`uids_with_message_id`] in `folder`, with what this client remembers.
    async fn uids_with_message_id(&self, creds: &ImapCredentials, folder: &str, message_id: &str) -> Result<Vec<u32>, ImapError> {
        let mut session = self.session(creds).await?;
        let mailbox = session.examine(folder).await.map_err(map_imap_error)?;
        let key = FolderKey {
            server: format!("{}:{}", creds.host.to_lowercase(), creds.port),
            login: creds.email.to_lowercase(),
            folder: folder.to_string(),
        };
        let result = uids_with_message_id(&mut *session, &self.message_ids, &key, folder_state(&mailbox), message_id).await;
        self.finish(creds, session, result)
    }

    pub fn new(transport: Arc<MailTransport>) -> Self {
        RealImapClient {
            cache: SessionCache::new(),
            message_ids: MessageIdCache::new(),
            namespaces: Default::default(),
            transport,
        }
    }

    async fn fetch_headers_with_items(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
        fetch_items: &str,
    ) -> Result<Vec<ImapMessageHeader>, ImapError> {
        let mut session = self.session(creds).await?;

        session
            .select(folder)
            .await
            .map_err(|e| select_error(e, folder))?;

        let headers = {
            // Fetch ENVELOPE, FLAGS, BODYSTRUCTURE (unless basic), RFC822.SIZE, and threading headers.
            // We only fetch Message-ID, In-Reply-To, and References (a few bytes per message)
            // rather than full raw headers, to keep bulk syncs lightweight.
            let mut fetch_stream = session
                .uid_fetch(uid_range, fetch_items)
                .await
                .map_err(map_imap_error)?;

            let mut fetches = Vec::new();
            while let Some(result) = fetch_stream.next().await {
                fetches.push(result.map_err(map_imap_error)?);
            }

            headers_from_fetches(&fetches, folder)
        };

        self.cache.release(creds, session);
        Ok(headers)
    }
}


/// Message headers from a header FETCH (`HEADER_FETCH_ITEMS` or
/// `HEADER_FETCH_ITEMS_BASIC`); responses without a UID are skipped.
fn headers_from_fetches(fetches: &[async_imap::types::Fetch], folder: &str) -> Vec<ImapMessageHeader> {
    let mut headers = Vec::with_capacity(fetches.len());
    for fetch in fetches {
        let uid = match fetch.uid {
            Some(u) => u,
            None => continue,
        };

        // Parse threading headers from the small HEADER.FIELDS response.
        let raw_header_bytes = fetch.header();
        let parsed_threading = raw_header_bytes.and_then(|raw| {
            mail_parser::MessageParser::default().parse(raw)
        });

        let (subject, from, to, cc, date) = if let Some(env) = fetch.envelope() {
            let subject = env.subject.as_deref().map(envelope_text);

            let from: Vec<EmailAddress> = env
                .from
                .as_ref()
                .map(|addrs| addrs.iter().map(imap_address_to_email).collect())
                .unwrap_or_default();

            let to: Vec<EmailAddress> = env
                .to
                .as_ref()
                .map(|addrs| addrs.iter().map(imap_address_to_email).collect())
                .unwrap_or_default();

            let cc: Vec<EmailAddress> = env
                .cc
                .as_ref()
                .map(|addrs| addrs.iter().map(imap_address_to_email).collect())
                .unwrap_or_default();

            let date = env
                .date
                .as_ref()
                .and_then(|b| std::str::from_utf8(b).ok())
                .map(|s| s.to_string());

            (subject, from, to, cc, date)
        } else {
            // No envelope — we can't fill subject/from/to/date from the
            // small threading-only header fetch, so leave them empty.
            // They'll be populated when the user opens the message body.
            tracing::warn!(
                uid = uid,
                folder = %folder,
                "ENVELOPE missing for message, headers will be empty until body is fetched"
            );
            (None, vec![], vec![], vec![], None)
        };

        // Listed at the arrival time (see `effective_date_epoch`, #163); the
        // date the list shows follows. The reading pane shows the Date header.
        let header_epoch = date.as_deref().map(crate::db::messages::parse_date_epoch).unwrap_or(0);
        let arrival = fetch.internal_date();
        let date_epoch = crate::db::messages::effective_date_epoch(
            header_epoch,
            arrival.map(|d| d.timestamp()),
            chrono::Utc::now().timestamp(),
        );
        let date = match arrival {
            Some(at) if date_epoch != header_epoch => Some(at.to_rfc2822()),
            _ => date,
        };

        // Extract threading headers from the small HEADER.FIELDS response.
        let message_id = parsed_threading.as_ref().and_then(|p| {
            p.message_id().map(|s| format!("<{s}>"))
        });
        let in_reply_to = parsed_threading.as_ref().and_then(|p| {
            let val = p.in_reply_to();
            val.as_text().map(|s| format!("<{s}>"))
        });
        let references = parsed_threading.as_ref().and_then(|p| {
            let val = p.references();
            val.as_text_list()
                .map(|list| list.iter().map(|s| format!("<{s}>")).collect::<Vec<_>>().join(" "))
                .or_else(|| val.as_text().map(|s| format!("<{s}>")))
        });

        // Detect Outlook/Exchange reaction emails from headers.
        let reaction = raw_header_bytes.and_then(|raw| {
            let header_str = std::str::from_utf8(raw).ok()?;
            let lower = header_str.to_lowercase();
            let is_reaction = lower.contains("content-class: activitynotification")
                || lower.contains("urn:content-class:reaction");
            if !is_reaction {
                return None;
            }
            let subj = subject.as_deref().unwrap_or("").to_lowercase();
            let emoji = match subj.trim() {
                s if s.contains("like") => "\u{1f44d}",
                s if s.contains("heart") || s.contains("love") => "\u{2764}\u{fe0f}",
                s if s.contains("laugh") => "\u{1f604}",
                s if s.contains("surprised") || s.contains("wow") => "\u{1f62e}",
                s if s.contains("sad") => "\u{1f622}",
                s if s.contains("angry") => "\u{1f620}",
                _ => "\u{1f44d}",
            };
            Some(emoji.to_string())
        });

        let flags: Vec<String> = fetch.flags().map(|f| flag_to_string(&f)).collect();

        let has_attach = fetch
            .bodystructure()
            .map(|bs| has_attachments(bs))
            .unwrap_or(false);

        let size = fetch.size.unwrap_or(0);

        headers.push(ImapMessageHeader {
            uid,
            subject,
            from,
            to,
            date,
            date_epoch,
            flags,
            has_attachments: has_attach,
            size,
            message_id,
            in_reply_to,
            references,
            cc,
            reaction,
            fetched_from: raw_header_bytes.map(crate::headers::fetched_from_in),
            delivered_to: raw_header_bytes.map(crate::headers::envelope_recipients_in).unwrap_or_default(),
            arrived: arrival.map(|d| d.timestamp()),
            signals: raw_header_bytes.map(crate::signals::HeaderSignals::from_header_block),
        });
    }
    headers
}

// ---- Trait implementation -------------------------------------------------

impl RealImapClient {
    /// A logged-in session for `creds`: the kept one when it is fresh, else a
    /// new connection. Give it back with `self.cache.release` after a
    /// successful operation; drop it on an error (never reuse a broken one).
    async fn session(&self, creds: &ImapCredentials) -> Result<ImapSession, ImapError> {
        let target = self.transport.imap_connect_target(&creds.host, creds.port, creds.tls).await.map_err(|e| {
            tracing::warn!(error = %e, host = creds.host, port = creds.port, "IMAP server refused by policy");
            ImapError::ConnectionFailed(crate::error::ConnectError::Unreachable)
        })?;
        self.cache.acquire(creds, &target, &self.transport.imap_connector).await
    }
}

/// A server and login's namespaces as [`RealImapClient`] keeps them, and
/// until when (None: for good).
type KnownNamespaces = (Option<Namespaces>, Option<std::time::Instant>);

/// How long a server whose NAMESPACE failed ([`namespace_unsupported`])
/// is taken as one without it before it is asked again: not on every send
/// and folder list, each of which would otherwise open a connection for it.
const NAMESPACE_RETRY: std::time::Duration = std::time::Duration::from_secs(3600);

/// A NAMESPACE failure that will not go away by asking again soon: the
/// server refused it (NO, BAD), or answered something the parser cannot
/// read, which the response stream reports as `ErrorKind::Other`
/// (async-imap's `ImapStream::decode`); a dropped connection comes as
/// another kind (end of file, reset) and is not remembered.
fn namespace_unsupported(e: &async_imap::error::Error) -> bool {
    refused(e) || matches!(e, async_imap::error::Error::Io(io) if io.kind() == std::io::ErrorKind::Other)
}

/// NAMESPACE on a session, when the server advertises it (Stalwart does so
/// only after login, which a session is). A refusal is an error here;
/// the caller decides how long to remember it.
async fn read_namespaces<S>(session: &mut async_imap::Session<S>) -> async_imap::error::Result<Option<Namespaces>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    if !session.capabilities().await?.has_str("NAMESPACE") {
        return Ok(None);
    }
    let id = session.run_command("NAMESPACE").await?;
    let mut found = None;
    while let Some(resp) = session.read_response().await? {
        match resp.parsed() {
            async_imap::imap_proto::Response::Namespace(n) => found = Some(super::namespace::from_response(n)),
            async_imap::imap_proto::Response::Done { tag, status, information, .. } if tag == &id => {
                if *status != async_imap::imap_proto::Status::Ok {
                    return Err(async_imap::error::Error::No(information.as_deref().unwrap_or("NAMESPACE refused").to_string()));
                }
                break;
            }
            _ => {}
        }
    }
    // An OK without the untagged answer: as a server without namespaces.
    Ok(found)
}

/// The STATUS items of `folder_status_extended`: HIGHESTMODSEQ only for a
/// server with CONDSTORE.
fn status_items(condstore: bool) -> &'static str {
    if condstore {
        "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ)"
    } else {
        "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN)"
    }
}

/// A failed SELECT: a folder the server does not have is `FolderNotFound`
/// (servers word it differently), anything else as usual.
fn select_error(e: async_imap::error::Error, folder: &str) -> ImapError {
    match &e {
        async_imap::error::Error::No(msg) => {
            let msg = msg.to_lowercase();
            if ["not found", "doesn't exist", "does not exist", "no such"].iter().any(|w| msg.contains(w)) {
                return ImapError::FolderNotFound(folder.to_string());
            }
            map_imap_error(e)
        }
        _ => map_imap_error(e),
    }
}

#[async_trait]
impl ImapClient for RealImapClient {
    fn forget_account(&self, email: &str) {
        self.cache.forget(email);
    }

    async fn folder_status(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<FolderStatus, ImapError> {
        let mut session = self.session(creds).await?;

        let mailbox = session
            .select(folder)
            .await
            .map_err(|e| select_error(e, folder))?;

        let uid_validity = mailbox.uid_validity.unwrap_or(0);
        let exists = mailbox.exists;
        let uid_next = mailbox.uid_next.unwrap_or(0);

        self.cache.release(creds, session);
        Ok(FolderStatus {
            uid_validity,
            exists,
            uid_next,
        })
    }

    async fn list_folders(&self, creds: &ImapCredentials) -> Result<Vec<ImapFolder>, ImapError> {
        let mut session = self.session(creds).await?;

        let folders = {
            let names_stream = session
                .list(Some(""), Some("*"))
                .await
                .map_err(map_imap_error)?;

            let mut names_stream = std::pin::pin!(names_stream);
            let mut names = Vec::new();
            while let Some(result) = names_stream.next().await {
                names.push(result.map_err(map_imap_error)?);
            }

            names
                .iter()
                .filter(|n| {
                    !n.attributes()
                        .iter()
                        .any(|a| matches!(a, async_imap::types::NameAttribute::NoSelect))
                })
                .map(|n| ImapFolder {
                    name: n.name().to_string(),
                    delimiter: n.delimiter().map(|d| d.to_string()),
                    attributes: n
                        .attributes()
                        .iter()
                        .map(name_attribute_to_string)
                        .collect(),
                })
                .collect()
        };

        self.cache.release(creds, session);
        Ok(folders)
    }

    async fn capabilities(&self, creds: &ImapCredentials) -> Result<Vec<String>, ImapError> {
        let mut session = self.session(creds).await?;
        let result = session.capabilities().await.map(|caps| {
            caps.iter()
                .filter_map(|c| match c {
                    async_imap::types::Capability::Atom(a) => Some(a.to_string()),
                    _ => None,
                })
                .collect()
        });
        self.finish(creds, session, result)
    }

    async fn namespaces(&self, creds: &ImapCredentials) -> Result<Option<Namespaces>, ImapError> {
        let key = format!("{}:{}/{}", creds.host.to_lowercase(), creds.port, creds.email.to_lowercase());
        if let Some((known, until)) = self.namespaces.lock().unwrap().get(&key)
            && until.is_none_or(|t| std::time::Instant::now() < t)
        {
            return Ok(known.clone());
        }
        let mut session = self.session(creds).await?;
        let (found, until) = match read_namespaces(&mut session).await {
            Ok(found) => {
                self.cache.release(creds, session);
                (found, None)
            }
            Err(e) if namespace_unsupported(&e) => {
                tracing::warn!(error = %e, "The mail server advertises NAMESPACE but did not answer it; going by folder names for now");
                if refused(&e) {
                    self.cache.release(creds, session);
                }
                (None, Some(std::time::Instant::now() + NAMESPACE_RETRY))
            }
            Err(e) => return Err(map_imap_error(e)),
        };
        self.namespaces.lock().unwrap().insert(key, (found.clone(), until));
        Ok(found)
    }

    async fn fetch_headers(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<ImapMessageHeader>, ImapError> {
        self.fetch_headers_with_items(creds, folder, uid_range, HEADER_FETCH_ITEMS).await
    }

    async fn fetch_headers_basic(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<ImapMessageHeader>, ImapError> {
        self.fetch_headers_with_items(creds, folder, uid_range, HEADER_FETCH_ITEMS_BASIC).await
    }

    async fn fetch_mail_signals(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid_range: &str,
    ) -> Result<Vec<(u32, crate::signals::HeaderSignals)>, ImapError> {
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(|e| select_error(e, folder))?;
        let items = format!("(UID BODY.PEEK[HEADER.FIELDS ({})])", crate::signals::FETCH_FIELDS);
        let found = {
            let mut stream = session.uid_fetch(uid_range, &items).await.map_err(map_imap_error)?;
            let mut found = Vec::new();
            while let Some(result) = stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                if let Some(uid) = fetch.uid {
                    found.push((uid, crate::signals::HeaderSignals::from_header_block(fetch.header().unwrap_or_default())));
                }
            }
            found
        };
        self.cache.release(creds, session);
        Ok(found)
    }

    async fn fetch_body(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<ImapMessageBody, ImapError> {
        let mut session = self.session(creds).await?;

        session
            .select(folder)
            .await
            .map_err(|e| select_error(e, folder))?;

        let uid_str = uid.to_string();
        let body = {
            let mut fetch_stream = session
                .uid_fetch(&uid_str, "(UID BODY.PEEK[])")
                .await
                .map_err(map_imap_error)?;

            let mut fetches = Vec::new();
            while let Some(result) = fetch_stream.next().await {
                fetches.push(result.map_err(map_imap_error)?);
            }

            let fetch = fetches.first().ok_or(ImapError::MessageNotFound {
                uid,
                folder: folder.to_string(),
            })?;

            let raw = fetch.body().ok_or_else(|| {
                ImapError::ProtocolError("BODY[] not returned by server".to_string())
            })?;

            super::mime_guard::guarded(folder, uid, || parse_body(uid, raw))
                .unwrap_or_else(|| Err(ImapError::ProtocolError("failed to parse RFC822 message".to_string())))?
        };

        self.cache.release(creds, session);
        Ok(body)
    }

    async fn add_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        let uid_str = uid.to_string();
        let flags_str = format!("+FLAGS ({})", flags.join(" "));
        store_uids(&mut session, &uid_str, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(())
    }

    async fn remove_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        let uid_str = uid.to_string();
        let flags_str = format!("-FLAGS ({})", flags.join(" "));
        store_uids(&mut session, &uid_str, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(())
    }

    async fn set_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        flags: &[&str],
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;

        session.select(folder).await.map_err(map_imap_error)?;

        let uid_str = uid.to_string();
        let flags_str = format!("FLAGS ({})", flags.join(" "));
        store_uids(&mut session, &uid_str, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(())
    }

    async fn find_uid_by_message_id(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_id: &str,
    ) -> Result<Option<u32>, ImapError> {
        if super::parse::quoted_message_id(message_id).is_none() {
            return Ok(None);
        }
        let uids = self.uids_with_message_id(creds, folder, message_id).await?;
        Ok(uids.into_iter().max())
    }

    async fn search_text(
        &self,
        creds: &ImapCredentials,
        folders: &[String],
        words: &[String],
        per_folder: usize,
    ) -> Result<Vec<(String, u32)>, ImapError> {
        let criteria: Vec<String> = words
            .iter()
            .filter(|w| !w.is_empty())
            .map(|w| format!("TEXT \"{}\"", w.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect();
        if criteria.is_empty() || folders.is_empty() {
            return Ok(Vec::new());
        }
        let query = format!("CHARSET UTF-8 {}", criteria.join(" "));
        let mut session = self.session(creds).await?;
        let mut hits = Vec::new();
        // A time budget instead of an outer timeout, so the folders searched in
        // time still give their hits (an outer timeout threw them all away).
        let deadline = tokio::time::Instant::now() + SEARCH_TEXT_BUDGET;
        for folder in folders {
            let step = async {
                session.examine(folder).await?;
                session.uid_search(&query).await
            };
            match tokio::time::timeout_at(deadline, step).await {
                Ok(Ok(uids)) => {
                    let mut uids: Vec<u32> = uids.into_iter().collect();
                    uids.sort_unstable_by(|a, b| b.cmp(a));
                    hits.extend(uids.into_iter().take(per_folder).map(|u| (folder.clone(), u)));
                }
                Ok(Err(e)) => tracing::debug!(folder = %folder, error = %e, "Server search failed in folder"),
                Err(_) => {
                    // Out of time mid-command: the connection's state is unknown, so
                    // it is dropped instead of going back to the cache.
                    tracing::debug!(folder = %folder, hits = hits.len(), "Server search out of time");
                    return Ok(hits);
                }
            }
        }
        self.cache.release(creds, session);
        Ok(hits)
    }

    async fn search_keyword(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        keyword: &str,
    ) -> Result<Vec<u32>, ImapError> {
        if !crate::tag_keywords::is_tag_keyword(keyword) {
            return Err(ImapError::ProtocolError(format!("Not a keyword: {keyword}")));
        }
        let mut session = self.session(creds).await?;
        session.examine(folder).await.map_err(map_imap_error)?;
        let uids = session.uid_search(format!("KEYWORD {keyword}")).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        let mut uids: Vec<u32> = uids.into_iter().collect();
        uids.sort_unstable();
        Ok(uids)
    }

    async fn find_uids_by_message_id(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_id: &str,
    ) -> Result<Vec<u32>, ImapError> {
        if super::parse::quoted_message_id(message_id).is_none() {
            return Ok(Vec::new());
        }
        let uids = self.uids_with_message_id(creds, folder, message_id).await?;
        Ok(uids)
    }

    async fn move_message(
        &self,
        creds: &ImapCredentials,
        from_folder: &str,
        uid: u32,
        to_folder: &str,
    ) -> Result<Option<u32>, ImapError> {
        let pairs = self.move_uids(creds, from_folder, &uid.to_string(), to_folder).await?;
        Ok(super::copyuid::lookup(&pairs, uid))
    }

    async fn expunge_message(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;

        session.select(folder).await.map_err(map_imap_error)?;

        let result = delete_uids(&mut session, &uid.to_string()).await;
        self.finish(creds, session, result)
    }

    async fn add_flags_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        flags: &[&str],
    ) -> Result<(), ImapError> {
        if uids.is_empty() {
            return Ok(());
        }
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        let uid_set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let flags_str = format!("+FLAGS ({})", flags.join(" "));
        store_uids(&mut session, &uid_set, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(())
    }

    async fn remove_flags_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        flags: &[&str],
    ) -> Result<(), ImapError> {
        if uids.is_empty() {
            return Ok(());
        }
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        let uid_set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let flags_str = format!("-FLAGS ({})", flags.join(" "));
        store_uids(&mut session, &uid_set, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(())
    }

    async fn store_keywords(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
        keywords: &[&str],
        add: bool,
    ) -> Result<bool, ImapError> {
        if uids.is_empty() || keywords.is_empty() {
            return Ok(true);
        }
        let mut session = self.session(creds).await?;
        let mailbox = session.select(folder).await.map_err(map_imap_error)?;
        if add && !keywords_permitted(&mailbox.permanent_flags, keywords) {
            self.cache.release(creds, session);
            return Ok(false);
        }

        let uid_set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let flags_str = format!("{}FLAGS.SILENT ({})", if add { '+' } else { '-' }, keywords.join(" "));
        store_uids(&mut session, &uid_set, &flags_str).await.map_err(map_imap_error)?;

        self.cache.release(creds, session);
        Ok(true)
    }

    async fn move_message_bulk(
        &self,
        creds: &ImapCredentials,
        from_folder: &str,
        uids: &[u32],
        to_folder: &str,
    ) -> Result<Vec<(u32, u32)>, ImapError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let uid_set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        self.move_uids(creds, from_folder, &uid_set, to_folder).await
    }

    async fn expunge_message_bulk(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uids: &[u32],
    ) -> Result<(), ImapError> {
        if uids.is_empty() {
            return Ok(());
        }
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        // Runs as ranges (1:500,502): a whole folder's UIDs stay one short command.
        let uid_set = crate::fetch::remote::uid_set(uids);
        let result = delete_uids(&mut session, &uid_set).await;
        self.finish(creds, session, result)
    }

    async fn expunge_through(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        last_uid: u32,
    ) -> Result<(), ImapError> {
        if last_uid == 0 {
            return Ok(());
        }
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;
        let result = delete_uids(&mut session, &format!("1:{last_uid}")).await;
        self.finish(creds, session, result)
    }

    async fn append_message(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        message_id: Option<&str>,
    ) -> Result<Option<u32>, ImapError> {
        let mut session = self.session(creds).await?;

        let appended = append_with_uid(&mut session, folder, flags, None, message_bytes)
            .await
            .map_err(map_imap_error)?;

        // The UID the server gave it (APPENDUID); else, when the caller
        // provided the Message-ID it embedded in the RFC822, SELECT the folder
        // and search by that header (the newest is the one just appended).
        let uid = if let Some((_, uid)) = appended {
            Some(uid)
        } else if let Some(mid) = message_id {
            session.select(folder).await.map_err(map_imap_error)?;
            let uids = session
                .uid_search(format!("HEADER Message-ID {mid}"))
                .await
                .map_err(map_imap_error)?;
            uids.into_iter().max()
        } else {
            None
        };

        self.cache.release(creds, session);
        Ok(uid)
    }

    async fn append_dated(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        date: Option<&str>,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        let flags = (!flags.is_empty()).then(|| format!("({})", flags.join(" ")));
        session
            .append(folder, flags.as_deref(), date, message_bytes)
            .await
            .map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(())
    }

    async fn append_import(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
        date: Option<&str>,
    ) -> Result<Option<u32>, ImapError> {
        let mut session = self.session(creds).await?;
        let uid = append_with_uid(&mut session, folder, flags, date, message_bytes).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(uid.map(|(_, uid)| uid))
    }

    async fn append_located(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        message_bytes: &[u8],
        flags: &[&str],
    ) -> Result<Option<(u32, u32)>, ImapError> {
        let mut session = self.session(creds).await?;
        let result = append_with_uid(&mut session, folder, flags, None, message_bytes).await;
        self.finish(creds, session, result)
    }

    async fn permanent_flags(&self, creds: &ImapCredentials, folder: &str) -> Result<Vec<String>, ImapError> {
        let mut session = self.session(creds).await?;
        let mb = session.select(folder).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(mb.permanent_flags.iter().map(flag_to_string).collect())
    }

    async fn expire_before(&self, creds: &ImapCredentials, folder: &str, before: chrono::NaiveDate, remove: bool) -> Result<Expiry, ImapError> {
        let mut session = self.session(creds).await?;
        let opened = if remove { session.select(folder).await } else { session.examine(folder).await };
        let exists = match opened {
            Ok(mb) => mb.exists,
            Err(e) => return self.finish(creds, session, Err(e)),
        };
        let caps = match session.capabilities().await {
            Ok(caps) => ExpireCaps { savedate: caps.has_str("SAVEDATE"), uidplus: caps.has_str("UIDPLUS") },
            Err(e) => return self.finish(creds, session, Err(e)),
        };
        let result = if remove {
            // On its own task: a caller that gives up (the sync cycle's
            // timeout) does not cut it off between marking and expunging.
            let task = tokio::spawn(async move {
                let r = tokio::time::timeout(EXPIRE_REMOVAL_TIMEOUT, expire_selected(&mut session, caps, exists, before, true)).await;
                (session, r)
            });
            match task.await {
                Ok((s, Ok(r))) => {
                    session = s;
                    r
                }
                Ok((_, Err(_))) => return Err(ImapError::ProtocolError("Removing old messages timed out".into())),
                Err(e) => return Err(ImapError::ProtocolError(format!("Removing old messages failed: {e}"))),
            }
        } else {
            expire_selected(&mut session, caps, exists, before, false).await
        };
        match result {
            Ok(found) => {
                self.cache.release(creds, session);
                Ok(found)
            }
            Err(ExpireFailure::Imap(e)) => self.finish(creds, session, Err(e)),
            Err(ExpireFailure::Unsafe) => {
                self.cache.release(creds, session);
                Err(ImapError::ProtocolError(EXPIRE_UNSAFE.to_string()))
            }
        }
    }

    async fn find_uids_by_header(&self, creds: &ImapCredentials, folder: &str, name: &str, value: &str) -> Result<Vec<u32>, ImapError> {
        if !plain_atom(name) || !plain_atom(value) {
            return Ok(Vec::new());
        }
        let mut session = self.session(creds).await?;
        session.examine(folder).await.map_err(map_imap_error)?;
        let uids = session.uid_search(format!("HEADER {name} \"{value}\"")).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        let mut uids: Vec<u32> = uids.into_iter().collect();
        uids.sort_unstable();
        Ok(uids)
    }

    async fn find_uids_by_header_in(&self, creds: &ImapCredentials, folder: &str, uids: &[u32], name: &str, value: &str) -> Result<Vec<u32>, ImapError> {
        if uids.is_empty() || !plain_atom(name) || !plain_atom(value) {
            return Ok(Vec::new());
        }
        let mut session = self.session(creds).await?;
        session.examine(folder).await.map_err(map_imap_error)?;
        let set = crate::fetch::remote::uid_set(uids);
        let found = session.uid_search(format!("UID {set} HEADER {name} \"{value}\"")).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        let mut found: Vec<u32> = found.into_iter().filter(|u| uids.contains(u)).collect();
        found.sort_unstable();
        Ok(found)
    }

    async fn create_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        session.create(folder_name).await.map_err(map_imap_error)?;
        session
            .subscribe(folder_name)
            .await
            .map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(())
    }

    async fn rename_folder(
        &self,
        creds: &ImapCredentials,
        from: &str,
        to: &str,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        session.rename(from, to).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(())
    }

    async fn delete_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        session.delete(folder_name).await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(())
    }

    async fn subscribe_folder(
        &self,
        creds: &ImapCredentials,
        folder_name: &str,
        subscribe: bool,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        if subscribe {
            session
                .subscribe(folder_name)
                .await
                .map_err(map_imap_error)?;
        } else {
            session
                .unsubscribe(folder_name)
                .await
                .map_err(map_imap_error)?;
        }
        self.cache.release(creds, session);
        Ok(())
    }

    async fn fetch_uids_and_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<Vec<(u32, Vec<String>)>, ImapError> {
        let mut session = self.session(creds).await?;

        session
            .select(folder)
            .await
            .map_err(|e| select_error(e, folder))?;

        let results = {
            let mut fetch_stream = session
                .uid_fetch("1:*", "(UID FLAGS)")
                .await
                .map_err(map_imap_error)?;

            let mut items = Vec::new();
            while let Some(result) = fetch_stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                if let Some(uid) = fetch.uid {
                    let flags: Vec<String> = fetch.flags().map(|f| flag_to_string(&f)).collect();
                    items.push((uid, flags));
                }
            }
            items
        };

        self.cache.release(creds, session);
        Ok(results)
    }

    async fn fetch_uids(&self, creds: &ImapCredentials, folder: &str) -> Result<Vec<u32>, ImapError> {
        let mut session = self.session(creds).await?;

        session
            .select(folder)
            .await
            .map_err(|e| select_error(e, folder))?;

        // A FETCH rather than UID SEARCH ALL: the answer streams one message
        // at a time instead of one line holding every UID.
        let uids = {
            let mut fetch_stream = session.uid_fetch("1:*", "(UID)").await.map_err(map_imap_error)?;
            let mut uids = Vec::new();
            while let Some(result) = fetch_stream.next().await {
                if let Some(uid) = result.map_err(map_imap_error)?.uid {
                    uids.push(uid);
                }
            }
            uids
        };

        self.cache.release(creds, session);
        Ok(uids)
    }

    async fn folder_status_extended(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<FolderStatusExtended, ImapError> {
        let mut session = self.session(creds).await?;

        // A pooled session may still have this folder selected (a CONDSTORE
        // SELECT of an earlier cycle). Dovecot then answers STATUS from that
        // session's view, which does not include mail delivered since, so
        // the sync took the folder as unchanged and new mail waited for the
        // next client. NOOP brings the selected folder's view up to date.
        session.noop().await.map_err(map_imap_error)?;

        // HIGHESTMODSEQ only where the server has CONDSTORE: others may
        // refuse the whole STATUS. Without it highest_modseq is 0, which the
        // sync takes as "unknown" and compares the folder in full.
        let condstore = session.condstore().await.map_err(map_imap_error)?;
        let mailbox = session
            .status(folder, status_items(condstore))
            .await
            .map_err(map_imap_error)?;

        let result = FolderStatusExtended {
            uid_validity: mailbox.uid_validity.unwrap_or(0),
            exists: mailbox.exists,
            uid_next: mailbox.uid_next.unwrap_or(0),
            unseen: mailbox.unseen.unwrap_or(0),
            highest_modseq: mailbox.highest_modseq.unwrap_or(0),
        };

        self.cache.release(creds, session);
        Ok(result)
    }

    async fn fetch_changed_flags(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        since_modseq: u64,
    ) -> Result<(Vec<(u32, Vec<String>)>, u64), ImapError> {
        let mut session = self.session(creds).await?;

        // Without CONDSTORE (the sync does not call this then, as STATUS
        // gives no HIGHESTMODSEQ): every message's flags, modseq unknown.
        let condstore = session.condstore().await.map_err(map_imap_error)?;
        let mailbox = if condstore {
            session.select_condstore(folder).await
        } else {
            session.select(folder).await
        }
        .map_err(map_imap_error)?;

        let new_modseq = mailbox.highest_modseq.unwrap_or(0);
        let query = if condstore {
            format!("(UID FLAGS) (CHANGEDSINCE {since_modseq})")
        } else {
            "(UID FLAGS)".to_string()
        };

        let items = {
            let mut fetch_stream = session
                .uid_fetch("1:*", query)
                .await
                .map_err(map_imap_error)?;

            let mut items = Vec::new();
            while let Some(result) = fetch_stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                if let Some(uid) = fetch.uid {
                    let flags: Vec<String> = fetch.flags().map(|f| flag_to_string(&f)).collect();
                    items.push((uid, flags));
                }
            }
            items
        };

        self.cache.release(creds, session);
        Ok((items, new_modseq))
    }

    async fn get_quota(
        &self,
        creds: &ImapCredentials,
    ) -> Result<Option<MailboxQuota>, ImapError> {
        let mut session = self.session(creds).await?;

        // Send GETQUOTAROOT INBOX — the server responds with QUOTAROOT + QUOTA lines.
        // If the server doesn't support QUOTA, it returns NO — we treat that as None.
        let req_id = match session.run_command("GETQUOTAROOT INBOX").await {
            Ok(id) => id,
            Err(_) => {
                self.cache.release(creds, session);
                return Ok(None);
            }
        };

        let mut quota_result: Option<MailboxQuota> = None;

        // Read responses until we get the tagged OK/NO/BAD (15s timeout).
        let read_result = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            async {
                loop {
                    let resp = match session.read_response().await {
                        Ok(Some(r)) => r,
                        Ok(None) => break,
                        Err(e) => {
                            tracing::warn!("GETQUOTAROOT read_response failed: {e}");
                            break;
                        }
                    };
                    match resp.parsed() {
                        async_imap::imap_proto::Response::Quota(q) => {
                            for resource in &q.resources {
                                if matches!(resource.name, async_imap::imap_proto::types::QuotaResourceName::Storage) {
                                    quota_result = Some(MailboxQuota {
                                        usage_bytes: resource.usage * 1024,
                                        limit_bytes: resource.limit * 1024,
                                    });
                                }
                            }
                        }
                        async_imap::imap_proto::Response::Done { tag, .. } if tag == &req_id => break,
                        _ => {}
                    }
                }
            },
        ).await;

        if read_result.is_err() {
            tracing::warn!("GETQUOTAROOT timed out after 15s");
        }

        self.cache.release(creds, session);
        Ok(quota_result)
    }

    async fn fetch_folder_size(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<u64, ImapError> {
        let mut session = self.session(creds).await?;

        let mailbox = session.select(folder).await.map_err(map_imap_error)?;
        if mailbox.exists == 0 {
            self.cache.release(creds, session);
            return Ok(0);
        }

        let mut total: u64 = 0;

        // 60s timeout for fetching all sizes in a folder.
        let fetch_result = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            async {
                let mut fetch_stream = session
                    .uid_fetch("1:*", "RFC822.SIZE")
                    .await
                    .map_err(map_imap_error)?;

                while let Some(result) = fetch_stream.next().await {
                    let fetch = result.map_err(map_imap_error)?;
                    total += fetch.size.unwrap_or(0) as u64;
                }
                Ok::<(), ImapError>(())
            },
        ).await;

        match fetch_result {
            Ok(Err(e)) => {
                return Err(e);
            }
            Err(_) => {
                tracing::warn!(folder = %folder, "fetch_folder_size timed out after 60s");
            }
            _ => {}
        }

        self.cache.release(creds, session);
        Ok(total)
    }

    async fn mark_all_read(
        &self,
        creds: &ImapCredentials,
        folder: &str,
    ) -> Result<(), ImapError> {
        let mut session = self.session(creds).await?;
        let mailbox = session.select(folder).await.map_err(map_imap_error)?;
        if mailbox.exists == 0 {
            self.cache.release(creds, session);
            return Ok(());
        }
        store_uids(&mut session, "1:*", "+FLAGS.SILENT (\\Seen)").await.map_err(map_imap_error)?;
        self.cache.release(creds, session);
        Ok(())
    }

    async fn fetch_raw_bytes(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
    ) -> Result<Vec<u8>, ImapError> {
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;

        let uid_str = uid.to_string();
        let mut raw = Vec::new();
        {
            let mut fetch_stream = session
                .uid_fetch(&uid_str, "BODY.PEEK[]")
                .await
                .map_err(map_imap_error)?;
            while let Some(result) = fetch_stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                if let Some(body) = fetch.body() {
                    raw = body.to_vec();
                }
            }
        }

        self.cache.release(creds, session);

        if raw.is_empty() {
            return Err(ImapError::MessageNotFound { uid, folder: folder.to_string() });
        }
        Ok(raw)
    }

    async fn fetch_attachments(
        &self,
        creds: &ImapCredentials,
        folder: &str,
        uid: u32,
        want: &WantPart<'_>,
    ) -> Result<Vec<ImapAttachment>, ImapError> {
        use super::attachment_parts::{attachment_parts, decode};
        let mut session = self.session(creds).await?;
        session.select(folder).await.map_err(map_imap_error)?;
        let uid_str = uid.to_string();

        let structure = {
            let mut stream = session.uid_fetch(&uid_str, "(UID BODYSTRUCTURE)").await.map_err(map_imap_error)?;
            let mut structure = None;
            while let Some(result) = stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                if let Some(bs) = fetch.bodystructure() {
                    structure = Some(attachment_parts(bs));
                }
            }
            structure
        };
        let parts = match structure {
            Some(Some(parts)) => parts,
            // The whole message is one attachment: fetch it as a whole.
            Some(None) => {
                self.cache.release(creds, session);
                let body = self.fetch_body(creds, folder, uid).await?;
                return Ok(keep_wanted(body.attachments, want));
            }
            None => {
                self.cache.release(creds, session);
                return Err(ImapError::MessageNotFound { uid, folder: folder.to_string() });
            }
        };

        let wanted: Vec<usize> = parts
            .iter()
            .enumerate()
            .filter(|(_, p)| want(&p.content_type, p.filename.as_deref(), p.size))
            .map(|(i, _)| i)
            .collect();
        let mut data: Vec<Vec<u8>> = vec![Vec::new(); parts.len()];
        if !wanted.is_empty() {
            let items = format!(
                "(UID {})",
                wanted.iter().map(|&i| format!("BODY.PEEK[{}]", parts[i].section)).collect::<Vec<_>>().join(" ")
            );
            let mut stream = session.uid_fetch(&uid_str, &items).await.map_err(map_imap_error)?;
            while let Some(result) = stream.next().await {
                let fetch = result.map_err(map_imap_error)?;
                for &i in &wanted {
                    let path: Vec<u32> = parts[i].section.split('.').filter_map(|n| n.parse().ok()).collect();
                    let section = async_imap::imap_proto::types::SectionPath::Part(path, None);
                    if let Some(raw) = fetch.section(&section) {
                        data[i] = decode(raw, parts[i].encoding);
                    }
                }
            }
        }
        self.cache.release(creds, session);

        Ok(parts
            .into_iter()
            .zip(data)
            .map(|(p, data)| ImapAttachment {
                size: if data.is_empty() { p.size as usize } else { data.len() },
                filename: p.filename,
                content_type: p.content_type,
                data,
                content_id: p.content_id,
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// PGP/MIME detection helpers
// ---------------------------------------------------------------------------

/// Inspect the top-level MIME content type of a parsed message and return
/// PGP status if the message uses RFC 3156 PGP/MIME structure.
/// Whether a folder with these PERMANENTFLAGS keeps `keywords`: `\*` allows
/// new keywords; otherwise each must be listed. No PERMANENTFLAGS at all
/// means the server didn't say, and storing is tried.
fn keywords_permitted(permanent: &[async_imap::types::Flag<'_>], keywords: &[&str]) -> bool {
    use async_imap::types::Flag;
    permanent.is_empty()
        || permanent.iter().any(|f| matches!(f, Flag::MayCreate))
        || keywords.iter().all(|k| {
            permanent.iter().any(|f| matches!(f, Flag::Custom(c) if c.eq_ignore_ascii_case(k)))
        })
}

/// A fetched message (`raw`, BODY[]) as the reader takes it: its text, HTML,
/// attachments and inline parts, the raw header, and its OpenPGP status.
pub(crate) fn parse_body(uid: u32, raw: &[u8]) -> Result<ImapMessageBody, ImapError> {
    use mail_parser::MimeHeaders;

    // Opaque signed S/MIME: the content inside `smime.p7m` is the
    // message (its text, attachments); the header stays the outer one.
    // Detached (multipart/signed, S/MIME or OpenPGP): only the signed
    // part, so a part added beside it never shows under the signature (nor
    // reaches search); the signature itself is listed below, as before, for
    // the reader to hide.
    let opened = rave_smime::opaque_content(raw);
    let smime_signed = if opened.is_none() { rave_smime::signed_part(raw) } else { None };
    let pgp_signed = if opened.is_none() && smime_signed.is_none() { pgp_signed_parts(raw) } else { None };
    let signed = smime_signed.or(pgp_signed.as_ref().map(|p| p.signed));
    let content: &[u8] = opened.as_deref().or(signed).unwrap_or(raw);
    let parsed = mail_parser::MessageParser::default().parse(content).ok_or_else(|| {
        ImapError::ProtocolError("failed to parse RFC822 message".to_string())
    })?;

    // body_text() also turns an HTML-only message into "text", keeping
    // the content of <style> blocks in the body (CSS in the preview);
    // only a real text/plain part counts, html_to_text does the rest.
    let has_plain_part = parsed.text_body.iter().any(|&i| {
        matches!(parsed.parts.get(i as usize).map(|p| &p.body), Some(mail_parser::PartType::Text(_)))
    });
    let text_plain: Option<String> =
        if has_plain_part { parsed.body_text(0).map(|s| s.to_string()) } else { None };

    let has_html_part = parsed.parts.iter().any(|part| {
        part.content_type().is_some_and(|ct| ct.ctype() == "text" && ct.subtype() == Some("html"))
    });

    let text_html: Option<String> = if has_html_part {
        parsed.body_html(0).map(|s| s.to_string())
    } else {
        None
    };

    tracing::debug!(
        uid = uid,
        total_parts = parsed.parts.len(),
        attachment_count = parsed.attachments().count(),
        has_text = text_plain.is_some(),
        has_html = text_html.is_some(),
        "fetch_body: parsed message structure"
    );

    let mut attachments = Vec::new();

    // Collect explicit attachments.
    for attachment in parsed.attachments() {
        attachments.push(attachment_of(attachment));
    }

    // Also collect inline parts with Content-ID (e.g. embedded images
    // referenced via cid: URLs in the HTML body).
    for part in parsed.parts.iter() {
        if part.content_id().is_none() {
            continue;
        }
        // Skip if this is a text/html or text/plain body part.
        let is_text = part
            .content_type()
            .is_some_and(|ct| ct.ctype() == "text");
        if is_text {
            continue;
        }
        let cid = part
            .content_id()
            .unwrap()
            .trim_matches(|c| c == '<' || c == '>')
            .to_string();
        // Skip if we already captured this part via attachments().
        if attachments.iter().any(|a| a.content_id.as_deref() == Some(&cid)) {
            continue;
        }
        attachments.push(attachment_of(part));
    }

    // The signature of a multipart/signed message, left out of the signed
    // part above: still listed, as the reader hides it by its type (and the
    // paperclip of an old sync goes when nothing else is listed).
    if signed.is_some()
        && let Some(sig) = smime_signed.and(rave_smime::signature_part(raw)).or(pgp_signed.as_ref().and_then(|p| p.signature))
        && let Some(entity) = mail_parser::MessageParser::default().parse(sig)
        && let Some(part) = entity.parts.first()
    {
        attachments.push(attachment_of(part));
    }

    // Extract raw headers from the RFC 822 message.
    let raw_str = String::from_utf8_lossy(raw);
    let raw_headers = raw_str
        .split_once("\r\n\r\n")
        .or_else(|| raw_str.split_once("\n\n"))
        .map_or_else(|| raw_str.to_string(), |(h, _)| h.to_string());

    // Detect PGP/MIME structure from top-level content type (of the whole
    // message: `parsed` is only its signed part for a multipart/signed).
    use crate::imap::types::PgpStatusKind;
    let pgp_status = match &pgp_signed {
        Some(p) => mail_parser::MessageParser::default().parse(raw).and_then(|whole| detect_pgp_mime(&whole)).map(|mut s| {
            s.outside = p.outside;
            s
        }),
        None => detect_pgp_mime(&parsed),
    };

    // For encrypted messages, clear body and attachments — the client decrypts.
    let (text_plain, text_html, attachments) = if pgp_status
        .as_ref()
        .is_some_and(|s| s.kind == PgpStatusKind::Encrypted)
    {
        (None, None, vec![])
    } else {
        (text_plain, text_html, attachments)
    };

    Ok(ImapMessageBody {
        uid,
        text_plain,
        text_html,
        attachments,
        raw_headers,
        pgp_status,
    })
}

/// The parts of an OpenPGP multipart/signed message (RFC 3156), raw with
/// their headers ([`pgp_signed_parts`]).
struct PgpSigned<'a> {
    /// Child 0: what the signature covers, all that is shown.
    signed: &'a [u8],
    /// Child 1, when it is `application/pgp-signature`.
    signature: Option<&'a [u8]>,
    /// More than the two children: what lies beside is not covered.
    outside: bool,
}

/// [`PgpSigned`] of `raw` when it is an OpenPGP multipart/signed with a
/// signed part and a second part, as `rave_smime::signed_part` does for
/// S/MIME. `None` otherwise (shown as it came).
fn pgp_signed_parts(raw: &[u8]) -> Option<PgpSigned<'_>> {
    use mail_parser::MimeHeaders;
    let parsed = mail_parser::MessageParser::default().parse(raw)?;
    let ct = parsed.content_type()?;
    let pgp = ct.ctype().eq_ignore_ascii_case("multipart")
        && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("signed"))
        && ct.attribute("protocol").is_some_and(|p| p.eq_ignore_ascii_case("application/pgp-signature"));
    if !pgp {
        return None;
    }
    let mail_parser::PartType::Multipart(children) = &parsed.parts.first()?.body else { return None };
    let slice = |i: u32| parsed.parts.get(i as usize).and_then(|p| raw.get(p.offset_header as usize..p.offset_end as usize));
    let signed = slice(*children.first()?)?;
    let second = *children.get(1)?;
    let is_signature = parsed.parts.get(second as usize).and_then(|p| p.content_type()).is_some_and(|ct| {
        ct.ctype().eq_ignore_ascii_case("application") && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("pgp-signature"))
    });
    Some(PgpSigned { signed, signature: if is_signature { slice(second) } else { None }, outside: children.len() > 2 })
}

/// A MIME part as an attachment: name, type, content and Content-ID.
fn attachment_of(part: &mail_parser::MessagePart<'_>) -> ImapAttachment {
    use mail_parser::MimeHeaders;
    let content_type: String = part.content_type().map_or_else(
        || "application/octet-stream".to_string(),
        |ct: &mail_parser::ContentType<'_>| {
            if let Some(subtype) = ct.subtype() {
                format!("{}/{}", ct.ctype(), subtype)
            } else {
                ct.ctype().to_string()
            }
        },
    );
    let data = part.contents().to_vec();
    ImapAttachment {
        filename: part.attachment_name().map(|s| s.to_string()),
        content_type,
        size: data.len(),
        data,
        content_id: part.content_id().map(|s| s.trim_matches(|c| c == '<' || c == '>').to_string()),
    }
}

fn detect_pgp_mime(
    parsed: &mail_parser::Message<'_>,
) -> Option<crate::imap::types::PgpMessageStatus> {
    use mail_parser::MimeHeaders;
    use crate::imap::types::{PgpMessageStatus, PgpStatusKind};

    let ct = parsed.content_type()?;
    if ct.ctype() != "multipart" {
        return None;
    }

    match ct.subtype() {
        Some("encrypted")
            if ct
                .attribute("protocol")
                .is_some_and(|p| p == "application/pgp-encrypted") =>
        {
            let ciphertext = find_part_content(parsed, "application", "octet-stream");
            Some(PgpMessageStatus {
                kind: PgpStatusKind::Encrypted,
                ciphertext,
                signature: None,
                micalg: None,
                signed_content: None,
                outside: false,
            })
        }
        Some("signed")
            if ct
                .attribute("protocol")
                .is_some_and(|p| p == "application/pgp-signature") =>
        {
            let signature = find_part_content(parsed, "application", "pgp-signature");
            let micalg = ct.attribute("micalg").map(|s| s.to_string());
            // Extract the raw first body part (including its MIME headers) so
            // the client can verify over the exact bytes that were signed per RFC 3156.
            // Part 0 is the outer multipart; part 1 is the first child (the signed body).
            // Base64-encoded because the part may contain arbitrary bytes (binary attachments).
            let signed_content = parsed.parts.get(1).and_then(|part| {
                use base64::Engine;
                let raw = parsed.raw_message.as_ref();
                let start = part.offset_header as usize;
                let end = part.offset_end as usize;
                // Use get() rather than index to avoid a panic on a malformed message
                // where mail_parser emits offsets outside the raw buffer.
                raw.get(start..end)
                    .map(|slice| base64::engine::general_purpose::STANDARD.encode(slice))
            });
            Some(PgpMessageStatus {
                kind: PgpStatusKind::Signed,
                ciphertext: None,
                signature,
                micalg,
                signed_content,
                outside: false,
            })
        }
        _ => None,
    }
}

/// Find a MIME part matching the given type/subtype and return its contents.
fn find_part_content(
    parsed: &mail_parser::Message<'_>,
    ctype: &str,
    subtype: &str,
) -> Option<String> {
    use mail_parser::MimeHeaders;
    for part in parsed.parts.iter() {
        if let Some(ct) = part.content_type()
            && ct.ctype() == ctype && ct.subtype() == Some(subtype)
        {
            return Some(String::from_utf8_lossy(part.contents()).into_owned());
        }
    }
    None
}

/// Whether the server refused a command (`NO` or `BAD`): the connection
/// itself is fine and can be used again.
fn refused(err: &async_imap::error::Error) -> bool {
    matches!(err, async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_))
}

/// `UID STORE <uid_set> <query>`, with the server's tagged answer checked:
/// async-imap's `uid_store` stream ends quietly on a `NO` or `BAD` (a
/// read-only folder, an ACL, a full quota), so a refused change looked
/// like one made. Untagged answers (the new flags, when not `.SILENT`) go
/// to the session's side channel; nobody here needs them.
async fn store_uids<T>(session: &mut async_imap::Session<T>, uid_set: &str, query: &str) -> Result<(), async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    session.run_command_and_check_ok(format!("UID STORE {uid_set} {query}")).await
}

/// Mark `uid_set` `\Deleted`, then `UID EXPUNGE` it, or plain `EXPUNGE` when
/// the server refuses that (no UIDPLUS). Each command's tagged status is
/// checked: async-imap's `uid_store`/`uid_expunge` streams end quietly on a
/// `NO` or `BAD`, so a refusal there looked like success and the fallback
/// never ran.
async fn delete_uids<T>(session: &mut async_imap::Session<T>, uid_set: &str) -> Result<(), async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    session.run_command_and_check_ok(format!("UID STORE {uid_set} +FLAGS.SILENT (\\Deleted)")).await?;
    match session.run_command_and_check_ok(format!("UID EXPUNGE {uid_set}")).await {
        Err(e) if refused(&e) => session.run_command_and_check_ok("EXPUNGE").await,
        other => other,
    }
}

/// What the server offers for [`expire_selected`] (CAPABILITY).
#[derive(Debug, Clone, Copy)]
struct ExpireCaps {
    savedate: bool,
    uidplus: bool,
}

/// Why [`expire_selected`] failed.
#[derive(Debug)]
enum ExpireFailure {
    Imap(async_imap::error::Error),
    /// No UIDPLUS, and other messages are marked `\Deleted`: nothing removed.
    Unsafe,
}

impl From<async_imap::error::Error> for ExpireFailure {
    fn from(e: async_imap::error::Error) -> Self {
        ExpireFailure::Imap(e)
    }
}

/// UIDs per STORE / EXPUNGE command, so a scattered set stays a short line.
const EXPIRE_CHUNK: usize = 500;

/// [`ImapClient::expire_before`] in the folder selected (`exists` messages).
/// Whether the folder keeps save dates is asked of the folder itself
/// (`SAVEDATESUPPORTED` on its first message): a server with SAVEDATE may
/// still have folders without them, and what `SAVEDBEFORE` matches there is
/// not to be relied on.
async fn expire_selected<T>(
    session: &mut async_imap::Session<T>,
    caps: ExpireCaps,
    exists: u32,
    before: chrono::NaiveDate,
    remove: bool,
) -> Result<Expiry, ExpireFailure>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    if exists == 0 {
        return Ok(Expiry::default());
    }
    // The received date (INTERNALDATE) is compared by its day in its own
    // time zone, up to 14 hours off UTC: one day more keeps a message from
    // going before its time. The save date is the server's own.
    let received_day = crate::fetch::remote::imap_day(before - chrono::Duration::days(1));
    let day = crate::fetch::remote::imap_day(before);
    // Each search fails closed: a refused one (NO/BAD) is an error, never
    // "no matches". A refused SAVEDATESUPPORTED fails the run rather than
    // falling back to the received date, which would delete messages moved
    // to the Trash today but received long ago.
    let by_save_date = caps.savedate && !session.uid_search("1 SAVEDATESUPPORTED").await?.is_empty();
    let query = if by_save_date { format!("SAVEDBEFORE {day}") } else { format!("BEFORE {received_day}") };
    let mut uids: Vec<u32> = session.uid_search(&query).await?.into_iter().collect();
    uids.sort_unstable();
    if !remove || uids.is_empty() {
        return Ok(Expiry { uids, by_save_date });
    }
    if !caps.uidplus {
        let ours: std::collections::HashSet<u32> = uids.iter().copied().collect();
        // Without knowing what else is marked, a plain EXPUNGE is not safe.
        let marked = match session.uid_search("DELETED").await {
            Ok(m) => m,
            Err(e) if refused(&e) => return Err(ExpireFailure::Unsafe),
            Err(e) => return Err(e.into()),
        };
        if marked.iter().any(|uid| !ours.contains(uid)) {
            return Err(ExpireFailure::Unsafe);
        }
    }
    // Marked but not expunged yet: unmarked again when the removal fails,
    // so a `\Deleted` left behind cannot travel with a message moved out of
    // the folder (or stay once the setting is off) and go with any client's
    // EXPUNGE.
    let mut marked: Vec<String> = Vec::new();
    let removed = async {
        for chunk in uids.chunks(EXPIRE_CHUNK) {
            let set = crate::fetch::remote::uid_set(chunk);
            session.run_command_and_check_ok(format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)")).await?;
            marked.push(set.clone());
            if caps.uidplus {
                session.run_command_and_check_ok(format!("UID EXPUNGE {set}")).await?;
                marked.clear();
            }
        }
        if !caps.uidplus {
            session.run_command_and_check_ok("EXPUNGE").await?;
            marked.clear();
        }
        Ok::<(), async_imap::error::Error>(())
    }
    .await;
    if let Err(e) = removed {
        for set in &marked {
            if let Err(e2) = session.run_command_and_check_ok(format!("UID STORE {set} -FLAGS.SILENT (\\Deleted)")).await {
                tracing::warn!(error = %e2, "Empty Trash and Junk: messages stay marked deleted after a failed removal");
                break;
            }
        }
        return Err(e.into());
    }
    Ok(Expiry { uids, by_save_date })
}

/// How long a removal may take once it started (it runs on when the
/// caller gives up, so it is not cut off between STORE and EXPUNGE).
const EXPIRE_REMOVAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// The server offers neither MOVE nor UIDPLUS.
pub const MOVE_UNSUPPORTED: &str =
    "The mail server offers neither MOVE nor UIDPLUS, so messages cannot be moved without risking others: nothing was moved";

/// Marks the error of a move that copied the messages but could not remove
/// them from the source: running it again would copy them twice.
const COPIED_NOT_REMOVED: &str = "copied but not removed from the source folder";

/// The error of a move that copied the messages to `to_folder` but could not
/// remove them from where they were.
pub fn copied_not_removed(to_folder: &str, detail: &str) -> ImapError {
    ImapError::ProtocolError(format!("Messages {COPIED_NOT_REMOVED} (they are also in {to_folder}): {detail}"))
}

/// Whether a move failed after the copy (see [`copied_not_removed`]): the
/// messages must not be copied again.
pub fn is_copied_not_removed(e: &ImapError) -> bool {
    matches!(e, ImapError::ProtocolError(m) if m.contains(COPIED_NOT_REMOVED))
}

/// Why [`move_uid_set`] failed.
#[derive(Debug)]
enum MoveFailure {
    /// Nothing was moved (MOVE or COPY failed).
    Imap(async_imap::error::Error),
    /// No MOVE and no UIDPLUS: nothing was tried.
    Unsupported,
    /// COPY worked, but flagging or expunging the originals did not.
    CopiedNotRemoved(async_imap::error::Error),
}

/// What the server offers for moving (CAPABILITY).
#[derive(Debug, Clone, Copy)]
struct MoveCaps {
    moves: bool,
    uidplus: bool,
}

/// Move the UIDs in the selected folder: `UID MOVE` where the server offers
/// MOVE, else with UIDPLUS `UID COPY` + `UID STORE \Deleted` + `UID EXPUNGE`
/// of exactly these UIDs. Never a plain EXPUNGE.
async fn move_uid_set<T>(
    session: &mut async_imap::Session<T>,
    caps: MoveCaps,
    uid_set: &str,
    to_folder: &str,
) -> Result<Vec<(u32, u32)>, MoveFailure>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    if caps.moves {
        return uid_transfer(session, "UID MOVE", uid_set, to_folder).await.map_err(MoveFailure::Imap);
    }
    if !caps.uidplus {
        return Err(MoveFailure::Unsupported);
    }
    let pairs = uid_transfer(session, "UID COPY", uid_set, to_folder).await.map_err(MoveFailure::Imap)?;
    session
        .run_command_and_check_ok(format!("UID STORE {uid_set} +FLAGS.SILENT (\\Deleted)"))
        .await
        .map_err(MoveFailure::CopiedNotRemoved)?;
    session
        .run_command_and_check_ok(format!("UID EXPUNGE {uid_set}"))
        .await
        .map_err(MoveFailure::CopiedNotRemoved)?;
    Ok(pairs)
}

/// The UIDs (ascending) of the messages in the selected folder, in `state`
/// (EXAMINE's answer), whose Message-ID is `message_id` (a safe one, see
/// [`quoted_message_id`](super::parse::quoted_message_id)).
///
/// `SEARCH HEADER Message-ID` first. Stalwart answers it from its search
/// index, which by default holds no headers: the search then finds nothing,
/// not even the message that is there (and snoozed mail never came back). So
/// when it finds nothing, the newest message is asked whether it has a
/// Message-ID header at all (`HEADER Message-ID ""`, true of nearly all
/// mail); a server that says no to that cannot search headers, and the
/// folder's Message-IDs are fetched and compared here instead. `cache`
/// remembers both (see [`MessageIdCache`]): for an hour the server is not
/// searched, and an unchanged folder is not fetched again.
async fn uids_with_message_id<T>(
    session: &mut async_imap::Session<T>,
    cache: &MessageIdCache,
    key: &FolderKey,
    state: Option<FolderState>,
    message_id: &str,
) -> Result<Vec<u32>, async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let Some(quoted) = super::parse::quoted_message_id(message_id) else { return Ok(Vec::new()) };
    let exists = state.map_or(0, |s| s.exists);
    let wanted = bare_message_id(message_id);
    if exists == 0 || !cache.cannot_search_headers(&key.server) {
        let mut uids: Vec<u32> = session.uid_search(format!("HEADER Message-ID {quoted}")).await?.into_iter().collect();
        if !uids.is_empty() || exists == 0 {
            uids.sort_unstable();
            uids.dedup();
            return Ok(uids);
        }
        // Kept Message-IDs of this folder are compared without asking again:
        // Stalwart with `headers` added to its index after mail came finds
        // the new mail (so the newest message passes the test below) but
        // not the mail from before, until it is reindexed.
        if !cache.has_folder(key) {
            if !session.uid_search("UID * HEADER Message-ID \"\"").await?.is_empty() {
                return Ok(Vec::new());
            }
            cache.mark_cannot_search_headers(&key.server);
        }
    }
    let Some(state) = state else {
        // No UIDVALIDITY or UIDNEXT in EXAMINE's answer: a change in the
        // folder could not be seen, so nothing is kept.
        return Ok(uids_of(&fetch_message_ids(session, "1:*").await?, wanted));
    };
    match cache.find(key, state, wanted) {
        Cached::Found(mut uids) => {
            uids.sort_unstable();
            return Ok(uids);
        }
        Cached::NewFrom(from) => {
            // `N:*` also matches the newest message when its UID is below N.
            let fetched: Vec<_> = fetch_message_ids(session, &format!("{from}:*")).await?.into_iter().filter(|(uid, _)| *uid >= from).collect();
            if let Some(mut uids) = cache.add_new(key, state, from, fetched, wanted) {
                uids.sort_unstable();
                uids.dedup();
                return Ok(uids);
            }
        }
        Cached::Unknown => {}
    }
    let fetched = fetch_message_ids(session, "1:*").await?;
    let uids = uids_of(&fetched, wanted);
    cache.store(key.clone(), state, fetched);
    Ok(uids)
}

/// The folder's state from EXAMINE, if it gave UIDVALIDITY and UIDNEXT.
fn folder_state(mailbox: &async_imap::types::Mailbox) -> Option<FolderState> {
    Some(FolderState { uid_validity: mailbox.uid_validity?, uid_next: mailbox.uid_next?, exists: mailbox.exists })
}

/// The UIDs in `uid_set` of the selected folder, each with its bare
/// Message-ID if it has one.
async fn fetch_message_ids<T>(session: &mut async_imap::Session<T>, uid_set: &str) -> Result<Vec<(u32, Option<String>)>, async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let mut out = Vec::new();
    let mut stream = session.uid_fetch(uid_set, "(UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])").await?;
    while let Some(fetch) = stream.next().await {
        let fetch = fetch?;
        // Only answers with the header asked for: a flag change the server
        // reports meanwhile is a FETCH too, and would count a message twice.
        let (Some(uid), Some(raw)) = (fetch.uid, fetch.header()) else { continue };
        let id = mail_parser::MessageParser::default().parse_headers(raw).and_then(|m| m.message_id().map(|id| bare_message_id(id).to_string()));
        out.push((uid, id));
    }
    out.sort_unstable_by_key(|(uid, _)| *uid);
    out.dedup_by_key(|(uid, _)| *uid);
    Ok(out)
}

/// The UIDs (ascending) of `fetched` with Message-ID `wanted` (bare).
fn uids_of(fetched: &[(u32, Option<String>)], wanted: &str) -> Vec<u32> {
    let mut uids: Vec<u32> = fetched.iter().filter(|(_, id)| id.as_deref() == Some(wanted)).map(|(uid, _)| *uid).collect();
    uids.sort_unstable();
    uids.dedup();
    uids
}

/// A Message-ID without surrounding space and angle brackets.
fn bare_message_id(id: &str) -> &str {
    id.trim().trim_start_matches('<').trim_end_matches('>')
}

/// Run `UID MOVE` or `UID COPY` and collect the UIDs the messages got in the
/// destination from the server's `COPYUID` response codes (UIDPLUS). async-imap's
/// `uid_mv`/`uid_copy` read the responses but drop the codes. A server without
/// UIDPLUS, or a COPYUID whose sets do not match up, gives no pairs.
async fn uid_transfer<T>(
    session: &mut async_imap::Session<T>,
    command: &str,
    uid_set: &str,
    to_folder: &str,
) -> Result<Vec<(u32, u32)>, async_imap::error::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    use async_imap::error::Error;
    use async_imap::imap_proto::{Response, Status};

    if let Some(c) = to_folder.chars().find(|c| *c == '\r' || *c == '\n') {
        return Err(Error::Validate(async_imap::error::ValidateError(c)));
    }
    let mailbox = format!("\"{}\"", to_folder.replace('\\', "\\\\").replace('"', "\\\""));
    let id = session.run_command(format!("{command} {uid_set} {mailbox}")).await?;
    let mut pairs = Vec::new();
    let mut trusted = true;
    loop {
        let resp = session.read_response().await?.ok_or(Error::ConnectionLost)?;
        let parsed = resp.parsed();
        match super::copyuid::of_response(parsed) {
            Some(Some(p)) => pairs.extend(p),
            Some(None) => trusted = false,
            None => {}
        }
        if let Response::Done { tag, status, code, information } = parsed
            && tag == &id
        {
            return match status {
                Status::Ok if trusted => Ok(pairs),
                Status::Ok => {
                    tracing::debug!("COPYUID sets do not match up, ignored");
                    Ok(Vec::new())
                }
                Status::No => Err(Error::No(format!("code: {code:?}, info: {information:?}"))),
                Status::Bad => Err(Error::Bad(format!("code: {code:?}, info: {information:?}"))),
                other => Err(Error::Io(std::io::Error::other(format!("{command}: {other:?} {information:?}")))),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_namespace_is_remembered_but_not_a_dropped_connection() {
        use async_imap::error::Error;
        assert!(namespace_unsupported(&Error::No("not now".into())));
        assert!(namespace_unsupported(&Error::Bad("unknown command".into())));
        assert!(namespace_unsupported(&Error::Io(std::io::Error::other("Error during parsing of \"* NAMESPACE x\""))));
        assert!(!namespace_unsupported(&Error::Io(std::io::ErrorKind::UnexpectedEof.into())));
        assert!(!namespace_unsupported(&Error::Io(std::io::ErrorKind::ConnectionReset.into())));
    }

    #[test]
    fn keywords_permitted_by_permanentflags() {
        use async_imap::types::Flag;
        use std::borrow::Cow;
        let may_create = [Flag::Seen, Flag::MayCreate];
        let fixed = [Flag::Seen, Flag::Custom(Cow::Borrowed("$label1"))];
        assert!(keywords_permitted(&may_create, &["work"]));
        assert!(keywords_permitted(&[], &["work"]));
        assert!(keywords_permitted(&fixed, &["$Label1"]));
        assert!(!keywords_permitted(&fixed, &["work"]));
        assert!(!keywords_permitted(&[Flag::Seen], &["work"]));
    }

    fn parse(raw: &str) -> mail_parser::Message<'_> {
        mail_parser::MessageParser::default()
            .parse(raw.as_bytes())
            .expect("test message failed to parse")
    }

    #[test]
    fn detect_plain_message_returns_none() {
        let msg = parse(
            "From: a@b.com\r\nSubject: Hi\r\nContent-Type: text/plain\r\n\r\nHello",
        );
        assert!(detect_pgp_mime(&msg).is_none());
    }

    #[test]
    fn detect_multipart_signed_extracts_signature_and_micalg() {
        let boundary = "abc123";
        let sig = "-----BEGIN PGP SIGNATURE-----\nhashdata\n-----END PGP SIGNATURE-----";
        let raw = format!(
            "From: a@b.com\r\n\
             Content-Type: multipart/signed; protocol=\"application/pgp-signature\"; \
             micalg=pgp-sha256; boundary=\"{boundary}\"\r\n\
             \r\n\
             --{boundary}\r\n\
             Content-Type: text/plain\r\n\
             \r\n\
             Hello world\r\n\
             --{boundary}\r\n\
             Content-Type: application/pgp-signature\r\n\
             \r\n\
             {sig}\r\n\
             --{boundary}--\r\n",
        );
        let msg = parse(&raw);
        let status = detect_pgp_mime(&msg).expect("should detect signed");
        assert_eq!(status.kind, crate::imap::types::PgpStatusKind::Signed);
        assert_eq!(status.micalg.as_deref(), Some("pgp-sha256"));
        assert!(status.signature.as_deref().unwrap().contains("PGP SIGNATURE"));
        assert!(status.ciphertext.is_none());
        // signed_content is base64-encoded raw bytes of the first body part.
        let sc_b64 = status.signed_content.expect("signed_content should be present");
        use base64::Engine;
        let sc_bytes = base64::engine::general_purpose::STANDARD.decode(&sc_b64).unwrap();
        let sc = String::from_utf8(sc_bytes).unwrap();
        assert!(sc.contains("Content-Type: text/plain"));
        assert!(sc.contains("Hello world"));
    }

    #[test]
    fn detect_multipart_encrypted_extracts_ciphertext() {
        let boundary = "pgpbnd";
        let ct = "-----BEGIN PGP MESSAGE-----\nciphertext\n-----END PGP MESSAGE-----";
        let raw = format!(
            "From: a@b.com\r\n\
             Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; \
             boundary=\"{boundary}\"\r\n\
             \r\n\
             --{boundary}\r\n\
             Content-Type: application/pgp-encrypted\r\n\
             \r\n\
             Version: 1\r\n\
             --{boundary}\r\n\
             Content-Type: application/octet-stream\r\n\
             \r\n\
             {ct}\r\n\
             --{boundary}--\r\n",
        );
        let msg = parse(&raw);
        let status = detect_pgp_mime(&msg).expect("should detect encrypted");
        assert_eq!(status.kind, crate::imap::types::PgpStatusKind::Encrypted);
        assert!(status.ciphertext.as_deref().unwrap().contains("PGP MESSAGE"));
        assert!(status.signature.is_none());
        assert!(status.micalg.is_none());
    }

    #[test]
    fn detect_multipart_signed_wrong_protocol_returns_none() {
        let boundary = "bnd";
        let raw = format!(
            "From: a@b.com\r\n\
             Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; \
             boundary=\"{boundary}\"\r\n\
             \r\n\
             --{boundary}\r\nContent-Type: text/plain\r\n\r\nHi\r\n\
             --{boundary}--\r\n",
        );
        let msg = parse(&raw);
        assert!(detect_pgp_mime(&msg).is_none());
    }
}

#[cfg(test)]
mod uid_transfer_tests {
    use super::uid_transfer;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// A session against a scripted server: LOGIN succeeds, and each later
    /// command is answered with `reply` (`{tag}` replaced by its tag).
    async fn session(reply: &'static str) -> (async_imap::Session<tokio::io::DuplexStream>, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let (seen_tx, seen_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let tag = line.split(' ').next().unwrap_or("").to_string();
                if line.contains(" LOGIN ") {
                    write.write_all(format!("{tag} OK logged in\r\n").as_bytes()).await.unwrap();
                } else {
                    let _ = seen_tx.send(line.clone());
                    write.write_all(reply.replace("{tag}", &tag).as_bytes()).await.unwrap();
                }
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        (session, seen_rx)
    }

    /// APPEND with its literal, answered with `done` ({tag} replaced): the
    /// UID from APPENDUID, and what the server got.
    async fn append_against(done: &'static str) -> (Result<Option<(u32, u32)>, async_imap::error::Error>, Vec<String>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            let mut append_tag = String::new();
            while let Ok(Some(line)) = lines.next_line().await {
                seen2.lock().unwrap().push(line.clone());
                let tag = line.split(' ').next().unwrap_or("").to_string();
                if line.contains(" LOGIN ") {
                    write.write_all(format!("{tag} OK logged in\r\n").as_bytes()).await.unwrap();
                } else if line.contains(" APPEND ") {
                    append_tag = tag;
                    write.write_all(b"+ Ready for literal data\r\n").await.unwrap();
                } else if !append_tag.is_empty() {
                    write.write_all(done.replace("{tag}", &append_tag).as_bytes()).await.unwrap();
                }
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let mut session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        let r = super::append_with_uid(&mut session, "Arkiv \"gammalt\"", &["\\Seen", "r&AOQ-kningar"], Some("\"01-Feb-2026 10:00:00 +0100\""), b"Subject: hi").await;
        let lines = seen.lock().unwrap().clone();
        (r, lines)
    }

    #[tokio::test]
    async fn append_reads_appenduid() {
        let (r, lines) = append_against("{tag} OK [APPENDUID 7 42] Append completed.\r\n").await;
        assert_eq!(r.unwrap(), Some((7, 42)));
        assert!(
            lines.iter().any(|l| l.ends_with("APPEND \"Arkiv \\\"gammalt\\\"\" (\\Seen r&AOQ-kningar) \"01-Feb-2026 10:00:00 +0100\" {11}")),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l == "Subject: hi"));
        let (r, _) = append_against("{tag} OK Append completed.\r\n").await;
        assert_eq!(r.unwrap(), None, "no UIDPLUS");
        let (r, _) = append_against("{tag} NO [OVERQUOTA] Quota exceeded\r\n").await;
        assert!(matches!(r, Err(async_imap::error::Error::No(t)) if t.contains("Quota")));
    }

    /// A header FETCH as the server sends it: listed (and shown in the list)
    /// at INTERNALDATE, the arrival time (#163), also when the Date lies
    /// ahead of it; old mail copied in long after keeps its Date.
    #[tokio::test]
    async fn header_dates_follow_the_arrival_time() {
        use futures::StreamExt;
        let (mut s, _) = session(
            "* 1 FETCH (UID 1 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (\"Fri, 25 Dec 2026 10:00:00 +0000\" \"Win\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             * 2 FETCH (UID 2 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (\"Wed, 9 Dec 2026 12:00:00 +0000\" \"Skew\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             * 3 FETCH (UID 3 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (\"Wed, 1 May 2019 08:00:00 +0000\" \"Old\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             * 4 FETCH (UID 4 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (NIL \"No date\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             * 5 FETCH (UID 5 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (\"Tue, 8 Dec 2026 22:30:00 +0000\" \"Delayed\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             * 6 FETCH (UID 6 INTERNALDATE \"09-Dec-2026 10:00:00 +0000\" FLAGS () RFC822.SIZE 100 ENVELOPE (\"Wed, 9 Dec 2026 10:00:00 +0000\" \"Prompt\" NIL NIL NIL NIL NIL NIL NIL NIL))\r\n\
             {tag} OK done\r\n",
        )
        .await;
        let fetches: Vec<_> = s.uid_fetch("1:6", super::HEADER_FETCH_ITEMS_BASIC).await.unwrap().map(Result::unwrap).collect().await;
        let headers = super::headers_from_fetches(&fetches, "INBOX");
        let epoch = |d: &str| crate::db::messages::parse_date_epoch(d);
        let arrival = epoch("2026-12-09T10:00:00Z");
        let got: Vec<(u32, i64, Option<&str>)> = headers.iter().map(|h| (h.uid, h.date_epoch, h.date.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                (1, arrival, Some("Wed, 9 Dec 2026 10:00:00 +0000")),
                (2, arrival, Some("Wed, 9 Dec 2026 10:00:00 +0000")),
                (3, epoch("2019-05-01T08:00:00Z"), Some("Wed, 1 May 2019 08:00:00 +0000")),
                (4, arrival, Some("Wed, 9 Dec 2026 10:00:00 +0000")),
                // Sent 11.5 hours before it arrived (#163): listed at the arrival.
                (5, arrival, Some("Wed, 9 Dec 2026 10:00:00 +0000")),
                (6, arrival, Some("Wed, 9 Dec 2026 10:00:00 +0000")),
            ]
        );
    }

    /// Raw UTF-8 in ENVELOPE quoted strings, as Proton Mail Bridge sends
    /// display names (#159): the FETCH parses and the names come through as
    /// text; RFC 2047 encoded words are still decoded.
    #[tokio::test]
    async fn raw_utf8_envelope_names_are_read() {
        use futures::StreamExt;
        let (mut s, _) = session(
            "* 1 FETCH (UID 1 ENVELOPE (\"Wed, 16 Jun 2021 14:35:14 +0200\" \"Grüße\" ((\"Müller Zürich\" NIL \"info\" \"example.com\")) ((\"Müller Zürich\" NIL \"info\" \"example.com\")) ((\"Müller Zürich\" NIL \"info\" \"example.com\")) ((NIL NIL \"me\" \"example.org\")) NIL NIL NIL \"<id@example.com>\"))\r\n\
             * 2 FETCH (UID 2 ENVELOPE (\"Wed, 16 Jun 2021 14:35:14 +0200\" \"Post\" ((\"📬 Shop\" NIL \"shop\" \"example.com\")) NIL NIL ((\"=?UTF-8?Q?J=C3=B6rg?=\" NIL \"jorg\" \"example.org\")) NIL NIL NIL NIL))\r\n\
             {tag} OK done\r\n",
        )
        .await;
        let fetches: Vec<_> = s.uid_fetch("1:2", super::HEADER_FETCH_ITEMS_BASIC).await.unwrap().map(Result::unwrap).collect().await;
        let headers = super::headers_from_fetches(&fetches, "INBOX");
        assert_eq!(headers.len(), 2);
        assert_eq!(headers[0].subject.as_deref(), Some("Grüße"));
        assert_eq!(headers[0].from[0].name.as_deref(), Some("Müller Zürich"));
        assert_eq!(headers[0].from[0].address, "info@example.com");
        assert_eq!(headers[1].from[0].name.as_deref(), Some("📬 Shop"));
        assert_eq!(headers[1].to[0].name.as_deref(), Some("Jörg"));
    }

    #[tokio::test]
    async fn move_reads_copyuid_from_the_untagged_ok() {
        let (mut s, mut seen) = session(
            "* OK [COPYUID 7 3,5:6 100:102] Moved\r\n* 1 EXPUNGE\r\n* 2 EXPUNGE\r\n* 2 EXPUNGE\r\n{tag} OK Move completed\r\n",
        )
        .await;
        let pairs = uid_transfer(&mut s, "UID MOVE", "3,5,6", "Arkiv \"2024\"").await.unwrap();
        assert_eq!(pairs, vec![(3, 100), (5, 101), (6, 102)]);
        assert!(seen.recv().await.unwrap().ends_with("UID MOVE 3,5,6 \"Arkiv \\\"2024\\\"\""));
    }

    #[tokio::test]
    async fn copy_reads_copyuid_from_the_tagged_ok() {
        let (mut s, _) = session("{tag} OK [COPYUID 7 42 9000] Copied\r\n").await;
        assert_eq!(uid_transfer(&mut s, "UID COPY", "42", "Archive").await.unwrap(), vec![(42, 9000)]);
    }

    #[tokio::test]
    async fn no_copyuid_or_mismatched_sets_give_no_pairs() {
        let (mut s, _) = session("* 1 EXPUNGE\r\n{tag} OK Done\r\n").await;
        assert!(uid_transfer(&mut s, "UID MOVE", "1", "Archive").await.unwrap().is_empty());
        let (mut s, _) = session("* OK [COPYUID 7 1:3 10:11] x\r\n{tag} OK Done\r\n").await;
        assert!(uid_transfer(&mut s, "UID MOVE", "1:3", "Archive").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_refused_move_is_an_error_for_the_copy_fallback() {
        let (mut s, _) = session("{tag} BAD Unknown command\r\n").await;
        assert!(matches!(uid_transfer(&mut s, "UID MOVE", "1", "Archive").await, Err(async_imap::error::Error::Bad(_))));
        let (mut s, _) = session("{tag} NO [TRYCREATE] No such mailbox\r\n").await;
        assert!(matches!(uid_transfer(&mut s, "UID MOVE", "1", "Nope").await, Err(async_imap::error::Error::No(_))));
    }
}

#[cfg(test)]
mod delete_uids_tests {
    use super::{delete_uids, ImapError};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Runs `delete_uids` against a scripted server: LOGIN succeeds, a command
    /// containing `refuse` is answered `NO`, any other `OK`. Returns the result
    /// and the commands the server got (without tags).
    async fn delete_against(uid_set: &str, refuse: &'static str) -> (Result<(), async_imap::error::Error>, Vec<String>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((&line, ""));
                let reply = if command.starts_with("LOGIN") {
                    format!("{tag} OK logged in\r\n")
                } else {
                    seen2.lock().unwrap().push(command.to_string());
                    if !refuse.is_empty() && command.starts_with(refuse) {
                        format!("{tag} NO Not supported\r\n")
                    } else if command.contains("EXPUNGE") {
                        format!("* 1 EXPUNGE\r\n{tag} OK Expunged\r\n")
                    } else {
                        format!("{tag} OK Done\r\n")
                    }
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let mut session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        let r = delete_uids(&mut session, uid_set).await;
        let lines = seen.lock().unwrap().clone();
        (r, lines)
    }

    /// Runs `move_uid_set` against the same scripted server.
    async fn move_against(caps: super::MoveCaps, refuse: &'static str) -> (Result<Vec<(u32, u32)>, super::MoveFailure>, Vec<String>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((&line, ""));
                let reply = if command.starts_with("LOGIN") {
                    format!("{tag} OK logged in\r\n")
                } else {
                    seen2.lock().unwrap().push(command.to_string());
                    if !refuse.is_empty() && command.starts_with(refuse) {
                        format!("{tag} NO Not now\r\n")
                    } else if command.starts_with("UID COPY") {
                        format!("{tag} OK [COPYUID 7 3 90] Copied\r\n")
                    } else {
                        format!("{tag} OK Done\r\n")
                    }
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let mut session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        let r = super::move_uid_set(&mut session, caps, "3", "Archive").await;
        let lines = seen.lock().unwrap().clone();
        (r, lines)
    }

    #[tokio::test]
    async fn a_move_without_move_uses_uid_expunge_and_never_a_plain_expunge() {
        let caps = super::MoveCaps { moves: false, uidplus: true };
        let (r, lines) = move_against(caps, "").await;
        assert_eq!(r.unwrap(), vec![(3, 90)]);
        assert_eq!(lines, ["UID COPY 3 \"Archive\"", "UID STORE 3 +FLAGS.SILENT (\\Deleted)", "UID EXPUNGE 3"]);

        // MOVE when offered.
        let (r, lines) = move_against(super::MoveCaps { moves: true, uidplus: true }, "").await;
        r.unwrap();
        assert_eq!(lines, ["UID MOVE 3 \"Archive\""]);

        // Neither: nothing is sent.
        let (r, lines) = move_against(super::MoveCaps { moves: false, uidplus: false }, "").await;
        assert!(matches!(r, Err(super::MoveFailure::Unsupported)));
        assert!(lines.is_empty());
    }

    #[tokio::test]
    async fn a_copy_whose_originals_stay_says_so() {
        let caps = super::MoveCaps { moves: false, uidplus: true };
        let (r, lines) = move_against(caps, "UID EXPUNGE").await;
        assert!(matches!(r, Err(super::MoveFailure::CopiedNotRemoved(_))));
        assert!(!lines.iter().any(|l| l == "EXPUNGE"), "{lines:?}");
        let (r, _) = move_against(caps, "UID COPY").await;
        assert!(matches!(r, Err(super::MoveFailure::Imap(_))), "nothing copied: may be tried again");
        assert!(super::is_copied_not_removed(&super::copied_not_removed("Archive", "NO")));
        assert!(!super::is_copied_not_removed(&ImapError::ProtocolError("NO: x".into())));
    }

    #[tokio::test]
    async fn uid_expunge_when_the_server_takes_it() {
        let (r, lines) = delete_against("1:523", "").await;
        r.unwrap();
        assert_eq!(lines, ["UID STORE 1:523 +FLAGS.SILENT (\\Deleted)", "UID EXPUNGE 1:523"]);
    }

    #[tokio::test]
    async fn a_refused_uid_expunge_falls_back_to_expunge() {
        let (r, lines) = delete_against("1:523", "UID EXPUNGE").await;
        r.unwrap();
        assert_eq!(lines, ["UID STORE 1:523 +FLAGS.SILENT (\\Deleted)", "UID EXPUNGE 1:523", "EXPUNGE"]);
    }

    /// A session with a scripted server that answers `NO` to commands
    /// starting with `refuse` and `OK` (with the new flags, as a server does
    /// without `.SILENT`) to the rest; and the commands it got.
    async fn scripted(refuse: &'static str) -> (async_imap::Session<tokio::io::DuplexStream>, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((&line, ""));
                let reply = if command.starts_with("LOGIN") {
                    format!("{tag} OK logged in\r\n")
                } else {
                    seen2.lock().unwrap().push(command.to_string());
                    if command.starts_with(refuse) {
                        format!("{tag} NO [CANNOT] Mailbox is read-only\r\n")
                    } else {
                        format!("* 1 FETCH (UID 7 FLAGS (\\Seen))\r\n{tag} OK Done\r\n")
                    }
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        (client.login("u", "p").await.map_err(|(e, _)| e).unwrap(), seen)
    }

    /// Flag and keyword changes in the user's own mailbox: a refused STORE
    /// (read-only folder, ACL, quota) is an error, not a change made; the
    /// session goes on in step.
    #[tokio::test]
    async fn a_refused_flag_store_is_an_error() {
        let (mut session, seen) = scripted("UID STORE 7 ").await;
        let r = super::store_uids(&mut session, "7", "+FLAGS (\\Seen)").await;
        assert!(matches!(r, Err(async_imap::error::Error::No(ref t)) if t.contains("read-only")), "{r:?}");
        super::store_uids(&mut session, "8:9", "-FLAGS.SILENT ($Label1)").await.unwrap();
        assert_eq!(*seen.lock().unwrap(), ["UID STORE 7 +FLAGS (\\Seen)", "UID STORE 8:9 -FLAGS.SILENT ($Label1)"]);
    }

    #[tokio::test]
    async fn a_refused_store_is_an_error_and_nothing_is_expunged() {
        let (r, lines) = delete_against("7", "UID STORE").await;
        assert!(matches!(r, Err(async_imap::error::Error::No(_))));
        assert_eq!(lines, ["UID STORE 7 +FLAGS.SILENT (\\Deleted)"]);
    }
}

#[cfg(test)]
mod expire_tests {
    use super::{expire_selected, ExpireCaps, ExpireFailure};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Runs `expire_selected` against a scripted server: each command is
    /// answered with the untagged lines of the first `(prefix, lines)` it
    /// starts with, then OK. Returns the result and the commands (without tags).
    async fn expire_against(
        caps: ExpireCaps,
        exists: u32,
        remove: bool,
        script: &'static [(&'static str, &'static str)],
    ) -> (Result<super::Expiry, ExpireFailure>, Vec<String>) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((&line, ""));
                let reply = if command.starts_with("LOGIN") {
                    format!("{tag} OK logged in\r\n")
                } else {
                    seen2.lock().unwrap().push(command.to_string());
                    let untagged = script.iter().find(|(p, _)| command.starts_with(p)).map_or("", |(_, l)| l);
                    // A script line "NO ..." / "BAD ..." is the tagged answer instead of OK.
                    if untagged.starts_with("NO ") || untagged.starts_with("BAD ") {
                        format!("{tag} {untagged}\r\n")
                    } else {
                        format!("{untagged}{tag} OK Done\r\n")
                    }
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let mut session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 6, 8).unwrap();
        let r = expire_selected(&mut session, caps, exists, day, remove).await;
        let lines = seen.lock().unwrap().clone();
        (r, lines)
    }

    const BOTH: ExpireCaps = ExpireCaps { savedate: true, uidplus: true };

    #[tokio::test]
    async fn save_dates_where_the_folder_has_them_and_only_these_uids_expunged() {
        let (r, lines) = expire_against(BOTH, 3, true, &[("UID SEARCH 1 SAVEDATESUPPORTED", "* SEARCH 4\r\n"), ("UID SEARCH SAVEDBEFORE", "* SEARCH 4 5 9\r\n")]).await;
        let r = r.unwrap();
        assert_eq!((r.uids, r.by_save_date), (vec![4, 5, 9], true));
        assert_eq!(
            lines,
            [
                "UID SEARCH 1 SAVEDATESUPPORTED",
                "UID SEARCH SAVEDBEFORE 8-Jun-2026",
                "UID STORE 4:5,9 +FLAGS.SILENT (\\Deleted)",
                "UID EXPUNGE 4:5,9"
            ]
        );
    }

    #[tokio::test]
    async fn a_folder_without_save_dates_counts_from_the_received_date() {
        let (r, lines) = expire_against(BOTH, 3, false, &[("UID SEARCH 1 SAVEDATESUPPORTED", "* SEARCH\r\n"), ("UID SEARCH BEFORE", "* SEARCH 2\r\n")]).await;
        let r = r.unwrap();
        assert_eq!((r.uids, r.by_save_date), (vec![2], false));
        assert_eq!(lines, ["UID SEARCH 1 SAVEDATESUPPORTED", "UID SEARCH BEFORE 7-Jun-2026"], "a preview removes nothing; one day more by received date");
    }

    #[tokio::test]
    async fn without_savedate_the_capability_is_not_asked_and_an_empty_folder_not_searched() {
        let caps = ExpireCaps { savedate: false, uidplus: true };
        let (r, lines) = expire_against(caps, 3, true, &[("UID SEARCH BEFORE", "* SEARCH\r\n")]).await;
        assert_eq!(r.unwrap().uids, Vec::<u32>::new());
        assert_eq!(lines, ["UID SEARCH BEFORE 7-Jun-2026"]);
        let (r, lines) = expire_against(BOTH, 0, true, &[]).await;
        assert!(r.unwrap().uids.is_empty());
        assert!(lines.is_empty());
    }

    /// A refused search is never read as "no matches" (async-imap used to
    /// drop the tagged NO/BAD of a SEARCH).
    #[tokio::test]
    async fn refused_searches_fail_closed() {
        // SAVEDATESUPPORTED refused: no fallback to the received date.
        let (r, lines) = expire_against(BOTH, 3, true, &[("UID SEARCH 1 SAVEDATESUPPORTED", "NO [SERVERBUG] Internal error"), ("UID SEARCH BEFORE", "* SEARCH 1 2\r\n")]).await;
        assert!(matches!(r, Err(ExpireFailure::Imap(async_imap::error::Error::No(_)))), "{r:?}");
        assert_eq!(lines, ["UID SEARCH 1 SAVEDATESUPPORTED"], "nothing searched by received date, nothing removed");

        // The main search refused: a failure, not "0 removed".
        let (r, lines) = expire_against(BOTH, 3, true, &[("UID SEARCH 1 SAVEDATESUPPORTED", "* SEARCH 1\r\n"), ("UID SEARCH SAVEDBEFORE", "BAD Unknown search key")]).await;
        assert!(matches!(r, Err(ExpireFailure::Imap(async_imap::error::Error::Bad(_)))), "{r:?}");
        assert_eq!(lines.len(), 2);

        // Without UIDPLUS, SEARCH DELETED refused: unsafe, no EXPUNGE.
        let caps = ExpireCaps { savedate: false, uidplus: false };
        let (r, lines) = expire_against(caps, 5, true, &[("UID SEARCH BEFORE", "* SEARCH 1 2\r\n"), ("UID SEARCH DELETED", "NO [INUSE] Busy")]).await;
        assert!(matches!(r, Err(ExpireFailure::Unsafe)), "{r:?}");
        assert_eq!(lines, ["UID SEARCH BEFORE 7-Jun-2026", "UID SEARCH DELETED"]);
    }

    /// Marked, then the EXPUNGE failed: the marks are taken off again.
    #[tokio::test]
    async fn a_failed_expunge_unmarks_what_it_marked() {
        let (r, lines) = expire_against(BOTH, 3, true, &[("UID SEARCH 1 SAVEDATESUPPORTED", "* SEARCH 4\r\n"), ("UID SEARCH SAVEDBEFORE", "* SEARCH 4 5\r\n"), ("UID EXPUNGE", "NO [SERVERBUG] Oops")]).await;
        assert!(matches!(r, Err(ExpireFailure::Imap(_))), "{r:?}");
        assert_eq!(lines[2..], ["UID STORE 4:5 +FLAGS.SILENT (\\Deleted)", "UID EXPUNGE 4:5", "UID STORE 4:5 -FLAGS.SILENT (\\Deleted)"]);
        // Without UIDPLUS: every chunk marked is unmarked when the EXPUNGE fails.
        let caps = ExpireCaps { savedate: false, uidplus: false };
        let (r, lines) = expire_against(caps, 5, true, &[("UID SEARCH BEFORE", "* SEARCH 1 2\r\n"), ("UID SEARCH DELETED", "* SEARCH\r\n"), ("EXPUNGE", "NO Busy")]).await;
        assert!(r.is_err());
        assert_eq!(lines[2..], ["UID STORE 1:2 +FLAGS.SILENT (\\Deleted)", "EXPUNGE", "UID STORE 1:2 -FLAGS.SILENT (\\Deleted)"]);
    }

    #[tokio::test]
    async fn without_uidplus_a_plain_expunge_only_when_nothing_else_is_marked() {
        let caps = ExpireCaps { savedate: false, uidplus: false };
        let (r, lines) = expire_against(caps, 5, true, &[("UID SEARCH BEFORE", "* SEARCH 1 2\r\n"), ("UID SEARCH DELETED", "* SEARCH 2 7\r\n")]).await;
        assert!(matches!(r, Err(ExpireFailure::Unsafe)));
        assert_eq!(lines, ["UID SEARCH BEFORE 7-Jun-2026", "UID SEARCH DELETED"], "nothing stored or expunged");

        let (r, lines) = expire_against(caps, 5, true, &[("UID SEARCH BEFORE", "* SEARCH 1 2\r\n"), ("UID SEARCH DELETED", "* SEARCH 2\r\n")]).await;
        assert_eq!(r.unwrap().uids, vec![1, 2]);
        assert_eq!(lines, ["UID SEARCH BEFORE 7-Jun-2026", "UID SEARCH DELETED", "UID STORE 1:2 +FLAGS.SILENT (\\Deleted)", "EXPUNGE"]);
    }
}

#[cfg(test)]
mod condstore_tests {
    use super::{ImapClient, RealImapClient};
    use crate::imap::types::ImapCredentials;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// A plain-TCP IMAP server announcing `caps` that refuses CONDSTORE
    /// syntax with BAD unless `caps` has CONDSTORE (as Proton Mail Bridge
    /// does, #159). Returns its port and the commands it got.
    async fn server(caps: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let log = log.clone();
                tokio::spawn(async move {
                    let (r, mut w) = sock.split();
                    let mut lines = BufReader::new(r).lines();
                    w.write_all(b"* OK ready\r\n").await.unwrap();
                    let condstore = caps.contains("CONDSTORE");
                    while let Ok(Some(line)) = lines.next_line().await {
                        let (tag, cmd) = line.split_once(' ').unwrap_or((&line, ""));
                        let upper = cmd.to_ascii_uppercase();
                        log.lock().unwrap().push(cmd.to_string());
                        let reply = if !condstore && (upper.contains("CONDSTORE") || upper.contains("HIGHESTMODSEQ") || upper.contains("CHANGEDSINCE")) {
                            format!("{tag} BAD [Error offset=20]: expected CR\r\n")
                        } else if upper.starts_with("LOGIN") || upper.starts_with("NOOP") {
                            format!("{tag} OK done\r\n")
                        } else if upper.starts_with("CAPABILITY") {
                            format!("* CAPABILITY {caps}\r\n{tag} OK done\r\n")
                        } else if upper.starts_with("STATUS") {
                            let modseq = if upper.contains("HIGHESTMODSEQ") { " HIGHESTMODSEQ 42" } else { "" };
                            format!("* STATUS INBOX (MESSAGES 2 UIDNEXT 3 UIDVALIDITY 7 UNSEEN 1{modseq})\r\n{tag} OK done\r\n")
                        } else if upper.starts_with("SELECT") {
                            let modseq = if condstore { "* OK [HIGHESTMODSEQ 42] x\r\n" } else { "" };
                            format!("* 2 EXISTS\r\n* OK [UIDVALIDITY 7] x\r\n{modseq}{tag} OK [READ-WRITE] done\r\n")
                        } else if upper.starts_with("UID FETCH") {
                            format!("* 1 FETCH (UID 1 FLAGS (\\Seen))\r\n* 2 FETCH (UID 2 FLAGS ())\r\n{tag} OK done\r\n")
                        } else {
                            format!("{tag} BAD unknown\r\n")
                        };
                        if w.write_all(reply.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (port, seen)
    }

    fn client(port: u16) -> (RealImapClient, ImapCredentials) {
        let creds = ImapCredentials {
            host: "127.0.0.1".into(),
            port,
            tls: false,
            email: "alice@example.com".into(),
            password: "pw".into(),
        };
        let client = RealImapClient::new(Arc::new(crate::mail_transport::MailTransport {
            imap_connector: async_native_tls::TlsConnector::new(),
            imap_connect_host: "127.0.0.1".to_string(),
            smtp_connect_host: "127.0.0.1".to_string(),
            smtp_tls_params: None,
            imap_host: Some("127.0.0.1".to_string()),
            imap_port: port,
            imap_tls: false,
            smtp_host: None,
            smtp_port: 587,
            smtp_tls: false,
            allow_private_hosts: true,
            imap_allowed_ports: vec![port],
        }));
        (client, creds)
    }

    /// Without CONDSTORE, STATUS asks no HIGHESTMODSEQ and the flag scan
    /// selects and fetches without CONDSTORE syntax; modseq stays 0
    /// ("unknown"), so the sync compares the folder in full.
    #[tokio::test]
    async fn no_condstore_syntax_without_the_capability() {
        let (port, seen) = server("IMAP4rev1 IDLE UIDPLUS").await;
        let (client, creds) = client(port);
        let status = client.folder_status_extended(&creds, "INBOX").await.expect("STATUS works");
        assert_eq!((status.exists, status.uid_next, status.uid_validity, status.highest_modseq), (2, 3, 7, 0));
        let (flags, modseq) = client.fetch_changed_flags(&creds, "INBOX", 40).await.expect("flag scan works");
        assert_eq!(flags.len(), 2);
        assert_eq!(modseq, 0);
        let seen = seen.lock().unwrap().clone();
        assert!(
            seen.iter().all(|c| { let c = c.to_ascii_uppercase(); !c.contains("CONDSTORE") && !c.contains("HIGHESTMODSEQ") && !c.contains("CHANGEDSINCE") }),
            "{seen:?}"
        );
        assert_eq!(seen.iter().filter(|c| c.eq_ignore_ascii_case("CAPABILITY")).count(), 1, "asked once per session: {seen:?}");
    }

    /// With CONDSTORE they are used as before.
    #[tokio::test]
    async fn condstore_is_used_when_announced() {
        let (port, seen) = server("IMAP4rev1 IDLE CONDSTORE").await;
        let (client, creds) = client(port);
        assert_eq!(client.folder_status_extended(&creds, "INBOX").await.unwrap().highest_modseq, 42);
        assert_eq!(client.fetch_changed_flags(&creds, "INBOX", 40).await.unwrap().1, 42);
        let seen = seen.lock().unwrap().clone();
        assert!(seen.iter().any(|c| c.contains("HIGHESTMODSEQ")), "{seen:?}");
        assert!(seen.iter().any(|c| c.contains("(CONDSTORE)")), "{seen:?}");
        assert!(seen.iter().any(|c| c.contains("CHANGEDSINCE 40")), "{seen:?}");
    }
}

#[cfg(test)]
mod signed_body_tests {
    use super::parse_body;

    /// A multipart/signed S/MIME message: `signed` as the signed part, a
    /// signature (its bytes are not checked here), then `extra` parts.
    fn signed_with(signed: &str, extra: &[&str]) -> Vec<u8> {
        let mut s = String::from(
            "From: alice@example.com\r\nTo: bob@example.com\r\nSubject: Signed\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; micalg=sha-256; boundary=\"BOUND\"\r\n\r\n\
             --BOUND\r\n",
        );
        s.push_str(signed);
        s.push_str(
            "\r\n--BOUND\r\nContent-Type: application/pkcs7-signature; name=smime.p7s\r\nContent-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment; filename=smime.p7s\r\n\r\nMIIBAA==\r\n",
        );
        for part in extra {
            s.push_str("--BOUND\r\n");
            s.push_str(part);
            s.push_str("\r\n");
        }
        s.push_str("--BOUND--\r\n");
        s.into_bytes()
    }

    const TEXT: &str = "Content-Type: text/plain; charset=utf-8\r\n\r\nHello Bob, this is signed.";
    const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n\r\n<p>Pay to the new account</p>";
    const PDF: &str = "Content-Type: application/pdf; name=invoice.pdf\r\nContent-Disposition: attachment; filename=invoice.pdf\r\n\
                       Content-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK";

    fn names(raw: &[u8]) -> Vec<String> {
        parse_body(1, raw).unwrap().attachments.into_iter().map(|a| a.filename.unwrap_or_default()).collect()
    }

    #[test]
    fn a_signed_message_shows_its_signed_part_and_lists_the_signature() {
        let raw = signed_with(TEXT, &[]);
        let body = parse_body(1, &raw).unwrap();
        assert!(body.text_plain.unwrap().contains("this is signed"));
        assert!(body.text_html.is_none());
        assert_eq!(names(&raw), ["smime.p7s"]);
        assert!(body.raw_headers.contains("Subject: Signed"), "the header stays the outer one");
    }

    #[test]
    fn parts_added_beside_the_signed_part_are_not_shown() {
        let raw = signed_with(TEXT, &[HTML, PDF]);
        let body = parse_body(1, &raw).unwrap();
        assert!(body.text_plain.unwrap().contains("this is signed"));
        assert!(body.text_html.is_none(), "the added HTML is not the body");
        assert_eq!(names(&raw), ["smime.p7s"], "the added PDF is not listed");
    }

    #[test]
    fn a_signed_part_without_text_does_not_take_an_added_body() {
        let raw = signed_with(PDF, &[HTML]);
        let body = parse_body(1, &raw).unwrap();
        assert!(body.text_html.is_none());
        assert!(!body.text_plain.unwrap_or_default().contains("new account"));
        assert_eq!(names(&raw), ["invoice.pdf", "smime.p7s"]);
    }

    /// The same as OpenPGP/MIME (RFC 3156).
    fn pgp_signed_with(signed: &str, extra: &[&str]) -> Vec<u8> {
        let raw = String::from_utf8(signed_with(signed, extra)).unwrap();
        raw.replace("protocol=\"application/pkcs7-signature\"; micalg=sha-256", "protocol=\"application/pgp-signature\"; micalg=pgp-sha256")
            .replace(
                "Content-Type: application/pkcs7-signature; name=smime.p7s\r\nContent-Transfer-Encoding: base64\r\n\
                 Content-Disposition: attachment; filename=smime.p7s\r\n\r\nMIIBAA==",
                "Content-Type: application/pgp-signature; name=signature.asc\r\n\r\n-----BEGIN PGP SIGNATURE-----\r\n\r\niQ==\r\n-----END PGP SIGNATURE-----",
            )
            .into_bytes()
    }

    #[test]
    fn pgp_signed_mail_shows_only_its_signed_part_too() {
        use crate::imap::types::PgpStatusKind;
        let raw = pgp_signed_with(TEXT, &[]);
        let body = parse_body(1, &raw).unwrap();
        assert!(body.text_plain.as_deref().unwrap().contains("this is signed"));
        let pgp = body.pgp_status.expect("PGP/MIME");
        assert_eq!(pgp.kind, PgpStatusKind::Signed);
        assert!(pgp.signature.as_deref().unwrap().contains("BEGIN PGP SIGNATURE"));
        assert!(!pgp.outside);
        assert_eq!(names(&raw), ["signature.asc"]);

        // Parts beside it: not the body, not listed, and said so for the browser.
        let raw = pgp_signed_with(TEXT, &[HTML, PDF]);
        let body = parse_body(1, &raw).unwrap();
        assert!(body.text_html.is_none(), "the added HTML is not the body");
        let pgp = body.pgp_status.expect("PGP/MIME");
        assert!(pgp.outside);
        // What the browser checks is still exactly the first part.
        use base64::Engine;
        let content = base64::engine::general_purpose::STANDARD.decode(pgp.signed_content.unwrap()).unwrap();
        assert_eq!(content, TEXT.as_bytes());
        assert_eq!(names(&raw), ["signature.asc"], "the added PDF is not listed");
    }

    #[test]
    fn files_inside_the_signed_part_are_listed() {
        let mixed = format!(
            "Content-Type: multipart/mixed; boundary=\"IN\"\r\n\r\n--IN\r\n{TEXT}\r\n--IN\r\n{PDF}\r\n--IN--"
        );
        let raw = signed_with(&mixed, &[]);
        assert_eq!(names(&raw), ["invoice.pdf", "smime.p7s"]);
    }
}

#[cfg(test)]
mod message_id_lookup_tests {
    use super::{FolderKey, FolderState, MessageIdCache};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    type Session = async_imap::Session<tokio::io::DuplexStream>;

    /// A session with a scripted server that answers each command with the
    /// first reply whose key the command contains (`{tag}` replaced), and
    /// the commands it got.
    async fn scripted(replies: &'static [(&'static str, &'static str)]) -> (Session, Arc<Mutex<Vec<String>>>) {
        let (client_end, server_end) = tokio::io::duplex(8192);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server_end);
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let tag = line.split(' ').next().unwrap_or("").to_string();
                if line.contains(" LOGIN ") {
                    write.write_all(format!("{tag} OK logged in\r\n").as_bytes()).await.unwrap();
                    continue;
                }
                seen2.lock().unwrap().push(line.clone());
                let reply = replies.iter().find(|(key, _)| line.contains(key)).map(|(_, r)| *r).unwrap_or("{tag} OK done\r\n");
                write.write_all(reply.replace("{tag}", &tag).as_bytes()).await.unwrap();
            }
        });
        let mut client = async_imap::Client::new(client_end);
        client.read_response().await.unwrap();
        let session = client.login("u", "p").await.map_err(|(e, _)| e).unwrap();
        (session, seen)
    }

    fn key() -> FolderKey {
        FolderKey { server: "mail.example.com:993".into(), login: "alice@example.com".into(), folder: "INBOX".into() }
    }

    fn state(uid_next: u32, exists: u32) -> Option<FolderState> {
        Some(FolderState { uid_validity: 7, uid_next, exists })
    }

    async fn find(session: &mut Session, cache: &MessageIdCache, state: Option<FolderState>, id: &str) -> Vec<u32> {
        super::uids_with_message_id(session, cache, &key(), state, id).await.unwrap()
    }

    /// The UIDs `uids_with_message_id` finds against a scripted server, with
    /// nothing remembered, and the commands it sent.
    async fn lookup(replies: &'static [(&'static str, &'static str)], exists: u32) -> (Vec<u32>, Vec<String>) {
        let (mut session, seen) = scripted(replies).await;
        let uids = find(&mut session, &MessageIdCache::new(), state(10, exists), "<b@example.com>").await;
        let lines = seen.lock().unwrap().clone();
        (uids, lines)
    }

    fn count(seen: &Mutex<Vec<String>>, what: &str) -> usize {
        seen.lock().unwrap().iter().filter(|l| l.contains(what)).count()
    }

    const FETCH: &str = "* 1 FETCH (UID 4 BODY[HEADER.FIELDS (MESSAGE-ID)] {31}\r\nMessage-ID: <a@example.com>\r\n\r\n)\r\n\
                         * 2 FETCH (UID 9 BODY[HEADER.FIELDS (MESSAGE-ID)] {31}\r\nMessage-ID: <b@example.com>\r\n\r\n)\r\n\
                         {tag} OK done\r\n";
    /// What a server with UIDs 4, 9 and 11 answers to `UID FETCH 10:*`.
    const FETCH_NEW: &str = "* 3 FETCH (UID 11 BODY[HEADER.FIELDS (MESSAGE-ID)] {31}\r\nMessage-ID: <c@example.com>\r\n\r\n)\r\n\
                             {tag} OK done\r\n";
    /// Stalwart's default search index: no headers.
    const NO_HEADERS: &[(&str, &str)] = &[("HEADER Message-ID", "* SEARCH\r\n{tag} OK done\r\n"), ("FETCH 10:*", FETCH_NEW), ("FETCH 1:*", FETCH)];

    #[tokio::test]
    async fn a_server_that_searches_headers_is_only_searched() {
        let (uids, lines) = lookup(&[("HEADER Message-ID \"<b", "* SEARCH 9\r\n{tag} OK done\r\n")], 2).await;
        assert_eq!(uids, vec![9]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        // Not there: the newest message has a Message-ID the server finds, so
        // the answer stands and nothing is fetched, also when asked again.
        let replies: &[(&str, &str)] = &[("HEADER Message-ID \"<b", "* SEARCH\r\n{tag} OK done\r\n"), ("UID * HEADER", "* SEARCH 9\r\n{tag} OK done\r\n")];
        let (mut session, seen) = scripted(replies).await;
        let cache = MessageIdCache::new();
        for _ in 0..2 {
            assert!(find(&mut session, &cache, state(10, 2), "<b@example.com>").await.is_empty());
        }
        assert_eq!(count(&seen, "FETCH"), 0, "{seen:?}");
        assert_eq!(count(&seen, "UID * HEADER"), 2, "{seen:?}");
    }

    /// Stalwart's default search index has no headers: it finds no message
    /// by Message-ID, so the Message-IDs are fetched and compared.
    #[tokio::test]
    async fn a_server_that_cannot_search_headers_has_them_compared() {
        let (uids, lines) = lookup(NO_HEADERS, 2).await;
        assert_eq!(uids, vec![9]);
        assert!(lines.iter().any(|l| l.ends_with("UID FETCH 1:* (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])")), "{lines:?}");
        // An empty folder is not asked.
        let (uids, lines) = lookup(NO_HEADERS, 0).await;
        assert!(uids.is_empty());
        assert_eq!(lines.len(), 1, "{lines:?}");
    }

    /// Lookups in an unchanged folder fetch it once, and after the first the
    /// server is neither searched nor probed again.
    #[tokio::test]
    async fn an_unchanged_folder_is_fetched_once() {
        let (mut session, seen) = scripted(NO_HEADERS).await;
        let cache = MessageIdCache::new();
        assert_eq!(find(&mut session, &cache, state(10, 2), "<b@example.com>").await, vec![9]);
        assert_eq!(find(&mut session, &cache, state(10, 2), "<a@example.com>").await, vec![4]);
        assert!(find(&mut session, &cache, state(10, 2), "<c@example.com>").await.is_empty());
        assert_eq!(count(&seen, "FETCH"), 1, "{seen:?}");
        assert_eq!(count(&seen, "UID * HEADER"), 1, "{seen:?}");
        assert_eq!(count(&seen, "SEARCH HEADER"), 1, "{seen:?}");
    }

    /// A message added (by Rave too) raises UIDNEXT: only the new UIDs are
    /// fetched; a removed one lowers EXISTS: the folder is fetched again.
    #[tokio::test]
    async fn a_changed_folder_is_fetched_again() {
        let (mut session, seen) = scripted(NO_HEADERS).await;
        let cache = MessageIdCache::new();
        assert_eq!(find(&mut session, &cache, state(10, 2), "<b@example.com>").await, vec![9]);
        assert_eq!(find(&mut session, &cache, state(12, 3), "<c@example.com>").await, vec![11]);
        assert_eq!(count(&seen, "FETCH 10:*"), 1, "{seen:?}");
        assert_eq!(count(&seen, "FETCH 1:*"), 1, "{seen:?}");
        assert_eq!(find(&mut session, &cache, state(12, 2), "<b@example.com>").await, vec![9]);
        assert_eq!(count(&seen, "FETCH 1:*"), 2, "{seen:?}");
    }

    /// Stalwart after `headers` was added to its index: new mail is found by
    /// the server (so the probe passes), mail from before only in what Rave
    /// kept of the folder.
    #[tokio::test]
    async fn kept_message_ids_answer_what_the_server_misses() {
        let indexed: &[(&str, &str)] = &[
            ("UID * HEADER", "* SEARCH 11\r\n{tag} OK done\r\n"),
            ("HEADER Message-ID \"<c", "* SEARCH 11\r\n{tag} OK done\r\n"),
            ("HEADER Message-ID", "* SEARCH\r\n{tag} OK done\r\n"),
            ("FETCH 10:*", FETCH_NEW),
            ("FETCH 1:*", FETCH),
        ];
        let fresh = MessageIdCache::new();
        let (mut session, seen) = scripted(indexed).await;
        // Without kept Message-IDs, the probe passes and the miss stands.
        assert!(find(&mut session, &fresh, state(12, 3), "<b@example.com>").await.is_empty());
        assert_eq!(count(&seen, "FETCH"), 0, "{seen:?}");
        // With them (kept from before, when the verdict has run out), the
        // old message is found without asking the probe.
        let (mut session, seen) = scripted(indexed).await;
        let verdict_expired = MessageIdCache::new();
        verdict_expired.store(key(), FolderState { uid_validity: 7, uid_next: 10, exists: 2 }, vec![(4, Some("a@example.com".into())), (9, Some("b@example.com".into()))]);
        assert_eq!(find(&mut session, &verdict_expired, state(12, 3), "<c@example.com>").await, vec![11]);
        assert_eq!(find(&mut session, &verdict_expired, state(12, 3), "<b@example.com>").await, vec![9]);
        assert_eq!(count(&seen, "UID * HEADER"), 0, "{seen:?}");
        assert_eq!(count(&seen, "FETCH 10:*"), 1, "{seen:?}");
        assert_eq!(count(&seen, "FETCH 1:*"), 0, "{seen:?}");
    }
}

#[cfg(test)]
mod nested_message_tests {
    use super::parse_body;

    /// #207: a forwarded message (message/rfc822) declared 8bit whose body is
    /// base64, as one came in a user's Sent folder. mail-parser 0.11.3 made
    /// it a nested message without parts and panicked on its contents.
    const MISLABELLED: &str = "From: alice@example.com\r\nTo: bob@example.com\r\nSubject: outer\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n\
        --b1\r\nContent-Type: text/plain\r\n\r\nsee attached\r\n\
        --b1\r\nContent-Type: message/rfc822; name=\"x.eml\"\r\nContent-Transfer-Encoding: 8bit\r\n\
        Content-Disposition: attachment; filename=\"x.eml\"\r\n\r\n\
        RnJvbTogYUBleGFtcGxlLmNvbQ0KVG86IGJAZXhhbXBsZS5jb20NClN1YmplY3Q6IGlubmVyDQoN\r\n\
        CmhlbGxvDQo=\r\n--b1--\r\n";

    #[test]
    fn a_forwarded_message_that_is_not_one_still_reads() {
        let body = parse_body(1, MISLABELLED.as_bytes()).unwrap();
        assert_eq!(body.text_plain.as_deref().map(str::trim), Some("see attached"));
        assert!(body.text_html.is_none());
        assert!(body.raw_headers.contains("Subject: outer"));
        // The odd part is offered as it came, to download.
        let [att] = body.attachments.as_slice() else { panic!("one attachment, got {}", body.attachments.len()) };
        assert_eq!(att.filename.as_deref(), Some("x.eml"));
        assert_eq!(att.content_type, "message/rfc822");
        let data = String::from_utf8_lossy(&att.data);
        assert!(data.starts_with("RnJvbTog") && data.trim_end().ends_with("CmhlbGxvDQo="), "{data}");
        assert!(!data.contains("--b1"), "the closing boundary is not part of it");
    }
}
