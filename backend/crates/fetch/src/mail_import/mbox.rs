//! mbox files (RFC 4155), read as a stream: Google Takeout's `.mbox`,
//! Thunderbird's folder files, Apple Mail's `Inbox.mbox/mbox`, mutt's.
//!
//! - A message starts at a line that begins with `From ` and holds a clock
//!   time (`12:08:34`), as the separator lines of every mbox writer do, so
//!   an unescaped `From here on` in a body does not split it; the empty
//!   line that ended the message before it is not part of it. Bytes before
//!   the first separator are a message too (a lone `.eml`).
//! - `>From ` lines lose one `>` (the `mboxrd` rule; it also reads `mboxo`
//!   files, whose writers escape only `From `).
//! - Line ends become CRLF (IMAP APPEND wants them).
//! - Lines are read at most [`MAX_LINE`] bytes at a time, and a message at
//!   most `max` bytes: what is larger is reported with its size and without
//!   its bytes, so a file without line breaks or a giant message never
//!   takes more memory than that.
//! - Where each message starts is counted in bytes from the start of the
//!   stream: a stopped import resumes at the separator of the next one.
//!
//! What a message's mbox headers say (Takeout's `X-Gmail-Labels`, the read
//! state of Thunderbird, mutt and Apple Mail) is read by [`Marks::of`].

use std::io::{self, BufRead};

use craft_mime::{split_headers, Headers, Limits};

/// Longest piece of a line read at once.
pub const MAX_LINE: usize = 64 * 1024;

/// One message cut out of the stream.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawMessage {
    /// Where its separator line starts (bytes from the start of the stream).
    pub start: u64,
    /// Where the next message's separator starts (or the end).
    pub next: u64,
    /// Its separator line, without the line end (empty for bytes before the first).
    pub from_line: Vec<u8>,
    /// The message with CRLF line ends; only its header when `too_large`
    /// or `headers_only`.
    pub raw: Vec<u8>,
    /// Its size with CRLF line ends.
    pub size: u64,
    /// Larger than the reader's `max`: `raw` has its header only.
    pub too_large: bool,
}

/// Reads one message after another from an mbox stream.
pub struct MboxReader<R> {
    r: R,
    /// Bytes read from the stream (from where reading started, `base`).
    pos: u64,
    /// A separator already read: it starts the next message.
    sep: Option<(u64, Vec<u8>)>,
    max: usize,
    /// Keep only each message's header (counting, the dry run).
    headers_only: bool,
    done: bool,
}

/// Whether `line` (without its line end) holds a clock time `hh:mm`.
fn has_time(line: &[u8]) -> bool {
    line.windows(5).any(|w| w[0].is_ascii_digit() && w[1].is_ascii_digit() && w[2] == b':' && w[3].is_ascii_digit() && w[4].is_ascii_digit())
}

