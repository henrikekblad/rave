use serde::{Deserialize, Serialize};

use crate::folder_cipher::FolderId;

pub use crate::imap::types::PgpMessageStatus;

pub use crate::email_theme::EmailTheme;

/// Default page size for paginated list queries.
pub fn default_per_page() -> u32 {
    50
}

/// Query parameters for `GET /api/folders/:folder/messages`.
#[derive(Clone, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ListMessagesQuery {
    #[serde(default)]
    pub(crate) page: u32,
    #[serde(default = "default_per_page")]
    pub(crate) per_page: u32,
    /// Check the server now, even if the folder was checked recently
    /// (pull-to-refresh, the Refresh button).
    #[serde(default)]
    pub(crate) refresh: bool,
    /// Group the list into conversations (one row per thread, the default),
    /// or list every message on its own row (`threads=false`).
    #[serde(default = "default_true")]
    pub(crate) threads: bool,
    /// Only the messages dated in this calendar year (archive by year),
    /// counted in the time zone `tz_offset` minutes east of UTC.
    #[serde(default)]
    pub(crate) year: Option<i32>,
    /// Minutes east of UTC at New Year in the user's time zone (the browser's
    /// `-new Date(year, 0, 1).getTimezoneOffset()`); 0 when left out.
    #[serde(default)]
    pub(crate) tz_offset: Option<i32>,
    /// Only the mail of one connected account (its id), or `direct` for mail
    /// that arrived in this mailbox itself (the per-account inbox).
    #[serde(default)]
    pub(crate) source: Option<String>,
    /// One tab of the split inbox (`primary`, `promotions`, `social`,
    /// `updates`, `forums`; `crate::inbox_tabs`). Only while the split inbox
    /// is on and in a folder with tabs; otherwise the whole folder.
    #[serde(default)]
    pub(crate) tab: Option<String>,
    /// Quick filters (`1`/`true`): only unread, starred (flagged) or messages
    /// with attachments; they combine with each other, `year` and `source`.
    #[serde(default, deserialize_with = "query_flag")]
    pub(crate) unread: bool,
    #[serde(default, deserialize_with = "query_flag")]
    pub(crate) flagged: bool,
    #[serde(default, deserialize_with = "query_flag")]
    pub(crate) has_attachment: bool,
    /// In a shared mailbox's folder: only the conversations assigned to the
    /// member (`me`) or to nobody (`none`; `crate::shared_mailbox::assign`).
    /// Elsewhere it changes nothing.
    #[serde(default)]
    pub(crate) assigned: Option<String>,
    /// An inbox section (Settings → Reading, *Inbox type*): only the
    /// messages of one [`SectionSpec`] (`unread`, `starred`, `tag:<id>`,
    /// `source:<account id>|direct`, `search:<saved search id>`).
    #[serde(default)]
    pub(crate) section: Option<String>,
    /// The sections before this one, a comma list of [`SectionSpec`]s
    /// (at most [`MAX_EXCEPT`]): their messages are left out, so a message
    /// shows in the first section it matches. With conversations on, a
    /// conversation with a message in one of them is left out whole.
    #[serde(default)]
    pub(crate) except: Option<String>,
}

/// Most sections a list leaves out (`except`): four sections, then
/// *Everything else*.
pub(crate) const MAX_EXCEPT: usize = 4;

/// What an inbox section holds, as a list's `section` and `except` name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SectionSpec {
    Unread,
    Starred,
    /// A tag's id.
    Tag(String),
    Source(ListSource),
    /// A saved mail search's id.
    Search(i64),
}

