//! Storing imported mail here: what every import shares, whatever it reads
//! (Gmail's All Mail, `import`; the folders of any IMAP server,
//! `import_imap`; an mbox, a Google Takeout archive or an Outlook .pst file,
//! `mail_import`).
//!
//! - [`append`]: IMAP APPEND with the user's own login (no Sieve, no vacation
//!   replies), the message's flags and keywords and its original arrival
//!   time, tried [`MAX_TRIES`] times. Before another try the folder is
//!   searched for the message (an APPEND whose answer was lost may have
//!   arrived), by a header only this import writes ([`Find`]). A login the
//!   server rejects, a full mailbox and a server that cannot be reached end
//!   the run ([`AppendFail`]); a message the server refuses is reported and
//!   the import goes on.
//! - [`quiet`]: imported mail is old mail: marked so the sync sends no
//!   notification, push or Rave-side rule for it.
//! - [`Keywords`]: a tag's keyword, the tag made the first time a label needs it.
//! - [`gmail_targets`]: Inbox, Sent and Archive here for Gmail's mapping
//!   (`gmail::Place`), Archive made when missing, and whether they take tags.

use std::collections::HashMap;

use super::{codes, FetchError, FetchService};
use crate::db;
use crate::db::fetch_import as fi;
use crate::imap::client::ImapCredentials;

/// Tries of one APPEND before the message is reported as refused.
pub const MAX_TRIES: u32 = 3;

/// How to find a message here whose APPEND may have arrived after all.
#[derive(Debug, Clone, Copy)]
pub enum Find<'a> {
    /// A header only the import writes (`X-GM-MSGID`, `X-Rave-Import-Id`).
    Header(&'a str, &'a str),
    /// The Message-ID (when nothing better is there).
    MessageId(&'a str),
    /// Not to be found: a second try may store it twice.
    Nothing,
}

/// Where `find` is in `folder` here: its UID there.
pub async fn find_here(svc: &FetchService, creds: &ImapCredentials, folder: &str, find: Find<'_>) -> Option<u32> {
    let uids = match find {
        Find::Header(name, value) => svc.local_imap.find_uids_by_header(creds, folder, name, value).await.ok()?,
        Find::MessageId(mid) => svc.local_imap.find_uids_by_message_id(creds, folder, mid).await.ok()?,
        Find::Nothing => return None,
    };
    uids.last().copied()
}

/// What became of an APPEND.
#[derive(Debug, Clone, PartialEq)]
pub enum Appended {
    /// Stored, with its UID here when the server says (APPENDUID).
    Here(Option<u32>),
    /// The server here refused this message every time (why).
    Refused(String),
}

/// Why an APPEND stops the import (the caller cleans up its claim, then
/// returns [`AppendFail::into_error`]).
#[derive(Debug, Clone, PartialEq)]
pub enum AppendFail {
    /// The server here rejected the stored login.
    Auth,
    /// The mailbox here is full (the server's answer).
    Quota(String),
    /// The server here cannot be reached or the folder cannot be opened.
    Down(String),
}

impl AppendFail {
    pub fn into_error(self) -> FetchError {
        match self {
            AppendFail::Auth => FetchError::new(codes::NEEDS_LOGIN, "This server rejected your stored login"),
            AppendFail::Quota(text) => FetchError::new(crate::error::codes::QUOTA_EXCEEDED, "Your mailbox is full").with_detail(text),
            AppendFail::Down(text) => FetchError::new(codes::DELIVERY_FAILED, "Storing the message here failed").with_detail(text),
        }
    }
}

/// One message to store here.
pub struct ToStore<'a> {
    pub folder: &'a str,
    pub message: &'a [u8],
    /// System flags and keywords.
    pub flags: &'a [String],
    /// The arrival time, in IMAP's INTERNALDATE form (`deliver::imap_internal_date`).
    pub date: Option<&'a str>,
    /// How to find it here when an APPEND's answer was lost.
    pub find: Find<'a>,
}

/// Store a message here, trying again when the server refuses it for a
/// moment. `log_id` names the import in the log.
pub async fn append(svc: &FetchService, user: &str, creds: &ImapCredentials, m: ToStore<'_>, log_id: i64) -> Result<Appended, AppendFail> {
    let ToStore { folder, message, flags, date, find } = m;
    let flag_refs: Vec<&str> = flags.iter().map(String::as_str).collect();
    let mut last = String::new();
    for attempt in 1..=MAX_TRIES {
        if attempt > 1
            && let Some(here) = find_here(svc, creds, folder, find).await
        {
            // The last try arrived after all.
            return Ok(Appended::Here(Some(here)));
        }
        match svc.local_imap.append_import(creds, folder, message, &flag_refs, date).await {
            Ok(here) => {
                svc.db.stats().messages(user, crate::internal_stats::Key::MailImported, crate::internal_stats::Key::MailImportedBytes, 1, message.len() as u64);
                return Ok(Appended::Here(here));
            }
            Err(crate::imap::error::ImapError::AuthenticationFailed) => {
                svc.session_rejected(user, &creds.password);
                return Err(AppendFail::Auth);
            }
            Err(e) => {
                let text = e.to_string();
                if crate::error::mentions_quota(&text) {
                    return Err(AppendFail::Quota(text));
                }
                // Is it this message, or the server here?
                if svc.local_imap.permanent_flags(creds, folder).await.is_err() {
                    return Err(AppendFail::Down(text));
                }
                tracing::warn!(import = log_id, attempt, error = %text, "Import: the server here refused a message");
                last = text;
            }
        }
    }
    Ok(Appended::Refused(last))
}