/// The end of the header block in `raw` (CRLF lines): where the body starts.
fn header_end(raw: &[u8]) -> Option<usize> {
    if raw.starts_with(b"\r\n") {
        return Some(2);
    }
    raw.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

impl<R: BufRead> MboxReader<R> {
    /// A reader of `r`, whose first byte is byte `base` of the stream (a
    /// resumed import starts at a separator). Messages over `max` bytes are
    /// reported as too large.
    pub fn new(r: R, base: u64, max: usize, headers_only: bool) -> Self {
        MboxReader { r, pos: base, sep: None, max, headers_only, done: false }
    }

    /// Read up to [`MAX_LINE`] bytes of a line into `buf` (cleared first):
    /// `(bytes, whole)`, `whole` when the line end was reached (or the stream
    /// ended); `(0, _)` at the end.
    fn piece(&mut self, buf: &mut Vec<u8>) -> io::Result<(usize, bool)> {
        buf.clear();
        loop {
            let avail = match self.r.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if avail.is_empty() {
                return Ok((buf.len(), true));
            }
            let room = MAX_LINE - buf.len();
            let (take, whole) = match avail.iter().take(room).position(|b| *b == b'\n') {
                Some(i) => (i + 1, true),
                None => (avail.len().min(room), false),
            };
            buf.extend_from_slice(&avail[..take]);
            self.r.consume(take);
            self.pos += take as u64;
            if whole || buf.len() >= MAX_LINE {
                return Ok((buf.len(), whole));
            }
        }
    }

    /// The next message, or `None` at the end of the stream.
    pub fn next_message(&mut self) -> io::Result<Option<RawMessage>> {
        if self.done {
            return Ok(None);
        }
        let mut msg = RawMessage { start: self.pos, ..RawMessage::default() };
        if let Some((at, line)) = self.sep.take() {
            msg.start = at;
            msg.from_line = line;
        }
        let mut buf = Vec::with_capacity(256);
        // A line read in pieces: the rest of it is never a separator.
        let mut mid_line = false;
        // The empty line last read, not yet kept: it ends the message when a
        // separator follows.
        let mut held_blank = false;
        let mut in_header = true;
        loop {
            let line_at = self.pos;
            let (n, whole) = self.piece(&mut buf)?;
            if n == 0 {
                self.done = true;
                break;
            }
            let line_start = !mid_line;
            mid_line = !whole;
            let content = if whole { buf.strip_suffix(b"\n").map(|l| l.strip_suffix(b"\r").unwrap_or(l)).unwrap_or(&buf) } else { &buf[..] };
            let separator = line_start && whole && content.starts_with(b"From ") && has_time(content);
            if separator {
                if msg.from_line.is_empty() && !msg.too_large && msg.raw.iter().all(u8::is_ascii_whitespace) {
                    // Only white space before it: the separator of this message.
                    msg = RawMessage { start: line_at, from_line: content.to_vec(), ..RawMessage::default() };
                    (held_blank, in_header) = (false, true);
                    continue;
                }
                self.sep = Some((line_at, content.to_vec()));
                msg.next = line_at;
                return Ok(Some(msg));
            }
            if held_blank {
                self.keep(&mut msg, b"\r\n", &mut in_header);
                held_blank = false;
            }
            if line_start && whole && content.is_empty() {
                held_blank = true;
                continue;
            }
            // `>From ` (any number of `>`) loses one `>`.
            let unescape = line_start && content.starts_with(b">") && content.iter().skip_while(|b| **b == b'>').take(5).eq(b"From ".iter());
            let text = if unescape { content[1..].to_vec() } else { content.to_vec() };
            self.keep(&mut msg, &text, &mut in_header);
            if whole {
                self.keep(&mut msg, b"\r\n", &mut in_header);
            }
        }
        msg.next = self.pos;
        if msg.from_line.is_empty() && !msg.too_large && msg.raw.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        Ok(Some(msg))
    }

    /// Add bytes to the message, up to `max` (then only its header is kept).
    fn keep(&self, msg: &mut RawMessage, bytes: &[u8], in_header: &mut bool) {
        msg.size += bytes.len() as u64;
        if msg.size > self.max as u64 && !msg.too_large {
            msg.too_large = true;
            if let Some(end) = header_end(&msg.raw) {
                msg.raw.truncate(end);
            }
            *in_header = header_end(&msg.raw).is_none() && msg.raw.len() < MAX_LINE * 4;
        }
        if msg.too_large || self.headers_only {
            if *in_header {
                msg.raw.extend_from_slice(bytes);
                if header_end(&msg.raw).is_some() || msg.raw.len() >= MAX_LINE * 4 {
                    *in_header = false;
                }
            }
            return;
        }
        msg.raw.extend_from_slice(bytes);
    }
}

/// The time on an mbox separator line (`From sender Tue Jul  1 08:52:37
/// 2003`, Takeout's `From 1786… Wed Mar 01 12:00:00 +0000 2023`): the
/// arrival time where the writer kept it.
pub fn separator_time(line: &[u8]) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let text = std::str::from_utf8(line).ok()?;
    let rest = text.strip_prefix("From ")?.trim_start();
    // Past the sender (one word; `MAILER-DAEMON`, an address, Gmail's id).
    let date = rest.split_once(char::is_whitespace)?.1.trim();
    let squeezed: String = date.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Ok(d) = chrono::DateTime::parse_from_str(&squeezed, "%a %b %d %H:%M:%S %z %Y") {
        return Some(d);
    }
    let utc = chrono::FixedOffset::east_opt(0)?;
    chrono::NaiveDateTime::parse_from_str(&squeezed, "%a %b %d %H:%M:%S %Y")
        .ok()
        .and_then(|n| n.and_local_timezone(utc).single())
}

/// A `Date:` header as a time with its zone.
pub fn header_time(value: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let d = craft_mime::parse_date(value)?;
    let offset = chrono::FixedOffset::east_opt(d.offset_minutes.clamp(-24 * 60 + 1, 24 * 60 - 1) * 60)?;
    chrono::NaiveDate::from_ymd_opt(d.year, u32::from(d.month), u32::from(d.day))?
        .and_hms_opt(u32::from(d.hour), u32::from(d.minute), u32::from(d.second))?
        .and_local_timezone(offset)
        .single()
}

/// The header of a message (CRLF or LF).
pub fn headers(raw: &[u8]) -> Headers {
    split_headers(raw, true, &Limits::default()).0
}