impl SectionSpec {
    pub(crate) fn parse(value: &str) -> Option<SectionSpec> {
        let value = value.trim();
        match value {
            "unread" => return Some(SectionSpec::Unread),
            "starred" => return Some(SectionSpec::Starred),
            _ => {}
        }
        let (kind, id) = value.split_once(':')?;
        match kind {
            "tag" if !id.is_empty() && id.len() <= 100 => Some(SectionSpec::Tag(id.to_string())),
            "source" if id == "direct" => Some(SectionSpec::Source(ListSource::Direct)),
            "source" => id.parse::<i64>().ok().filter(|id| *id > 0).map(|id| SectionSpec::Source(ListSource::Account(id))),
            "search" => id.parse::<i64>().ok().filter(|id| *id > 0).map(SectionSpec::Search),
            _ => None,
        }
    }
}

/// The messages each saved search of a list's sections matches in the
/// folder (`crate::search::mail::matching_in_folder`), by saved search id.
pub(crate) type SectionSearches = std::collections::HashMap<i64, Vec<u32>>;

fn bad_section(value: &str) -> crate::error::AppError {
    crate::error::AppError::BadRequest(format!("Not an inbox section: {value}"))
}

/// A query switch: `1`/`true` on, `0`/`false`/empty off.
fn query_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let s = String::deserialize(d)?;
    match s.as_str() {
        "1" | "true" => Ok(true),
        "" | "0" | "false" => Ok(false),
        _ => Err(serde::de::Error::custom("expected 1 or 0")),
    }
}

/// `source=` of a message list: one connected account, or direct mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListSource {
    Account(i64),
    Direct,
}

/// Earliest and latest year `year=` accepts (1970 holds mail without a date).
pub(crate) const YEAR_RANGE: std::ops::RangeInclusive<i32> = 1900..=9999;
/// Widest offsets from UTC in use (UTC-12 to UTC+14), in minutes.
pub(crate) const TZ_OFFSET_RANGE: std::ops::RangeInclusive<i32> = -720..=840;

/// Check a `tz_offset` query value (None = UTC).
pub(crate) fn validate_tz_offset(tz_offset: Option<i32>) -> Result<i32, crate::error::AppError> {
    let tz = tz_offset.unwrap_or(0);
    if !TZ_OFFSET_RANGE.contains(&tz) {
        return Err(crate::error::AppError::BadRequest("tz_offset must be between -720 and 840 minutes".to_string()));
    }
    Ok(tz)
}