/// Mark a message here as imported (not new mail): by its UID after the
/// APPEND, or by its Message-ID before it (the sync may see it first).
pub async fn quiet(svc: &FetchService, user: &str, folder: &str, uid: Option<u32>, mid: Option<&str>, now: i64) -> Result<(), FetchError> {
    let (folder, mid) = (folder.to_string(), mid.map(str::to_string));
    super::import::dbq(svc, user, move |c| match (uid, mid) {
        (Some(uid), _) => fi::quiet_by_uid(c, &folder, uid, now).map_err(String::from),
        (None, Some(mid)) => fi::quiet_by_id(c, &folder, &mid, now).map_err(String::from),
        (None, None) => Ok(()),
    })
    .await
}

/// Tag name (lower case) → its keyword, for one run of an import.
#[derive(Debug, Default)]
pub struct Keywords(HashMap<String, String>);

impl Keywords {
    /// The keyword of a tag (made the first time a label needs it).
    pub async fn of(&mut self, svc: &FetchService, user: &str, name: &str) -> Result<String, FetchError> {
        if let Some(k) = self.0.get(&name.to_lowercase()) {
            return Ok(k.clone());
        }
        let n = name.to_string();
        let keyword = super::import::dbq(svc, user, move |c| {
            let tags = db::tags::all_tags(c)?;
            if let Some(t) = tags.iter().find(|t| t.name.to_lowercase() == n.to_lowercase()) {
                return Ok(t.keyword.clone());
            }
            db::tags::create_tag(c, &uuid::Uuid::new_v4().to_string(), &n, crate::tag_keywords::DEFAULT_TAG_COLOR).map_err(String::from)
        })
        .await?;
        self.0.insert(name.to_lowercase(), keyword.clone());
        Ok(keyword)
    }
}

/// The folders here Gmail's mapping puts mail into.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Targets {
    pub inbox: String,
    pub sent: String,
    pub archive: String,
}

impl Targets {
    pub fn of(&self, place: super::gmail::Place) -> &str {
        use super::gmail::Place;
        match place {
            Place::Inbox | Place::Skip => &self.inbox,
            Place::Sent => &self.sent,
            Place::Archive => &self.archive,
        }
    }
}

/// Inbox, Sent and Archive here (Archive made when missing), and whether
/// all three take new keywords (PERMANENTFLAGS `\*`): else labels are kept
/// in the `X-Gmail-Labels` header only. `deliver_to`: the account's "deliver
/// to folder" (made when missing), which takes the inbox's place, so the
/// imported Inbox is where the account's new mail arrives.
pub async fn gmail_targets(svc: &FetchService, creds: &ImapCredentials, log_id: i64, deliver_to: Option<&str>) -> (Targets, bool) {
    let local = &svc.local_imap;
    let folders = local.list_folders(creds).await.unwrap_or_default();
    let find = |attr: &str, names: &[&str]| {
        folders
            .iter()
            .find(|f| f.attributes.iter().any(|a| a.eq_ignore_ascii_case(attr)))
            .or_else(|| folders.iter().find(|f| names.iter().any(|n| f.name.eq_ignore_ascii_case(n))))
            .map(|f| f.name.clone())
    };
    let inbox = match deliver_to.map(str::trim).filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("INBOX")) {
        Some(own) => {
            if !folders.iter().any(|f| f.name == own) && local.create_folder(creds, own).await.is_ok() {
                tracing::info!(import = log_id, "Import: created the account's deliver folder");
            }
            own.to_string()
        }
        None => folders.iter().find(|f| f.name.eq_ignore_ascii_case("INBOX")).map(|f| f.name.clone()).unwrap_or_else(|| "INBOX".into()),
    };
    let sent = find("\\Sent", &["Sent", "Sent Items", "Sent Messages", "Skickat"]).unwrap_or_else(|| "Sent".into());
    let archive = match find("\\Archive", &["Archive", "Arkiv"]) {
        Some(a) => a,
        None => {
            if local.create_folder(creds, "Archive").await.is_ok() {
                tracing::info!("Import: created the Archive folder");
            }
            "Archive".into()
        }
    };
    let mut tags_ok = true;
    for f in [&inbox, &sent, &archive] {
        let permanent = local.permanent_flags(creds, f).await.unwrap_or_default();
        tags_ok &= permanent.iter().any(|p| p == "\\*");
    }
    if !tags_ok {
        tracing::info!(import = log_id, "Import: the folders here take no new keywords; labels are kept in the X-Gmail-Labels header only");
    }
    (Targets { inbox, sent, archive }, tags_ok)
}