/// Why a message of a file is not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    /// A draft (Gmail's `Draft` label, Outlook's unsent items).
    Draft,
    /// In Gmail's Spam or Trash.
    SpamTrash,
    /// A Google Chat / Hangouts conversation (Takeout's `Chat` label).
    Chat,
    /// Deleted but not yet compacted away (Thunderbird's expunged flag, mutt's `D`).
    Deleted,
    /// Not mail: a contact, an appointment, a task, a note (Outlook).
    NotMail,
}

/// What an mbox message's own headers say about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Marks {
    /// `\Seen`, `\Flagged`, `\Answered`.
    pub flags: Vec<&'static str>,
    /// Keywords (Thunderbird's tags, `X-Keywords`), as IMAP keywords.
    pub keywords: Vec<String>,
    /// Takeout's labels, in the form Gmail's IMAP gives them (for
    /// `gmail::map_message`); `None` without an `X-Gmail-Labels` header.
    pub gmail: Option<Vec<String>>,
    /// Gmail's inbox categories (tag names, `gmail::CATEGORIES`).
    pub categories: Vec<&'static str>,
    pub skip: Option<Skip>,
}

/// Keywords carried over per message.
const MAX_KEYWORDS: usize = 20;

/// Takeout's labels: comma-separated, a label with a comma or a quote in
/// double quotes; non-ASCII ones as encoded-words.
pub fn split_labels(value: &str) -> Vec<String> {
    let value = craft_mime::decode_words(value);
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in value.chars() {
        match c {
            _ if escaped => {
                cur.push(c);
                escaped = false;
            }
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            c if c.is_control() => {}
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

impl Marks {
    pub fn of(h: &Headers) -> Marks {
        let mut m = Marks::default();
        let mut seen = false;
        let mut flagged = false;
        let mut answered = false;
        if let Some(v) = h.get("X-Gmail-Labels") {
            let mut raw: Vec<String> = Vec::new();
            let mut unread = false;
            for label in split_labels(v) {
                let lower = label.to_lowercase();
                match lower.as_str() {
                    "inbox" => raw.push("\\Inbox".into()),
                    "sent" => raw.push("\\Sent".into()),
                    "draft" | "drafts" => raw.push("\\Draft".into()),
                    "starred" => raw.push("\\Starred".into()),
                    "important" => raw.push("\\Important".into()),
                    "spam" | "trash" => m.skip = m.skip.or(Some(Skip::SpamTrash)),
                    "chat" | "chats" => m.skip = m.skip.or(Some(Skip::Chat)),
                    "unread" => unread = true,
                    "opened" | "archived" => {}
                    _ => {
                        if let Some(cat) = lower.strip_prefix("category ") {
                            if let Some((_, name)) = super::super::gmail::CATEGORIES.iter().find(|(word, _)| *word == cat) {
                                m.categories.push(name);
                            }
                        } else {
                            // Takeout's labels are plain text: in IMAP's form for the mapping.
                            raw.push(crate::imap_utf7::encode(&label));
                        }
                    }
                }
            }
            seen = !unread;
            m.gmail = Some(raw);
        }
        if let Some(v) = h.get("X-Mozilla-Status").and_then(|v| u32::from_str_radix(v.trim(), 16).ok()) {
            seen |= v & 0x0001 != 0;
            answered |= v & 0x0002 != 0;
            flagged |= v & 0x0004 != 0;
            if v & 0x0008 != 0 {
                m.skip = m.skip.or(Some(Skip::Deleted));
            }
            if v & 0x1000 != 0 {
                m.keywords.push("$Forwarded".into());
            }
        }
        if let Some(v) = h.get("Status") {
            seen |= v.contains('R');
        }
        if let Some(v) = h.get("X-Status") {
            answered |= v.contains('A');
            flagged |= v.contains('F');
            if v.contains('D') {
                m.skip = m.skip.or(Some(Skip::Deleted));
            }
        }
        for name in ["X-Mozilla-Keys", "X-Keywords", "Keywords"] {
            for v in h.all(name) {
                for k in v.split([' ', ',', '\t']).map(str::trim).filter(|k| !k.is_empty()) {
                    if crate::tag_keywords::is_tag_keyword(k) && k.len() <= 50 && !m.keywords.iter().any(|o| o.eq_ignore_ascii_case(k)) && m.keywords.len() < MAX_KEYWORDS {
                        m.keywords.push(k.to_string());
                    }
                }
            }
        }
        for (on, flag) in [(seen, "\\Seen"), (flagged, "\\Flagged"), (answered, "\\Answered")] {
            if on {
                m.flags.push(flag);
            }
        }
        m
    }
}