impl ListMessagesQuery {
    /// The date range `year`/`tz_offset` ask for (`DateRange::ALL` without a
    /// year), or a 400 for values out of range.
    pub(crate) fn date_range(&self) -> Result<crate::db::messages::DateRange, crate::error::AppError> {
        use crate::db::messages::DateRange;
        let tz = validate_tz_offset(self.tz_offset)?;
        let Some(year) = self.year else {
            return Ok(DateRange::ALL);
        };
        if !YEAR_RANGE.contains(&year) {
            return Err(crate::error::AppError::BadRequest("year must be between 1900 and 9999".to_string()));
        }
        DateRange::year(year, tz).ok_or_else(|| crate::error::AppError::BadRequest("invalid year".to_string()))
    }
    /// The `source` asked for, or a 400 for a value that is neither an
    /// account id nor `direct`.
    pub(crate) fn list_source(&self) -> Result<Option<ListSource>, crate::error::AppError> {
        match self.source.as_deref() {
            None | Some("") => Ok(None),
            Some("direct") => Ok(Some(ListSource::Direct)),
            Some(id) => id
                .parse::<i64>()
                .ok()
                .filter(|id| *id > 0)
                .map(|id| Some(ListSource::Account(id)))
                .ok_or_else(|| crate::error::AppError::BadRequest("source must be an account id or direct".to_string())),
        }
    }
    /// The `assigned` asked for, or a 400 for a value that is neither `me` nor `none`.
    pub(crate) fn list_assigned(&self) -> Result<Option<crate::shared_mailbox::assign::Which>, crate::error::AppError> {
        match self.assigned.as_deref() {
            None | Some("") => Ok(None),
            Some(v) => crate::shared_mailbox::assign::Which::parse(v)
                .map(Some)
                .ok_or_else(|| crate::error::AppError::BadRequest("assigned must be me or none".to_string())),
        }
    }
    /// The section asked for (`section`), or a 400 for one that does not read.
    pub(crate) fn list_section(&self) -> Result<Option<SectionSpec>, crate::error::AppError> {
        match self.section.as_deref() {
            None | Some("") => Ok(None),
            Some(v) => SectionSpec::parse(v).map(Some).ok_or_else(|| bad_section(v)),
        }
    }
    /// The sections left out (`except`), or a 400 for one that does not read
    /// or more than [`MAX_EXCEPT`].
    pub(crate) fn list_except(&self) -> Result<Vec<SectionSpec>, crate::error::AppError> {
        let Some(list) = self.except.as_deref().filter(|v| !v.is_empty()) else { return Ok(Vec::new()) };
        let specs = list.split(',').map(|v| SectionSpec::parse(v).ok_or_else(|| bad_section(v))).collect::<Result<Vec<_>, _>>()?;
        if specs.len() > MAX_EXCEPT {
            return Err(crate::error::AppError::BadRequest(format!("At most {MAX_EXCEPT} sections before another")));
        }
        Ok(specs)
    }
    /// Whether the list is an inbox section's (`section` or `except`).
    pub(crate) fn is_section(&self) -> bool {
        self.section.as_deref().is_some_and(|v| !v.is_empty()) || self.except.as_deref().is_some_and(|v| !v.is_empty())
    }
    /// The saved searches the section and those before it are made of.
    pub(crate) fn section_searches(&self) -> Result<Vec<i64>, crate::error::AppError> {
        let mut ids: Vec<i64> = self.list_section()?.into_iter().chain(self.list_except()?).filter_map(|s| match s {
            SectionSpec::Search(id) => Some(id),
            _ => None,
        }).collect();
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }
    /// The `tab` asked for, or a 400 for a name that is not a category.
    pub(crate) fn list_tab(&self) -> Result<Option<crate::inbox_tabs::Category>, crate::error::AppError> {
        match self.tab.as_deref() {
            None | Some("") => Ok(None),
            Some(name) => crate::inbox_tabs::Category::parse(name)
                .map(Some)
                .ok_or_else(|| crate::error::AppError::BadRequest("tab must be primary, promotions, social, updates or forums".to_string())),
        }
    }
}

/// Response for `GET /api/folders/:folder/sources`: the connected accounts
/// whose mail is delivered into the folder, each with its unread messages
/// there, and the unread mail that arrived directly (per-account inbox).
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct FolderSourcesResponse {
    pub(crate) accounts: Vec<SourceAccount>,
    /// Unread messages that arrived in this mailbox itself.
    pub(crate) direct_unread: u32,
    /// Cached messages whose account is not known yet (cached before Rave
    /// recorded it; the sync worker fills them in, and the counts follow).
    pub(crate) unknown: u32,
}

/// One connected account delivering into the folder.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct SourceAccount {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) username: String,
    /// "password", "google" or "microsoft".
    pub(crate) auth: String,
    pub(crate) host: String,
    pub(crate) unread: u32,
}

/// Query parameters for `GET /api/folders/:folder/years`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct FolderYearsQuery {
    /// Minutes east of UTC at New Year in the user's time zone; 0 when left out.
    #[serde(default)]
    pub(crate) tz_offset: Option<i32>,
}

/// Response for `GET /api/folders/:folder/years`: the years the folder's
/// cached messages are dated in, newest first.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct FolderYearsResponse {
    pub(crate) years: Vec<crate::db::messages::YearCount>,
    /// Messages of the folder in Rave's cache (the sum of the years' counts).
    pub(crate) cached_count: u32,
    /// Messages in the folder on the server at the last check.
    pub(crate) total_count: u32,
    /// False while the cache does not hold every message of the folder yet:
    /// the counts are what is cached so far and the sync worker is filling in
    /// the rest (the client shows that it is still syncing).
    pub(crate) complete: bool,
}

