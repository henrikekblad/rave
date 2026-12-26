//! A chat message (or the file it carries) as the chat search index holds
//! it ([`ChatDoc`]) and a redaction to apply to it ([`Removal`]): what
//! `index` writes and the server's `search::chat` stores.

/// Most body text indexed per message (as the chat timeline caps it).
pub const MAX_BODY: usize = 64 * 1024;

/// A chat message (or the file it carries) as indexed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatDoc {
    /// `main` or `external`.
    pub account: String,
    pub room: String,
    pub room_name: String,
    /// `whatsapp`, `signal`, ..., `matrix`; empty for an internal plain room.
    pub network: String,
    /// The message's event ID (for an edit: the edited message's).
    pub event_id: String,
    pub sender: String,
    pub sender_name: String,
    pub own: bool,
    /// When the message was sent (ms).
    pub ts: i64,
    pub msgtype: String,
    /// Plain text (of the formatted body when there is one).
    pub body: String,
    pub filename: String,
    /// Text read from the file; `None`: keep what is indexed.
    /// Read back from the index: its stored first part only.
    pub file_text: Option<String>,
    /// The file's text is longer than what is stored (the index's
    /// `FILE_HEAD_BYTES`).
    pub file_cut: bool,
    /// When the text was written: `ts` for the message, the edit's time
    /// for an edit.
    pub content_ts: i64,
    /// From an edit: `ts` and the sender are the edit's until the message
    /// itself is seen.
    pub is_edit: bool,
    /// The edit event whose text `body` is (empty: the message's own).
    pub edit_id: String,
    /// The message's own text (to come back when its edit is redacted);
    /// empty while only an edit is known.
    pub orig_body: String,
    /// A file message's content as JSON (`msgtype`, `body`, `filename`,
    /// `url`/`file`, `info`; see `index::media_content`), for Files' *Chat
    /// files*; empty for text. An edit that turns a placeholder into the
    /// file brings the file's.
    pub media: String,
}

/// A redaction: delete `event_id` (or bring back the text an edit with this
/// ID replaced), if it is in `room`.
#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    pub account: String,
    pub room: String,
    pub event_id: String,
}

impl ChatDoc {
    /// Its key in the index.
    pub fn key(&self) -> String {
        doc_key(&self.account, &self.event_id)
    }
}

/// The index key of a message of one account.
pub fn doc_key(account: &str, event_id: &str) -> String {
    format!("{account}|{event_id}")
}