fn default_true() -> bool {
    true
}

/// Request body for `PATCH /api/messages/:folder/:uid/flags`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct UpdateFlagsRequest {
    pub(crate) flags: Vec<String>,
    pub(crate) add: bool,
}

/// Request body for `POST /api/messages/move`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct MoveMessageRequest {
    pub(crate) from_folder: FolderId,
    pub(crate) to_folder: FolderId,
    pub(crate) uid: u32,
}

/// Request body for `PATCH /api/messages/:folder/flags/bulk`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct BulkUpdateFlagsRequest {
    pub(crate) uids: Vec<u32>,
    pub(crate) flags: Vec<String>,
    pub(crate) add: bool,
}

/// Request body for `POST /api/messages/move/bulk`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct BulkMoveMessagesRequest {
    pub(crate) from_folder: FolderId,
    pub(crate) to_folder: FolderId,
    pub(crate) uids: Vec<u32>,
}

/// Request body for `POST /api/messages/:folder/delete/bulk`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct BulkDeleteMessagesRequest {
    pub(crate) uids: Vec<u32>,
}

/// Request body for `POST /api/messages/:folder/conversations`.
#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ConversationUidsRequest {
    /// The rows' messages (each the newest of its conversation in the list).
    pub(crate) uids: Vec<u32>,
    /// The list's query string, as `GET /api/folders/{folder}/messages`
    /// takes it (`year=2024&unread=1`); empty for the whole folder. A row
    /// stands for the messages of its conversation that the list shows.
    #[serde(default)]
    pub(crate) list: String,
}

/// Response for `POST /api/messages/:folder/conversations`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ConversationUidsResponse {
    /// Every message of the rows' conversations in the folder (as the list
    /// counts them), oldest first; the rows' own messages always included.
    pub(crate) uids: Vec<u32>,
    /// Requested UIDs no longer in the folder.
    pub(crate) missing: Vec<u32>,
}

/// Response for `PATCH /api/messages/:folder/flags/bulk`,
/// `POST /api/messages/move/bulk`, and `POST /api/messages/:folder/delete/bulk`.
///
/// A 200 here means the request was processed, not that every UID matched a
/// message. IMAP UID commands silently skip UIDs that don't exist in the
/// mailbox rather than erroring, and our local cache mirrors that: any
/// requested UID with no matching row (already deleted elsewhere, stale
/// client state, a bad ID) is reported back here instead of being ignored.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct BulkMessageOpResponse {
    /// UIDs from the request that did not correspond to a cached message in
    /// the folder, and for a move also those the mail server said it did not
    /// move (UIDPLUS `COPYUID`; their stale cache rows are dropped). Empty
    /// when every UID was found.
    pub(crate) failed_uids: Vec<u32>,
    /// A move by the user: the filter to suggest for it (#89), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) filter_suggestion: Option<crate::filter_suggest::FilterSuggestion>,
    /// A move: each moved message's UID in the folder it went to, when the
    /// mail server says (UIDPLUS `COPYUID`), so the web app can offer Undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) moved: Option<Vec<MovedUid>>,
}

/// A message moved by a bulk move: its UID before and in the folder it went to.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct MovedUid {
    pub(crate) uid: u32,
    pub(crate) new_uid: u32,
}

/// Response envelope for `GET /api/folders/:folder/messages`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ListMessagesResponse {
    pub(crate) messages: Vec<MessageSummary>,
    pub(crate) total_count: u32,
    pub(crate) page: u32,
    pub(crate) per_page: u32,
    pub(crate) syncing: bool,
    /// The folder's unread count as the folder list shows it, read with
    /// this page: a list that came with mail the folder list has not heard
    /// of (e.g. synced while opening the folder) brings its count along.
    pub(crate) folder_unread: u32,
}

/// A message summary in the list response. Represents the latest message in a
/// thread, with per-thread aggregate counts for UI grouping.
#[derive(Serialize, Clone)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MessageSummary {
    pub uid: u32,
    /// Opaque token of the message's folder. Pass back verbatim in requests
    /// touching this message (flags, delete, tags, attachments); it is good
    /// for the whole session, so a row kept from an earlier response may keep
    /// its older one. Never compare it or use it as a key - a fresh value is
    /// minted on every response, even for two messages in the same folder.
    pub folder_id: FolderId,
    /// Plaintext, stable folder name. Use for display, comparisons, and
    /// cache keys - never send this back to the server as a path/body value.
    pub folder_name: String,
    /// The conversation the row stands for (opaque): every row of one
    /// conversation in a folder has the same, also when the row's own
    /// message changes (a reply came in, the newest went), so the client
    /// keeps a selected conversation selected. Not in tag lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub thread_key: Option<String>,
    pub subject: String,
    pub from_address: String,
    pub from_name: String,
    pub to_addresses: String,
    pub date: String,
    pub flags: String,
    pub size: u32,
    pub has_attachments: bool,
    pub snippet: String,
    pub reaction: Option<String>,
    pub tags: Vec<crate::db::tags::MessageTag>,
    /// Total number of messages in this thread within the folder.
    pub thread_count: u32,
    /// Number of unread messages in this thread.
    pub unread_count: u32,
    /// The connected account the message belongs to (its name as
    /// `X-Rave-Fetched-From` carries it, `fetch::source`): the account it was
    /// addressed to, the one that fetched it first when it is among them,
    /// else the fetching account (in a folder of one account's own, that
    /// account). `None`: your own address's mail, not known yet, or in a
    /// folder other than the inbox and those accounts deliver into (only
    /// their sources are kept current).
    pub fetched_from: Option<String>,
}

/// An email address entry for the detail response.
#[derive(Serialize, Deserialize, Clone)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct AddressEntry {
    pub(crate) name: Option<String>,
    pub(crate) address: String,
}

/// Parse a JSON-encoded address list string (e.g. from the SQLite cache) into
/// a `Vec<AddressEntry>`. Returns an empty vec on parse failure.
pub(crate) fn parse_address_list(json_str: &str) -> Vec<AddressEntry> {
    serde_json::from_str(json_str).unwrap_or_default()
}

/// Split a comma-separated flags string into a `Vec<String>`.
pub(crate) fn parse_flags(flags_csv: &str) -> Vec<String> {
    if flags_csv.is_empty() {
        return vec![];
    }
    flags_csv
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Response for `GET /api/messages/:folder/:uid`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct MessageDetailResponse {
    pub(crate) uid: u32,
    /// Opaque folder token - see `MessageSummary::folder_id`.
    pub(crate) folder_id: FolderId,
    /// Plaintext, stable folder name - see `MessageSummary::folder_name`.
    pub(crate) folder_name: String,
    pub(crate) subject: String,
    pub(crate) from_address: String,
    pub(crate) from_name: String,
    pub(crate) to_addresses: Vec<AddressEntry>,
    pub(crate) cc_addresses: Vec<AddressEntry>,
    /// When it was sent: its Date header (ISO 8601), or the list's date when
    /// it has none.
    pub(crate) date: String,
    /// When it arrived (ISO 8601, UTC), the time the list shows and sorts it
    /// by, when that is more than half an hour from `date` (#163).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) received: Option<String>,
    pub(crate) flags: Vec<String>,
    pub(crate) has_attachments: bool,
    pub(crate) html: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) raw_headers: String,
    /// Mailing-list unsubscribe options from `List-Unsubscribe`; `None` when
    /// the message has none or is in Junk/Trash.
    pub(crate) unsubscribe: Option<crate::unsubscribe::UnsubscribeInfo>,
    pub(crate) attachments: Vec<AttachmentMeta>,
    pub(crate) thread: Vec<ThreadMessage>,
    pub(crate) email_theme: Option<EmailTheme>,
    pub(crate) pgp_status: Option<PgpMessageStatus>,
    /// Whether the reader shows the remote images by itself or waits for
    /// "Show images" (Settings → Reading → Remote images, see
    /// `crate::remote_images`). Always set; optional for older clients' types.
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) remote_images: Option<crate::remote_images::RemoteImages>,
    /// See `MessageSummary::fetched_from`.
    pub(crate) fetched_from: Option<String>,
    /// DKIM/SPF/DMARC as a trusted server found them, and warnings about the
    /// sender (`crate::sender_trust`); `None` for the user's own mail.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) sender_trust: Option<crate::sender_trust::SenderTrust>,
    /// S/MIME: the signature as checked now, or that the message is
    /// encrypted (`crate::smime`); `None` for other mail.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) smime_status: Option<rave_smime::SmimeStatus>,
    /// How many bookings (flights, hotel stays, tickets...) were found in
    /// the mail (`crate::bookings`; `GET .../bookings` lists them); `None`
    /// for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) bookings: Option<u32>,
    /// The hosts of the message's links that are international or look like
    /// a brand (`super::link_hosts`); left out when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) link_hosts: Option<Vec<super::link_hosts::LinkHost>>,
    /// The tracking images the image proxy removed from `html`; left out
    /// when there are none or the proxy is off (it then looks for none).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) blocked_trackers: Option<Vec<crate::image_proxy::BlockedTracker>>,
}

/// Response for `GET /api/messages/:folder/:uid/thread`: the message's
/// conversation across folders, oldest first (the reading pane's `thread`),
/// without the body. Reading it changes nothing: no flag, no body fetch.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ThreadResponse {
    pub(crate) thread: Vec<ThreadMessage>,
}

/// A message summary within a thread.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct ThreadMessage {
    pub(crate) uid: u32,
    /// Opaque folder token - see `MessageSummary::folder_id`.
    pub(crate) folder_id: FolderId,
    /// Plaintext, stable folder name - see `MessageSummary::folder_name`.
    pub(crate) folder_name: String,
    pub(crate) message_id: Option<String>,
    pub(crate) in_reply_to: Option<String>,
    pub(crate) subject: String,
    pub(crate) from_address: String,
    pub(crate) from_name: String,
    pub(crate) to_addresses: String,
    pub(crate) cc_addresses: String,
    pub(crate) date: String,
    pub(crate) flags: String,
    pub(crate) size: u32,
    pub(crate) has_attachments: bool,
    pub(crate) snippet: String,
}

/// Attachment metadata (without the binary data).
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub(crate) struct AttachmentMeta {
    pub(crate) id: String,
    pub(crate) filename: Option<String>,
    pub(crate) content_type: String,
    pub(crate) size: usize,
    pub(crate) content_id: Option<String>,
    /// Shown in the body (an image its HTML refers to by `cid:`), so not listed
    /// as an attachment.
    #[serde(default)]
    pub(crate) inline: bool,
    /// Why the attachment may be dangerous (`attachment_risk`): empty when
    /// nothing was found. `None` only in a list cached before it was
    /// checked; the message's response fills it in from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub(crate) risk: Option<Vec<super::attachment_risk::AttachmentRisk>>,
}

impl AttachmentMeta {
    /// Checks a list cached before attachments were (`risk` missing) by
    /// their names, and adds to a stored check what the name rules find
    /// now (kinds added since it was cached).
    pub(crate) fn fill_risk(&mut self) {
        self.risk = Some(match self.risk.take() {
            None => super::attachment_risk::assess(self.filename.as_deref(), &self.content_type, None),
            Some(stored) => super::attachment_risk::with_name_risks(self.filename.as_deref(), stored),
        });
    }
}
