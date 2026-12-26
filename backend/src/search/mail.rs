//! Searching mail as the search box does: the query syntax (`from:`,
//! `in:`, `is:unread`, ...), Rave's cache and index, and the IMAP server's
//! own full-text search. Here for every caller: the web (`routes::search`,
//! `routes::search_all`), bulk jobs and AI agents (`crate::mcp`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::app::AppServices;
use crate::search::engine::{SearchEngine, SearchQuery};
use crate::search::highlight::{Highlighter, Target};
use crate::db::DbResult;

// ---------------------------------------------------------------------------
// Search query parser
// ---------------------------------------------------------------------------

/// Intermediate result of parsing structured operators out of a query string.
#[derive(Default)]
struct ParsedQuery {
    text: String,
    subject_only: Option<String>,
    folder: Option<String>,
    from: Option<String>,
    to: Option<String>,
    date_from: Option<i64>,
    date_to: Option<i64>,
    has_attachment: Option<bool>,
    /// `filename:` - words in an attachment's name (Rave's index only).
    filename: Option<String>,
    /// `has:invite` (also `has:meeting`, `is:invite`): meeting invitations;
    /// `Some(false)` for `-has:invite`.
    has_invite: Option<bool>,
    is_read: Option<bool>,
    is_flagged: Option<bool>,
    /// `tag:name` - tag names the message must have.
    tags: Vec<String>,
    /// `-tag:name`
    not_tags: Vec<String>,
    /// `cc:` - Cc addresses the message must have (each).
    cc: Vec<String>,
    /// `-from:`, `-to:`, `-cc:`, `-subject:`, `-in:`/`-folder:`
    not_from: Vec<String>,
    not_to: Vec<String>,
    not_cc: Vec<String>,
    not_subject: Vec<String>,
    not_folders: Vec<String>,
    /// `label:` and `in:` words that may name a system label or a folder by
    /// its role (`label:unread`, `in:sent`), settled with the user's tags and
    /// folders by [`resolve_roles`].
    roles: Vec<RoleWord>,
    /// `in:all-sent`, `in:all-drafts`, `in:all-archive` (negated or not):
    /// settled to the folders they gather by [`resolve_roles`].
    combined: Vec<(Combined, bool)>,
    /// Only these folders (a combined view's), when set.
    in_folders: Option<Vec<String>>,
}

/// A combined view: one kind of folder gathered from the user's own mailbox
/// and every shared mailbox they are in, with the folders under each
/// (`Sent/2019`), newest first. `in:all-sent`, `in:all-drafts` and
/// `in:all-archive`; the web app lists them next to the inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Combined {
    Sent,
    Drafts,
    Archive,
}

impl Combined {
    /// The kind an `in:` value names (`all-sent`, any case), if any.
    fn from_word(lower: &str) -> Option<Self> {
        match lower {
            "all-sent" => Some(Self::Sent),
            "all-drafts" => Some(Self::Drafts),
            "all-archive" => Some(Self::Archive),
            _ => None,
        }
    }

    /// The same kind of folder in a shared mailbox.
    fn shared_kind(self) -> crate::shared_mailbox::Kind {
        match self {
            Self::Sent => crate::shared_mailbox::Kind::Sent,
            Self::Drafts => crate::shared_mailbox::Kind::Drafts,
            Self::Archive => crate::shared_mailbox::Kind::Archive,
        }
    }
}

/// The folders a combined view gathers, by name: the user's own folder of
/// that kind (Sent and Drafts by their special use or a common name, as
/// `in:sent`; the archive as Archive does it), each shared mailbox's (in the
/// user's folder list, so only those they are a member of), and every folder
/// under one of those. Only folders that exist and can hold mail.
pub(crate) fn combined_folders(conn: &rusqlite::Connection, folders: &[db::folders::CachedFolder], kind: Combined) -> DbResult<Vec<String>> {
    let own: Vec<db::folders::CachedFolder> = folders.iter().filter(|f| !crate::shared_mailbox::is_shared(&f.name)).cloned().collect();
    let own_base = match kind {
        Combined::Sent => Some(db::folders::special_folder(conn, db::folders::SpecialFolder::Sent)?),
        Combined::Drafts => Some(db::folders::special_folder(conn, db::folders::SpecialFolder::Drafts)?),
        Combined::Archive => crate::tag_jobs::find_archive(&own),
    };
    let shared_kind = kind.shared_kind();
    let bases: Vec<&db::folders::CachedFolder> = folders
        .iter()
        .filter(|f| {
            if Some(&f.name) == own_base.as_ref() {
                return !crate::shared_mailbox::is_shared(&f.name);
            }
            crate::shared_mailbox::root_of(&f.name).is_some_and(|root| root.kind_of(&f.name) == Some(shared_kind))
        })
        .collect();
    let mut out: Vec<String> = Vec::new();
    for base in bases {
        let under = format!("{}{}", base.name, base.delimiter.as_deref().unwrap_or("/"));
        for f in folders.iter().filter(|f| f.name == base.name || f.name.starts_with(&under)) {
            if !f.flags.contains("\\Noselect") && !out.contains(&f.name) {
                out.push(f.name.clone());
            }
        }
    }
    Ok(out)
}

/// A `label:` or `in:` value that may stand for a system label (see
/// [`ParsedQuery::roles`]).
struct RoleWord {
    value: String,
    negated: bool,
    /// `label:` (else `in:`).
    label: bool,
}

/// Gmail's system labels Rave has as a flag (`label:unread` is `is:unread`);
/// the folders among them are [`db::folders::SpecialFolder`]s. Gmail's
/// categories (`label:social`, ...) stay tags.
const FLAG_LABELS: &[&str] = &["unread", "read", "starred", "flagged"];

fn is_system_label(lower: &str) -> bool {
    FLAG_LABELS.contains(&lower) || db::folders::SpecialFolder::from_name(lower).is_some()
}

/// Parse a search query string extracting structured operators like `from:`,
/// `to:`, `cc:`, `subject:`, `in:`/`folder:`, `date:`, `after:`, `before:`,
/// `has:attachment`, `filename:`, `is:` and `tag:` (or `label:`, which also
/// takes Gmail's system labels: [`resolve_roles`]). `in:all` searches every
/// folder (as no `in:` does); `folder:All` is a folder named All. Remaining text becomes the free-text
/// query.
///
/// Supports quoted values: `from:"John Doe"`, `tag:"to do"`. A leading `-`
/// negates an operator: `-from:newsletter@`, `-tag:work`, `-is:read`,
/// `-has:attachment`, `-in:Archive`; `-after:` and `-before:` swap. Other
/// negated operators stay plain text.
fn parse_search_query(input: &str) -> ParsedQuery {
    let mut p = ParsedQuery::default();
    let mut text_parts: Vec<String> = Vec::new();

    for token in tokenize_query(input) {
        let (negated, bare) = match token.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, token.as_str()),
        };
        let Some((operator, value)) = split_operator(bare) else {
            text_parts.push(requote(&token));
            continue;
        };
        let op = operator.to_lowercase();
        let lower = value.to_lowercase();
        let handled = match (op.as_str(), negated) {
            ("from", false) => { p.from = Some(value); true }
            ("from", true) => { p.not_from.push(value); true }
            ("to", false) => { p.to = Some(value); true }
            ("to", true) => { p.not_to.push(value); true }
            ("cc", false) => { p.cc.push(value); true }
            ("cc", true) => { p.not_cc.push(value); true }
            ("subject", false) => { p.subject_only = Some(value); true }
            ("subject", true) => { p.not_subject.push(value); true }
            ("filename", false) => { p.filename = Some(value); true }
            // `in:all`: every folder (but the trash and spam, as any search),
            // Gmail's All Mail. A folder named All is still `folder:All`.
            ("in", false) if lower == "all" => true,
            // `in:all-sent`: every Sent folder (own and shared mailboxes').
            ("in", n) if Combined::from_word(&lower).is_some() => {
                p.combined.extend(Combined::from_word(&lower).map(|kind| (kind, n)));
                true
            }
            // `in:sent`: the Sent folder, whatever its name (unless a folder
            // is called exactly that): settled by `resolve_roles`.
            ("in", n) if db::folders::SpecialFolder::from_name(&lower).is_some() => {
                p.roles.push(RoleWord { value, negated: n, label: false });
                true
            }
            ("in" | "folder", false) => { p.folder = Some(value); true }
            ("in" | "folder", true) => { p.not_folders.push(value); true }
            // `label:` as in Gmail: Rave's labels are its tags, and Gmail's
            // system labels (`label:inbox`, `label:unread`) are folders and
            // flags, unless a tag has that name (`resolve_roles`).
            ("label", n) if is_system_label(&lower) => {
                p.roles.push(RoleWord { value, negated: n, label: true });
                true
            }
            ("tag" | "label", false) => { p.tags.push(value); true }
            ("tag" | "label", true) => { p.not_tags.push(value); true }
            ("date", false) => {
                if let Some((start, end)) = parse_date_range(&value) {
                    p.date_from = Some(start);
                    p.date_to = Some(end);
                }
                true
            }
            // `-after:X` is "before X" and the other way round.
            ("after", n) | ("before", n) => {
                if let Some(epoch) = parse_date_start(&value) {
                    if (op == "after") != n {
                        p.date_from = Some(epoch);
                    } else {
                        p.date_to = Some(epoch);
                    }
                }
                true
            }
            ("has", n) if lower == "attachment" => { p.has_attachment = Some(!n); true }
            ("has", n) if matches!(lower.as_str(), "invite" | "invitation" | "meeting") => {
                p.has_invite = Some(!n);
                true
            }
            ("is", n) => match lower.as_str() {
                "read" => { p.is_read = Some(!n); true }
                "unread" => { p.is_read = Some(n); true }
                "flagged" | "starred" => { p.is_flagged = Some(!n); true }
                "invite" | "invitation" | "meeting" => { p.has_invite = Some(!n); true }
                _ => false,
            },
            _ => false,
        };
        if !handled {
            // Unknown operator, treat as plain text
            text_parts.push(requote(&token));
        }
    }

    p.text = text_parts.join(" ");
    p
}

/// Settle the words that may name a system label or a role folder
/// ([`ParsedQuery::roles`]): `label:x` is the tag named x (any case) when
/// the user has one, else the flag (`is:unread`) or the folder with that role
/// (`in:inbox`); `in:x` is the folder named exactly x when there is one, else
/// the folder with that role. Reads the tags and folders only when needed.
fn resolve_roles(conn: &rusqlite::Connection, p: &mut ParsedQuery) -> DbResult<()> {
    let combined = std::mem::take(&mut p.combined);
    if !combined.is_empty() {
        let folders = db::folders::get_all_folders(conn)?;
        for (kind, negated) in combined {
            let names = combined_folders(conn, &folders, kind)?;
            if negated {
                p.not_folders.extend(names);
            } else {
                // Two of them: the folders in both.
                p.in_folders = Some(match p.in_folders.take() {
                    Some(before) => before.into_iter().filter(|f| names.contains(f)).collect(),
                    None => names,
                });
            }
        }
    }
    let words = std::mem::take(&mut p.roles);
    if words.is_empty() {
        return Ok(());
    }
    let tag_names: Vec<String> = if words.iter().any(|w| w.label) {
        db::tags::all_tags(conn)?.into_iter().map(|t| t.name.to_lowercase()).collect()
    } else {
        Vec::new()
    };
    let folder_names: Vec<String> = if words.iter().any(|w| !w.label) {
        db::folders::get_all_folders(conn)?.into_iter().map(|f| f.name).collect()
    } else {
        Vec::new()
    };
    for RoleWord { value, negated, label } in words {
        let lower = value.to_lowercase();
        if label && tag_names.contains(&lower) {
            if negated { p.not_tags.push(value) } else { p.tags.push(value) }
            continue;
        }
        let folder = if !label && folder_names.contains(&value) {
            value
        } else {
            match lower.as_str() {
                "unread" => { p.is_read = Some(negated); continue }
                "read" => { p.is_read = Some(!negated); continue }
                "starred" | "flagged" => { p.is_flagged = Some(!negated); continue }
                _ => match db::folders::SpecialFolder::from_name(&lower) {
                    Some(kind) => db::folders::special_folder(conn, kind)?,
                    None => value,
                },
            }
        };
        if negated { p.not_folders.push(folder) } else { p.folder = Some(folder) }
    }
    Ok(())
}

/// [`parse_search_query`] with its system labels and role folders settled
/// ([`resolve_roles`]): the database is read only when the query has some.
async fn parse_for_user(db_pool_manager: &db::pool::DbPoolManager, user_hash: &str, query_text: &str) -> Result<ParsedQuery, AppError> {
    let mut parsed = parse_search_query(query_text);
    if parsed.roles.is_empty() && parsed.combined.is_empty() {
        return Ok(parsed);
    }
    db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        resolve_roles(conn, &mut parsed)?;
        Ok(parsed)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Search error: {e}")))
}

/// The one folder `query` searches (`in:` or `folder:`, a role word such as
/// `in:sent` settled to the user's folder), `None` when it searches more
/// (no `in:`, `in:all`) or cannot be read.
pub(crate) async fn query_folder(db_pool_manager: &db::pool::DbPoolManager, user_hash: &str, query: &str) -> Option<String> {
    parse_for_user(db_pool_manager, user_hash, query).await.ok()?.folder
}

/// A quoted phrase (a token with spaces: the quotes were taken off) quoted
/// again, so the index searches the words in a row.
fn requote(token: &str) -> String {
    if !token.contains(char::is_whitespace) {
        return token.to_string();
    }
    let (sign, rest) = match token.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", token),
    };
    format!("{sign}\"{}\"", rest.replace('"', ""))
}

/// Tokenize a query string, respecting quoted values attached to operators.
/// For example: `from:"John Doe" hello world` yields
/// `["from:John Doe", "hello", "world"]`.
pub(crate) fn tokenize_query(input: &str) -> Vec<String> {
    tokenize(input, false)
}

/// [`tokenize_query`], and a `[...]` right after a date operator's colon
/// ([`RANGE_OPERATORS`]) stays in the token whole, blanks and all (the Files
/// search's date ranges, `created:[-1 month to now]`). The brackets stay in
/// the value.
pub(crate) fn tokenize_query_brackets(input: &str) -> Vec<String> {
    tokenize(input, true)
}

/// The operators whose value may be a `[A to B]` range: after any other
/// one a `[` is an ordinary character (`name:[draft tag:bills` keeps its
/// `tag:`). Mirrored in the frontend's `search-parser.ts`.
const RANGE_OPERATORS: [&str; 4] = ["date", "created", "added", "modified"];

/// Whether `current` (a token so far) is a range operator and its colon.
fn opens_range(current: &str) -> bool {
    let Some(op) = current.strip_suffix(':') else { return false };
    let op = op.strip_prefix('-').unwrap_or(op);
    RANGE_OPERATORS.iter().any(|r| op.eq_ignore_ascii_case(r))
}

fn tokenize(input: &str, brackets: bool) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    let mut current = String::new();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            chars.next();
        } else if ch == '"' {
            // Start of a quoted section
            chars.next(); // consume opening quote
            while let Some(&qch) = chars.peek() {
                if qch == '"' {
                    chars.next(); // consume closing quote
                    break;
                }
                current.push(qch);
                chars.next();
            }
        } else if ch == '[' && brackets && opens_range(&current) {
            // Up to the closing bracket (or the end).
            for bch in chars.by_ref() {
                current.push(bch);
                if bch == ']' {
                    break;
                }
            }
        } else {
            current.push(ch);
            chars.next();
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

/// Split a token into (operator, value) if it matches `operator:value` pattern.
pub(crate) fn split_operator(token: &str) -> Option<(String, String)> {
    if let Some(colon_pos) = token.find(':') {
        let op = &token[..colon_pos];
        let val = &token[colon_pos + 1..];
        // Only treat as operator if the operator part is alphabetic and value is non-empty
        if !op.is_empty() && op.chars().all(|c| c.is_ascii_alphabetic()) && !val.is_empty() {
            return Some((op.to_string(), val.to_string()));
        }
    }
    None
}

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Epoch of Jan 1 00:00:00 UTC for the given year.
fn year_to_epoch(year: i64) -> Option<i64> {
    if year < 1970 { return None; }
    let days: i64 = (1970..year).map(|y| if is_leap_year(y) { 366 } else { 365 }).sum();
    Some(days * 86_400)
}

/// Epoch of the 1st of the given month at 00:00:00 UTC.
fn month_to_epoch(year: i64, month: i64) -> Option<i64> {
    if !(1..=12).contains(&month) { return None; }
    let year_start = year_to_epoch(year)?;
    let days_per_month: [i64; 12] = [31, 28 + i64::from(is_leap_year(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let offset: i64 = days_per_month.iter().take((month - 1) as usize).sum();
    Some(year_start + offset * 86_400)
}

/// Epoch of the given day at 00:00:00 UTC.
fn day_to_epoch(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=31).contains(&day) { return None; }
    Some(month_to_epoch(year, month)? + (day - 1) * 86_400)
}

/// Parse a date expression into a (start, end) epoch range for the `date:` operator.
/// Supports: YYYY, YYYY-MM, YYYY-MM-DD, MM/DD/YYYY, MM/YYYY, today, yesterday,
/// last-week, last-month.
pub(crate) fn parse_date_range(date_str: &str) -> Option<(i64, i64)> {
    let s = date_str.trim().to_lowercase();

    // Year only: date:2022 → full year
    if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) {
        let year: i64 = s.parse().ok()?;
        let start = year_to_epoch(year)?;
        let end = year_to_epoch(year + 1)? - 1;
        return Some((start, end));
    }

    if s.contains('-') {
        let parts: Vec<&str> = s.splitn(3, '-').collect();
        if parts.len() == 2 {
            // YYYY-MM → full month
            let year: i64 = parts[0].parse().ok()?;
            let month: i64 = parts[1].parse().ok()?;
            let start = month_to_epoch(year, month)?;
            let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
            let end = month_to_epoch(ny, nm)? - 1;
            return Some((start, end));
        }
    }

    // Everything else: fall back to single day
    let start = parse_date_start(date_str)?;
    Some((start, start + 86_400 - 1))
}

/// Parse a date expression into a start epoch for `after:` / `before:` operators.
/// Supports: YYYY, YYYY-MM, YYYY-MM-DD, MM/DD/YYYY, MM/YYYY, today, yesterday,
/// last-week, last-month.
pub(crate) fn parse_date_start(date_str: &str) -> Option<i64> {
    let s = date_str.trim().to_lowercase();

    // Relative keywords
    let today_start = now_epoch() - (now_epoch() % 86_400);
    match s.as_str() {
        "today"      => return Some(today_start),
        "yesterday"  => return Some(today_start - 86_400),
        "last-week"  => return Some(today_start - 7 * 86_400),
        "last-month" => return Some(today_start - 30 * 86_400),
        _ => {}
    }

    // Year only: 2022
    if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) {
        let year: i64 = s.parse().ok()?;
        return year_to_epoch(year);
    }

    if s.contains('-') {
        let parts: Vec<&str> = s.splitn(3, '-').collect();
        return match parts.len() {
            2 => month_to_epoch(parts[0].parse().ok()?, parts[1].parse().ok()?),
            3 => day_to_epoch(parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?),
            _ => None,
        };
    }

    if s.contains('/') {
        let parts: Vec<&str> = s.split('/').collect();
        return match parts.len() {
            // MM/YYYY
            2 => month_to_epoch(parts[1].parse().ok()?, parts[0].parse().ok()?),
            // MM/DD/YYYY
            3 => day_to_epoch(parts[2].parse().ok()?, parts[0].parse().ok()?, parts[1].parse().ok()?),
            _ => None,
        };
    }

    None
}

// ---------------------------------------------------------------------------
// Query parameters
// ---------------------------------------------------------------------------

/// Request body for `POST /api/search`.
#[derive(Deserialize)]
pub struct SearchParams {
    /// The search text (required, must not be empty).
    pub q: Option<String>,
    /// Optional folder filter (encrypted folder ID from the UI folder picker).
    pub folder: Option<crate::folder_cipher::FolderId>,
    /// Optional from address filter.
    pub from: Option<String>,
    /// Optional to address filter.
    pub to: Option<String>,
    /// Optional date range start (Unix epoch seconds).
    pub date_from: Option<i64>,
    /// Optional date range end (Unix epoch seconds).
    pub date_to: Option<i64>,
    /// Optional attachment filter.
    pub has_attachment: Option<bool>,
    /// Maximum number of results (default 50).
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Offset for pagination (default 0).
    #[serde(default)]
    pub offset: usize,
    /// Sort order: "date_desc" (default) or "date_asc".
    #[serde(default = "default_sort")]
    pub sort: String,
    /// Filter by read/unread: true = read only, false = unread only.
    pub is_read: Option<bool>,
    /// Filter by flagged/starred: true = flagged only.
    pub is_flagged: Option<bool>,
    /// false (default): search Rav's own cache and index only, which answers
    /// in milliseconds. true: only the IMAP server's full-text search (mail not
    /// indexed here yet), which can take seconds; the client asks for it
    /// separately once the query has settled and merges the hits.
    #[serde(default)]
    pub server: bool,
}

impl SearchParams {
    /// A search for `q` alone (no other filters, newest first), as the search
    /// box asks the first time: Rave's own cache and index, not the server.
    pub(crate) fn query(q: String, limit: usize, offset: usize) -> Self {
        Self {
            q: Some(q),
            folder: None,
            from: None,
            to: None,
            date_from: None,
            date_to: None,
            has_attachment: None,
            limit,
            offset,
            sort: default_sort(),
            is_read: None,
            is_flagged: None,
            server: false,
        }
    }
}

fn default_sort() -> String {
    "date_desc".to_string()
}

fn default_limit() -> usize {
    200
}

// ---------------------------------------------------------------------------
// Response types
// ---------------------------------------------------------------------------

/// Response envelope for `POST /api/search`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SearchResponse {
    pub results: Vec<SearchResultItem>,
    pub total_count: usize,
    pub query: String,
    /// Whether asking the IMAP server too (`server: true`) can add anything:
    /// false when `SERVER_SEARCH=off`, or (`auto`) once Rave's own index
    /// covers the mailbox, bodies and attachments.
    pub server_search: bool,
}

/// A single search result item enriched with message metadata from SQLite.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SearchResultItem {
    pub uid: u32,
    /// Opaque, single-use token - see `MessageSummary::folder_id`.
    pub folder_id: FolderId,
    /// Plaintext, stable folder name - see `MessageSummary::folder_name`.
    pub folder_name: String,
    pub score: f32,
    pub subject: String,
    pub from_address: String,
    pub from_name: String,
    pub to_addresses: String,
    pub date: String,
    pub date_epoch: i64,
    pub flags: String,
    pub has_attachments: bool,
    pub snippet: String,
    /// The message's tags, as in the message list.
    pub tags: Vec<crate::db::tags::MessageTag>,
    /// The query matched in this attachment (its text or its name).
    pub attachment_match: Option<AttachmentMatch>,
    /// Where the search terms are in `subject`, `from_name`, `from_address`
    /// and `snippet`.
    pub highlights: SearchHighlights,
    /// The connected account the message belongs to, as the message list
    /// has it (`MessageSummary::fetched_from`); absent when none is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub fetched_from: Option<String>,
}

/// Matched search terms in a result's plain-text fields, each a list of
/// `[start, end)` ranges in UTF-16 code units (JavaScript string indices),
/// sorted and not overlapping. Never HTML.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SearchHighlights {
    pub subject: Vec<[u32; 2]>,
    pub from_name: Vec<[u32; 2]>,
    pub from_address: Vec<[u32; 2]>,
    pub snippet: Vec<[u32; 2]>,
}

/// Where in a message's attachments a search matched.
#[derive(Serialize, Clone)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct AttachmentMatch {
    /// The attachment's file name.
    pub name: String,
    /// Plain text around the match in the attachment (empty when the name
    /// matched). Untrusted: show it as text, never as HTML.
    pub snippet: String,
    /// Where the search terms are in `name` (see [`SearchHighlights`]).
    pub name_highlights: Vec<[u32; 2]>,
    /// Where the search terms are in `snippet`.
    pub snippet_highlights: Vec<[u32; 2]>,
}

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

/// Search the user's messages, as `POST /api/search` answers, using both
/// SQLite (for header fields) and Tantivy (for body text). Results are
/// merged and deduplicated. With `server: true` it asks only the IMAP
/// server's full-text search instead (see [`SearchParams::server`]).
pub(crate) async fn search(session: &SessionState, services: &AppServices, params: SearchParams) -> Result<SearchResponse, AppError> {
    let AppServices { search_engine, db_pool_manager, imap_client, config, .. } = services;
    let cipher = crate::folder_cipher::FolderCipher::new(&session.folder_key);
    // Validate that `q` is provided and non-empty.
    let query_text = params
        .q
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_string();

    if query_text.is_empty() {
        return Err(AppError::BadRequest(
            "Query parameter 'q' is required and must not be empty".to_string(),
        ));
    }

    // A search, not its next page.
    if params.offset == 0 {
        db_pool_manager.stats().bump(&session.user_hash, crate::internal_stats::Key::Searches);
    }
    let sort_order = params.sort.clone();
    let limit = params.limit;

    // Parse structured operators from the query string.
    let parsed = parse_for_user(db_pool_manager, &session.user_hash, &query_text).await?;

    // params.folder is an encrypted folder ID from the UI folder picker; parsed.folder
    // is a plaintext name from the user-typed `in:INBOX` operator.
    let ui_folder = params.folder.as_ref()
        .map(|id| cipher.decrypt(id))
        .transpose()?;
    let folder = ui_folder.or(parsed.folder.clone());
    if let Some(f) = &folder {
        crate::messages::may_read(session, f)?;
    }
    let from = params.from.or(parsed.from.clone());
    let to = params.to.or(parsed.to.clone());
    let date_from = params.date_from.or(parsed.date_from);
    let date_to = params.date_to.or(parsed.date_to);
    let has_attachment = params.has_attachment.or(parsed.has_attachment);
    let is_read = params.is_read.or(parsed.is_read);
    let is_flagged = params.is_flagged.or(parsed.is_flagged);
    // Invitations are known from the cached message (its calendar part), which
    // only the SQLite step can see: the index and the server search are skipped.
    let parsed_has_invite = parsed.has_invite == Some(true);

    // Applied by every stage: in the SQLite query, and to the index and
    // server hits through `message_matches`.
    let post = post_filters(db_pool_manager, &session.user_hash, &parsed, has_attachment, is_read, is_flagged).await?;

    let words: Vec<String> = parsed
        .text
        .split_whitespace()
        .map(|w| w.trim_matches('"').to_string())
        .filter(|w| w.chars().count() >= 2)
        .collect();
    let server_folder = folder.clone();
    let subject_only = parsed.subject_only.is_some();
    let server_from = from.clone();
    let server_to = to.clone();
    let mut seen = std::collections::HashSet::new();
    let mut results: Vec<SearchResultItem> = Vec::new();
    let filename = parsed.filename.clone();
    let server_search = server_search_wanted(config, db_pool_manager, &session.user_hash).await;
    let in_folders = parsed.in_folders.clone();
    // A view (only `in:`, `is:`, `tag:`, ...; no words): the cache alone
    // answers it, so it is counted whole and read page by page, in order.
    let view = parsed.text.is_empty() && filename.is_none();
    let mut view_total = None;
    if !params.server {
        // Quotes only mean something to the index.
        let text_clone = parsed.text.replace('"', "");
        let folder_clone = folder.clone();
        let from_clone = from.clone();
        let to_clone = to.clone();
        let subject_clone = parsed.subject_only.clone();
        let post_clone = post.clone();
        // `filename:` only Rave's index knows: the header search would ignore it.
        let header_search = filename.is_none();
        let (offset, oldest_first) = if view { (params.offset, sort_order == "date_asc") } else { (0, false) };
        let (sqlite_results, total) = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            if !header_search {
                return Ok((Vec::new(), None));
            }
            let filters = || db::messages::SearchFilters {
                folder: folder_clone.as_deref(),
                from: from_clone.as_deref(),
                to: to_clone.as_deref(),
                subject: subject_clone.as_deref(),
                date_from,
                date_to,
                post: post_clone.clone(),
                offset,
                oldest_first,
            };
            let rows = db::messages::search_messages_sqlite(conn, &text_clone, filters(), limit)?;
            let total = if view { Some(db::messages::count_messages_sqlite(conn, &text_clone, filters())?) } else { None };
            Ok((rows, total))
        })
        .await
        .map_err(|e: String| AppError::InternalError(format!("Search error: {e}")))?;
        view_total = total;

        // Collect SQLite results as SearchResultItems.
        results.extend(sqlite_results.into_iter().map(|msg| {
            seen.insert((msg.folder.clone(), msg.uid));
            SearchResultItem {
                uid: msg.uid,
                folder_id: cipher.encrypt(&msg.folder),
                folder_name: msg.folder.clone(),
                score: 1.0,
                subject: msg.subject,
                from_address: msg.from_address,
                from_name: msg.from_name,
                to_addresses: msg.to_addresses,
                date: msg.date,
                date_epoch: msg.date_epoch,
                flags: msg.flags,
                has_attachments: msg.has_attachments,
                snippet: msg.snippet,
                tags: Vec::new(),
                attachment_match: None,
                highlights: SearchHighlights::default(),
                fetched_from: msg.fetched_from,
            }
        }));

        // Secondary search: Tantivy for body text matches not found by SQLite.
        // Only add results up to the limit cap.
        // Off the async runtime: a search reads index files and can take a while.
        let tantivy = if (!parsed.text.is_empty() || filename.is_some()) && !parsed_has_invite && results.len() < limit {
            let search_engine = search_engine.clone();
            let user_hash = session.user_hash.clone();
            let query = SearchQuery {
                text: parsed.text,
                subject_only: parsed.subject_only,
                folder,
                from,
                to,
                date_from,
                date_to,
                has_attachment,
                filename: filename.clone(),
                limit,
                offset: params.offset,
            };
            tokio::task::spawn_blocking(move || search_engine.open_user_index(&user_hash)?.search(&query))
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };
        if let Some((tantivy_results, _)) = tantivy {
            // Resolve Tantivy UIDs via SQLite.
            let remaining = limit.saturating_sub(results.len());
            let post = post.clone();
            let tantivy_enriched = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
                let mut items = Vec::new();
                for sr in &tantivy_results {
                    if items.len() >= remaining {
                        break;
                    }
                    if !db::messages::message_matches(conn, &sr.folder, sr.uid, &post)? {
                        continue;
                    }
                    if let Ok(Some(msg)) = db::messages::get_single_message(conn, &sr.folder, sr.uid) {
                        let attachment = sr.attachment.as_ref().map(|a| AttachmentMatch {
                            name: a.name.clone(),
                            snippet: a.snippet.clone(),
                            name_highlights: Vec::new(),
                            snippet_highlights: Vec::new(),
                        });
                        items.push((sr.score, attachment, msg));
                    }
                }
                Ok(items)
            })
            .await
            .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

            for (score, attachment, msg) in tantivy_enriched {
                if seen.contains(&(msg.folder.clone(), msg.uid)) {
                    // Found by its headers too: still say which attachment matched.
                    if let Some(existing) = results.iter_mut().find(|r| r.uid == msg.uid && r.folder_name == msg.folder) {
                        existing.attachment_match = existing.attachment_match.take().or(attachment);
                    }
                    continue;
                }
                seen.insert((msg.folder.clone(), msg.uid));
                results.push(SearchResultItem {
                    uid: msg.uid,
                    folder_id: cipher.encrypt(&msg.folder),
                    folder_name: msg.folder.clone(),
                    score,
                    subject: msg.subject,
                    from_address: msg.from_address,
                    from_name: msg.from_name,
                    to_addresses: msg.to_addresses,
                    date: msg.date,
                    date_epoch: msg.date_epoch,
                    flags: msg.flags,
                    has_attachments: msg.has_attachments,
                    snippet: msg.snippet,
                    tags: Vec::new(),
                    attachment_match: attachment,
                    highlights: SearchHighlights::default(),
                    fetched_from: msg.fetched_from,
                });
            }
        }
    }

    // Server mode (a separate request): the IMAP server's own full-text search
    // (Dovecot FTS), so mail whose body Rav has not fetched and indexed yet is
    // found too. Header filters (from/to/dates/flags) are applied to the cached
    // rows afterwards. The client drops hits it already has.
    if params.server
        && server_search
        && filename.is_none()
        && !parsed_has_invite
        && !words.is_empty()
        && !subject_only
        && !server_search_paused(&session.user_hash)
        // No password (an AI agent's session without a kept login): no IMAP
        // login with an empty one.
        && !session.password.is_empty()
    {
        let folders: Vec<String> = match (server_folder, in_folders) {
            (Some(f), _) => vec![f],
            (None, Some(list)) => list,
            (None, None) => db::pool::with_user_db(db_pool_manager, &session.user_hash, |conn| {
                db::folders::get_all_folders(conn)
            })
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|f| {
                !f.flags.contains("\\Noselect")
                    && !crate::folder_kind::flags_mark_junk_or_trash(&f.flags)
                    && !crate::folder_kind::is_junk_or_trash_name(&f.name)
            })
            .map(|f| f.name)
            .collect(),
        };
        let started = std::time::Instant::now();
        let creds = crate::messages::build_creds(session);
        let hits = tokio::time::timeout(
            crate::imap::client::SEARCH_TEXT_BUDGET + std::time::Duration::from_secs(4),
            imap_client.search_text(&creds, &folders, &words, 100),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
        // A server without full-text indexes scans every message: after one slow
        // search, leave the server out for a while (each pause in typing searches).
        if started.elapsed() >= SLOW_SERVER_SEARCH {
            pause_server_search(&session.user_hash);
        }
        let hits: Vec<(String, u32)> = hits.into_iter().filter(|k| !seen.contains(k)).collect();
        let found = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            Ok::<_, db::DbError>(hits
                .iter()
                .filter(|(f, u)| db::messages::message_matches(conn, f, *u, &post).unwrap_or(false))
                .filter_map(|(f, u)| db::messages::get_single_message(conn, f, *u).ok().flatten())
                .collect::<Vec<_>>())
        })
        .await
        .unwrap_or_default();
        for msg in found {
            let date_ok = date_from.is_none_or(|d| msg.date_epoch >= d) && date_to.is_none_or(|d| msg.date_epoch <= d);
            let read = msg.flags.contains("\\Seen");
            let flagged = msg.flags.contains("\\Flagged");
            let from_ok = server_from.as_deref().is_none_or(|f| {
                let f = f.to_lowercase();
                msg.from_address.to_lowercase().contains(&f) || msg.from_name.to_lowercase().contains(&f)
            });
            let to_ok = server_to.as_deref().is_none_or(|t| msg.to_addresses.to_lowercase().contains(&t.to_lowercase()));
            if !date_ok
                || !from_ok
                || !to_ok
                || has_attachment.is_some_and(|h| h != msg.has_attachments)
                || is_read.is_some_and(|r| r != read)
                || is_flagged.is_some_and(|fl| fl != flagged)
            {
                continue;
            }
            if !seen.insert((msg.folder.clone(), msg.uid)) {
                continue;
            }
            results.push(SearchResultItem {
                uid: msg.uid,
                folder_id: cipher.encrypt(&msg.folder),
                folder_name: msg.folder.clone(),
                score: 0.5,
                subject: msg.subject,
                from_address: msg.from_address,
                from_name: msg.from_name,
                to_addresses: msg.to_addresses,
                date: msg.date,
                date_epoch: msg.date_epoch,
                flags: msg.flags,
                has_attachments: msg.has_attachments,
                snippet: msg.snippet,
                tags: Vec::new(),
                attachment_match: None,
                highlights: SearchHighlights::default(),
                fetched_from: msg.fetched_from,
            });
        }
    }

    // Only mail the user may read: not a shared mailbox's they left (or an
    // agent's session in any shared mailbox).
    results.retain(|r| crate::messages::may_read(session, &r.folder_name).is_ok());

    // Sort results by date.
    let sort_asc = sort_order == "date_asc";
    results.sort_by(|a, b| {
        if sort_asc { a.date_epoch.cmp(&b.date_epoch) } else { b.date_epoch.cmp(&a.date_epoch) }
    });

    // Cap to requested limit after sorting.
    results.truncate(limit);

    // Tags from the cached flags, as the message list shows them.
    if !results.is_empty() {
        let keys: Vec<(u32, String, String)> =
            results.iter().map(|r| (r.uid, r.folder_name.clone(), r.flags.clone())).collect();
        let tags = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            let refs: Vec<(u32, &str, &str)> = keys.iter().map(|(u, f, fl)| (*u, f.as_str(), fl.as_str())).collect();
            db::tags::get_tags_for_messages(conn, &refs)
        })
        .await
        .unwrap_or_default();
        for r in &mut results {
            if let Some(t) = tags.get(&(r.uid, r.folder_name.clone())) {
                r.tags = t.clone();
            }
        }
    }

    // The search terms marked in what the list shows (this page only).
    let highlighter = Highlighter::parse(&query_text);
    if !highlighter.is_empty() && !results.is_empty() {
        highlight_results(&mut results, &highlighter, db_pool_manager, &session.user_hash).await;
    }

    Ok(SearchResponse {
        // A view's whole count (its next page follows at `offset`).
        total_count: view_total.unwrap_or(results.len()),
        results,
        query: query_text,
        server_search: server_search && filename.is_none(),
    })
}

/// The filters every search stage applies (see [`db::messages::PostFilters`]):
/// tags are resolved by name (or keyword) to the keyword in the cached flags.
async fn post_filters(
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    parsed: &ParsedQuery,
    has_attachment: Option<bool>,
    is_read: Option<bool>,
    is_flagged: Option<bool>,
) -> Result<db::messages::PostFilters, AppError> {
    let (tag_names, not_tag_names) = (parsed.tags.clone(), parsed.not_tags.clone());
    let (tags, not_tags) = if tag_names.is_empty() && not_tag_names.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
            let resolve = |names: &[String]| {
                names.iter().map(|n| db::tags::resolve_tag(conn, n)).collect::<Result<Vec<_>, _>>()
            };
            Ok((resolve(&tag_names)?, resolve(&not_tag_names)?))
        })
        .await
        .map_err(|e: String| AppError::InternalError(format!("Search error: {e}")))?
    };
    Ok(db::messages::PostFilters {
        has_attachment,
        has_invite: parsed.has_invite,
        is_read,
        is_flagged,
        tags,
        not_tags,
        not_from: parsed.not_from.clone(),
        not_to: parsed.not_to.clone(),
        cc: parsed.cc.clone(),
        not_cc: parsed.not_cc.clone(),
        not_subject: parsed.not_subject.clone(),
        not_folders: parsed.not_folders.clone(),
        in_folders: parsed.in_folders.clone(),
    })
}

/// The folder a search names with `in:` (or `folder:`), as typed, or by
/// its role (`in:sent`, `label:inbox`) as the account calls it.
pub(crate) fn named_folder(conn: &rusqlite::Connection, query_text: &str) -> Option<String> {
    let mut parsed = parse_search_query(query_text);
    resolve_roles(conn, &mut parsed).ok()?;
    parsed.folder
}

/// Every message a search matches in Rave's own cache and index (what the
/// results list shows, without the IMAP server's extra hits), up to `limit`:
/// (folder, UID) pairs, newest first. For "Select all N matching" (see
/// `crate::bulk_jobs`).
pub(crate) async fn matching_messages(
    search_engine: &Arc<SearchEngine>,
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    query_text: &str,
    limit: usize,
) -> Result<Vec<(String, u32)>, AppError> {
    let query_text = query_text.trim();
    if query_text.is_empty() {
        return Err(AppError::BadRequest("Query parameter 'q' is required and must not be empty".to_string()));
    }
    let parsed = parse_for_user(db_pool_manager, user_hash, query_text).await?;
    let (folder, from, to) = (parsed.folder.clone(), parsed.from.clone(), parsed.to.clone());
    let (date_from, date_to, has_attachment) = (parsed.date_from, parsed.date_to, parsed.has_attachment);
    let post = post_filters(db_pool_manager, user_hash, &parsed, has_attachment, parsed.is_read, parsed.is_flagged).await?;
    let has_invite = parsed.has_invite == Some(true);

    let mut found: Vec<(i64, String, u32)> = Vec::new();
    if parsed.filename.is_none() {
        let text = parsed.text.replace('"', "");
        let (folder, from, to, subject, post) =
            (folder.clone(), from.clone(), to.clone(), parsed.subject_only.clone(), post.clone());
        let rows = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
            db::messages::search_messages_sqlite(
                conn,
                &text,
                db::messages::SearchFilters {
                    folder: folder.as_deref(),
                    from: from.as_deref(),
                    to: to.as_deref(),
                    subject: subject.as_deref(),
                    date_from,
                    date_to,
                    post,
                    ..Default::default()
                },
                limit,
            )
        })
        .await
        .map_err(|e| AppError::InternalError(format!("Search error: {e}")))?;
        found.extend(rows.into_iter().map(|m| (m.date_epoch, m.folder, m.uid)));
    }
    if (!parsed.text.is_empty() || parsed.filename.is_some()) && !has_invite && found.len() < limit {
        let query = SearchQuery {
            text: parsed.text.clone(),
            subject_only: parsed.subject_only.clone(),
            folder,
            from,
            to,
            date_from,
            date_to,
            has_attachment,
            filename: parsed.filename.clone(),
            limit,
            offset: 0,
        };
        let (engine, user) = (search_engine.clone(), user_hash.to_string());
        let hits = tokio::task::spawn_blocking(move || engine.open_user_index(&user)?.search(&query))
            .await
            .ok()
            .and_then(Result::ok)
            .map(|(hits, _)| hits)
            .unwrap_or_default();
        let mut seen: std::collections::HashSet<(String, u32)> = found.iter().map(|(_, f, u)| (f.clone(), *u)).collect();
        let hits: Vec<(String, u32)> = hits.into_iter().map(|h| (h.folder, h.uid)).filter(|k| seen.insert(k.clone())).collect();
        let extra = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
            let mut out = Vec::new();
            for (folder, uid) in hits {
                if !db::messages::message_matches(conn, &folder, uid, &post)? {
                    continue;
                }
                // Only messages still in the cache (the index may lag behind a move).
                if let Some(m) = db::messages::get_single_message(conn, &folder, uid)? {
                    out.push((m.date_epoch, folder, uid));
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e: String| AppError::InternalError(format!("Search error: {e}")))?;
        found.extend(extra);
    }
    found.sort_by_key(|m| std::cmp::Reverse(m.0));
    found.truncate(limit);
    Ok(found.into_iter().map(|(_, f, u)| (f, u)).collect())
}

/// Longest preview made around a match in the body, in characters.
const BODY_FRAGMENT_CHARS: usize = 200;
/// Most cached bodies read per response for a preview around the match.
const MAX_BODY_FRAGMENTS: usize = 50;

/// Fill in [`SearchHighlights`] (and the attachment match's). A result that
/// matched in its body, out of sight of the preview line, gets the text
/// around the match as its preview when its body is cached.
async fn highlight_results(
    results: &mut [SearchResultItem],
    highlighter: &Highlighter,
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
) {
    // Whether the row shows where the free text matched (a `from:` filter
    // marking the sender does not count).
    let text = highlighter.text_terms();
    let shows_match = |r: &SearchResultItem| {
        r.attachment_match.as_ref().is_some_and(|a| !a.snippet.is_empty())
            || !text.byte_ranges(Target::Subject, &r.subject).is_empty()
            || !text.byte_ranges(Target::From, &r.from_name).is_empty()
            || !text.byte_ranges(Target::From, &r.from_address).is_empty()
            || !text.byte_ranges(Target::Body, &r.snippet).is_empty()
    };
    let wanted: Vec<(usize, String, u32)> = if highlighter.has_text_terms() {
        results
            .iter()
            .enumerate()
            .filter(|(_, r)| !shows_match(r))
            .take(MAX_BODY_FRAGMENTS)
            .map(|(i, r)| (i, r.folder_name.clone(), r.uid))
            .collect()
    } else {
        Vec::new()
    };
    if !wanted.is_empty() {
        let hl = highlighter.clone();
        let fragments = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
            let mut out = Vec::new();
            for (i, folder, uid) in wanted {
                if let Some((text, html)) = db::messages::cached_body_parts(conn, &folder, uid)?
                    && let Some(f) = hl.body_fragment(text.as_deref(), html.as_deref(), BODY_FRAGMENT_CHARS)
                {
                    out.push((i, f));
                }
            }
            Ok::<_, db::DbError>(out)
        })
        .await
        .unwrap_or_default();
        for (i, fragment) in fragments {
            results[i].snippet = fragment;
        }
    }
    for r in results.iter_mut() {
        r.highlights = SearchHighlights {
            subject: highlighter.ranges(Target::Subject, &r.subject),
            from_name: highlighter.ranges(Target::From, &r.from_name),
            from_address: highlighter.ranges(Target::From, &r.from_address),
            snippet: highlighter.ranges(Target::Body, &r.snippet),
        };
        if let Some(a) = r.attachment_match.as_mut() {
            a.name_highlights = highlighter.ranges(Target::AttachmentName, &a.name);
            a.snippet_highlights = highlighter.ranges(Target::AttachmentText, &a.snippet);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// Whether search should also ask the IMAP server (`SERVER_SEARCH`).
async fn server_search_wanted(config: &crate::config::AppConfig, db_pool_manager: &db::pool::DbPoolManager, user_hash: &str) -> bool {
    match config.server_search_mode() {
        crate::config::ServerSearchMode::Always => true,
        crate::config::ServerSearchMode::Off => false,
        crate::config::ServerSearchMode::Auto => !index_complete_with(db_pool_manager, user_hash, reads_documents()).await,
    }
}

/// Rave's own index covers the user's mailbox: every body is indexed (deep
/// indexing on), attachments too (document text read, backfill done), and
/// no rebuild is running. Then the IMAP server's search has nothing to add.
pub async fn rave_index_complete(db_pool_manager: &db::pool::DbPoolManager, user_hash: &str) -> bool {
    index_complete_with(db_pool_manager, user_hash, reads_documents()).await
}

/// The text of documents (Office files, PDFs' text layers) is read: by
/// Rave itself. The built-in OCR alone does not count.
fn reads_documents() -> bool {
    crate::search::extract::global().is_some_and(|x| x.builtin.is_some())
}

async fn index_complete_with(db_pool_manager: &db::pool::DbPoolManager, user_hash: &str, documents: bool) -> bool {
    if !documents || crate::search::rebuild::progress(user_hash).is_some() {
        return false;
    }
    let uh = user_hash.to_string();
    db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        crate::folder_kind::load_flags(&uh, conn);
        if !db::display_preferences::get_preferences(conn)?.deep_index {
            return Ok(false);
        }
        db::attachment_index::index_complete(conn, true)
    })
    .await
    .unwrap_or(false)
}

/// A server search slower than this pauses server search for the user.
const SLOW_SERVER_SEARCH: std::time::Duration = std::time::Duration::from_secs(4);
const SERVER_SEARCH_PAUSE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

static SERVER_SEARCH_PAUSED: std::sync::LazyLock<dashmap::DashMap<String, std::time::Instant>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);

fn pause_server_search(user_hash: &str) {
    tracing::info!("Server search was slow; using only Rav's own index for {} min", SERVER_SEARCH_PAUSE.as_secs() / 60);
    SERVER_SEARCH_PAUSED.insert(user_hash.to_string(), std::time::Instant::now() + SERVER_SEARCH_PAUSE);
}

fn server_search_paused(user_hash: &str) -> bool {
    match SERVER_SEARCH_PAUSED.get(user_hash).map(|t| *t) {
        Some(until) if until > std::time::Instant::now() => true,
        Some(_) => {
            SERVER_SEARCH_PAUSED.remove(user_hash);
            false
        }
        None => false,
    }
}


#[cfg(test)]
mod tests {
    #[test]
    fn quoted_text_stays_a_phrase_for_the_index() {
        let p = super::parse_search_query("\"quarterly report\" budget -\"team lunch\" from:\"John Doe\"");
        assert_eq!(p.text, "\"quarterly report\" budget -\"team lunch\"");
        assert_eq!(p.from.as_deref(), Some("John Doe"));
    }

    #[test]
    fn has_invite_and_aliases() {
        for q in ["has:invite", "has:meeting", "is:invite", "HAS:Invitation olle"] {
            assert_eq!(super::parse_search_query(q).has_invite, Some(true), "{q}");
        }
        let p = super::parse_search_query("has:invite olle");
        assert_eq!(p.text, "olle");
        assert_eq!(super::parse_search_query("has:attachment").has_invite, None);
        assert_eq!(super::parse_search_query("-has:invite").has_invite, Some(false));
    }

    #[test]
    fn parse_tag_operators() {
        let p = super::parse_search_query("tag:work -tag:\"to do\" Tag:Later report");
        assert_eq!(p.tags, ["work", "Later"]);
        assert_eq!(p.not_tags, ["to do"]);
        assert_eq!(p.text, "report");
        // Empty value: plain text.
        assert_eq!(super::parse_search_query("tag:").text, "tag:");
    }

    #[test]
    fn label_is_tag_and_in_all_is_every_folder() {
        let p = super::parse_search_query("label:work -label:later in:all report");
        assert_eq!((p.tags.as_slice(), p.not_tags.as_slice()), (&["work".to_string()][..], &["later".to_string()][..]));
        assert!(p.folder.is_none());
        assert_eq!(p.text, "report");
        assert_eq!(super::parse_search_query("in:All").folder, None);
        assert_eq!(super::parse_search_query("in:Allmail").folder.as_deref(), Some("Allmail"));
        // A folder named All.
        assert_eq!(super::parse_search_query("folder:All").folder.as_deref(), Some("All"));
    }

    #[test]
    fn parse_negated_operators() {
        let p = super::parse_search_query(
            "-from:newsletter@ -to:list@x.org -subject:\"weekly digest\" -in:Archive -folder:Spam hello",
        );
        assert_eq!(p.not_from, ["newsletter@"]);
        assert_eq!(p.not_to, ["list@x.org"]);
        let c = super::parse_search_query("cc:alice@example.com -cc:list@x.org report");
        assert_eq!((c.cc.as_slice(), c.not_cc.as_slice(), c.text.as_str()), (&["alice@example.com".to_string()][..], &["list@x.org".to_string()][..], "report"));
        assert_eq!(p.not_subject, ["weekly digest"]);
        assert_eq!(p.not_folders, ["Archive", "Spam"]);
        assert!(p.from.is_none() && p.to.is_none() && p.subject_only.is_none() && p.folder.is_none());
        assert_eq!(p.text, "hello");

        let p = super::parse_search_query("-has:attachment -is:read -is:starred");
        assert_eq!((p.has_attachment, p.is_read, p.is_flagged), (Some(false), Some(false), Some(false)));
        assert_eq!(super::parse_search_query("-is:unread").is_read, Some(true));
        assert_eq!(super::parse_search_query("is:starred").is_flagged, Some(true));

        // -after: is "before", -before: is "after".
        let p = super::parse_search_query("-after:2024-01-01");
        assert_eq!((p.date_from, p.date_to), (None, Some(1_704_067_200)));
        let p = super::parse_search_query("-before:2024-01-01");
        assert_eq!((p.date_from, p.date_to), (Some(1_704_067_200), None));

        // Plain words with a dash and unknown negated operators stay text.
        let p = super::parse_search_query("-foo:bar -is:weird e-mail -x");
        assert_eq!(p.text, "-foo:bar -is:weird e-mail -x");
        assert!(p.not_from.is_empty());
    }

    use super::*;

    /// The query parsed, its system labels and role folders settled.
    fn resolved(conn: &rusqlite::Connection, q: &str) -> ParsedQuery {
        let mut p = parse_search_query(q);
        resolve_roles(conn, &mut p).unwrap();
        p
    }

    #[test]
    fn system_labels_are_flags_and_folders() {
        let conn = crate::db::pool::open_test_db();
        for (name, flags) in [("INBOX", ""), ("[Gmail]/Sent Mail", "\\Sent"), ("[Gmail]/Drafts", "\\Drafts"), ("[Gmail]/Spam", "\\Junk"), ("[Gmail]/Trash", "\\Trash")] {
            crate::db::folders::insert_folder_if_new(&conn, name, Some("/"), flags).unwrap();
        }
        let p = resolved(&conn, "label:unread report");
        assert_eq!((p.is_read, p.text.as_str()), (Some(false), "report"));
        assert!(p.tags.is_empty());
        assert_eq!(resolved(&conn, "-label:unread").is_read, Some(true));
        assert_eq!(resolved(&conn, "label:read").is_read, Some(true));
        assert_eq!(resolved(&conn, "label:STARRED").is_flagged, Some(true));
        assert_eq!(resolved(&conn, "-label:starred").is_flagged, Some(false));
        for (q, folder) in [
            ("label:inbox", "INBOX"),
            ("label:sent", "[Gmail]/Sent Mail"),
            ("label:draft", "[Gmail]/Drafts"),
            ("label:Drafts", "[Gmail]/Drafts"),
            ("label:spam", "[Gmail]/Spam"),
            ("label:junk", "[Gmail]/Spam"),
            ("label:trash", "[Gmail]/Trash"),
            ("in:inbox", "INBOX"),
            ("in:sent", "[Gmail]/Sent Mail"),
        ] {
            let p = resolved(&conn, q);
            assert_eq!(p.folder.as_deref(), Some(folder), "{q}");
            assert!(p.tags.is_empty(), "{q}");
            let p = resolved(&conn, &format!("-{q}"));
            assert_eq!((p.folder, p.not_folders.as_slice()), (None, &[folder.to_string()][..]), "-{q}");
        }
        // Gmail's categories and other names stay tags.
        let p = resolved(&conn, "label:social -label:promotions label:work");
        assert_eq!((p.tags.as_slice(), p.not_tags.as_slice()), (&["social".to_string(), "work".to_string()][..], &["promotions".to_string()][..]));
        // folder: is always the name as typed.
        assert_eq!(resolved(&conn, "folder:sent").folder.as_deref(), Some("sent"));
    }

    #[test]
    fn combined_views_gather_own_and_shared_folders() {
        let conn = crate::db::pool::open_test_db();
        crate::shared_mailbox::names::note_owner("combined-team@example.com", 9101, "Team");
        for (name, flags) in [
            ("INBOX", ""),
            ("Skickat", "\\Sent"),
            ("Skickat/2019", ""),
            ("Drafts", "\\Drafts"),
            ("Archive", "\\Archive"),
            ("Archive/2023", ""),
            ("Sentimental", ""),
            ("shared/combined-team@example.com", ""),
            ("shared/combined-team@example.com/Sent", ""),
            ("shared/combined-team@example.com/Sent/Old", ""),
            ("shared/combined-team@example.com/Drafts", ""),
            ("shared/combined-team@example.com/Projects", ""),
            // Another server's shared folder, not a mailbox Rave knows.
            ("shared/stranger@example.com/Sent", ""),
        ] {
            crate::db::folders::insert_folder_if_new(&conn, name, Some("/"), flags).unwrap();
        }
        let set = |q: &str| resolved(&conn, q).in_folders.unwrap_or_default();
        assert_eq!(set("in:all-sent"), ["Skickat", "Skickat/2019", "shared/combined-team@example.com/Sent", "shared/combined-team@example.com/Sent/Old"]);
        assert_eq!(set("IN:All-Drafts"), ["Drafts", "shared/combined-team@example.com/Drafts"]);
        // The team has no archive: only the user's own (and the years under it).
        assert_eq!(set("in:all-archive"), ["Archive", "Archive/2023"]);
        let p = resolved(&conn, "in:all-sent is:unread");
        assert_eq!((p.folder, p.is_read), (None, Some(false)));
        // Negated: those folders left out.
        let p = resolved(&conn, "-in:all-drafts");
        assert_eq!((p.in_folders, p.not_folders.as_slice()), (None, &["Drafts".to_string(), "shared/combined-team@example.com/Drafts".to_string()][..]));
        // Two views: what they share (nothing here).
        assert_eq!(resolved(&conn, "in:all-sent in:all-drafts").in_folders, Some(Vec::new()));
        // A plain word is not a view.
        assert_eq!(parse_search_query("in:all-mail").folder.as_deref(), Some("all-mail"));
    }

    #[test]
    fn a_tag_or_folder_of_that_name_wins() {
        let conn = crate::db::pool::open_test_db();
        crate::db::tags::create_tag(&conn, "t1", "Unread", "#000").unwrap();
        crate::db::tags::create_tag(&conn, "t2", "inbox", "#000").unwrap();
        crate::db::folders::insert_folder_if_new(&conn, "INBOX", Some("/"), "").unwrap();
        crate::db::folders::insert_folder_if_new(&conn, "Sent", Some("/"), "").unwrap();
        crate::db::folders::insert_folder_if_new(&conn, "Skickat", Some("/"), "\\Sent").unwrap();
        let p = resolved(&conn, "label:unread -label:Inbox label:starred");
        assert_eq!((p.tags.as_slice(), p.not_tags.as_slice()), (&["unread".to_string()][..], &["Inbox".to_string()][..]));
        assert_eq!((p.is_read, p.is_flagged, p.folder), (None, Some(true), None));
        // tag: is never a system label.
        assert_eq!(resolved(&conn, "tag:starred").tags, ["starred"]);
        // A folder called exactly what in: names is that folder; label: takes the role.
        assert_eq!(resolved(&conn, "in:Sent").folder.as_deref(), Some("Sent"));
        assert_eq!(resolved(&conn, "in:sent").folder.as_deref(), Some("Skickat"));
        assert_eq!(resolved(&conn, "label:sent").folder.as_deref(), Some("Skickat"));
        assert_eq!(named_folder(&conn, "label:sent hello").as_deref(), Some("Skickat"));
        assert_eq!(named_folder(&conn, "label:inbox").as_deref(), None, "a tag called inbox");
    }

    #[test]
    fn parse_plain_text() {
        let p = parse_search_query("hello world");
        assert_eq!(p.text, "hello world");
        assert!(p.from.is_none());
        assert!(p.to.is_none());
        assert!(p.subject_only.is_none());
        assert!(p.folder.is_none());
    }

    #[test]
    fn parse_from_operator() {
        let p = parse_search_query("from:alice@example.com hello");
        assert_eq!(p.text, "hello");
        assert_eq!(p.from.as_deref(), Some("alice@example.com"));
    }

    #[test]
    fn parse_to_operator() {
        let p = parse_search_query("to:bob@example.com updates");
        assert_eq!(p.text, "updates");
        assert_eq!(p.to.as_deref(), Some("bob@example.com"));
    }

    #[test]
    fn parse_subject_operator() {
        let p = parse_search_query("subject:meeting notes");
        assert_eq!(p.subject_only.as_deref(), Some("meeting"));
        assert_eq!(p.text, "notes");
    }

    #[test]
    fn parse_subject_quoted() {
        let p = parse_search_query("subject:\"meeting notes\" extra");
        assert_eq!(p.subject_only.as_deref(), Some("meeting notes"));
        assert_eq!(p.text, "extra");
    }

    #[test]
    fn parse_folder_operators() {
        let p = resolved(&crate::db::pool::open_test_db(), "in:Sent hello");
        assert_eq!(p.folder.as_deref(), Some("Sent"));
        assert_eq!(p.text, "hello");

        let p2 = parse_search_query("folder:INBOX test");
        assert_eq!(p2.folder.as_deref(), Some("INBOX"));
    }

    #[test]
    fn parse_date_operator() {
        let p = parse_search_query("date:2024-01-15 news");
        assert_eq!(p.text, "news");
        assert!(p.date_from.is_some());
        assert!(p.date_to.is_some());
        // 2024-01-15 00:00:00 UTC = 1705276800
        assert_eq!(p.date_from, Some(1_705_276_800));
        assert_eq!(p.date_to, Some(1_705_276_800 + 86_399));
    }

    #[test]
    fn parse_after_before() {
        let p = parse_search_query("after:2024-01-01 before:2024-06-01 hello");
        assert_eq!(p.text, "hello");
        // 2024-01-01 = 1704067200
        assert_eq!(p.date_from, Some(1_704_067_200));
        // 2024-06-01 = 1717200000
        assert_eq!(p.date_to, Some(1_717_200_000));
    }

    #[tokio::test]
    async fn index_coverage_needs_bodies_attachments_and_readers() {
        let tmp = tempfile::TempDir::new().unwrap();
        let data = tmp.path().to_str().unwrap();
        let user = crate::auth::user_data::hash_email("alice@example.com");
        crate::auth::user_data::provision_user_data(data, &user).unwrap();
        let pool = db::pool::DbPoolManager::new(data.to_string(), 4, std::time::Duration::from_secs(60), 10);
        let run = |sql: &'static str| {
            let pool = &pool;
            let user = user.clone();
            async move { db::pool::with_user_db(pool, &user, move |c| c.execute_batch(sql).map_err(|e| e.to_string())).await.unwrap() }
        };
        run("INSERT INTO folders (name) VALUES ('INBOX');
             INSERT INTO messages (uid, folder, subject, date, has_attachments, indexed) VALUES (1, 'INBOX', 's', '', 1, 0);").await;
        assert!(!index_complete_with(&pool, &user, true).await, "deep indexing is off");
        run("INSERT OR REPLACE INTO display_preferences (id, deep_index) VALUES (1, 1);").await;
        assert!(!index_complete_with(&pool, &user, true).await, "a body to fetch");
        run("UPDATE messages SET indexed = 1;").await;
        assert!(!index_complete_with(&pool, &user, true).await, "an attachment to read");
        run("UPDATE messages SET attachment_state = 1;").await;
        assert!(index_complete_with(&pool, &user, true).await);
        assert!(!index_complete_with(&pool, &user, false).await, "without document text attachments are the server's");
    }

    #[test]
    fn parse_filename() {
        let p = parse_search_query("filename:offert from:anna budget");
        assert_eq!(p.filename.as_deref(), Some("offert"));
        assert_eq!(p.text, "budget");
        assert_eq!(parse_search_query("filename:\"offert 2024\"").filename.as_deref(), Some("offert 2024"));
        // Not negatable: plain text.
        let p = parse_search_query("-filename:x");
        assert!(p.filename.is_none());
        assert_eq!(p.text, "-filename:x");
    }

    #[test]
    fn parse_has_attachment() {
        let p = parse_search_query("has:attachment report");
        assert_eq!(p.text, "report");
        assert_eq!(p.has_attachment, Some(true));
    }

    #[test]
    fn parse_multiple_operators() {
        let p = resolved(&crate::db::pool::open_test_db(), "from:alice@test.com to:bob@test.com in:INBOX has:attachment meeting");
        assert_eq!(p.from.as_deref(), Some("alice@test.com"));
        assert_eq!(p.to.as_deref(), Some("bob@test.com"));
        assert_eq!(p.folder.as_deref(), Some("INBOX"));
        assert_eq!(p.has_attachment, Some(true));
        assert_eq!(p.text, "meeting");
    }

    #[test]
    fn parse_quoted_from() {
        let p = parse_search_query("from:\"John Doe\" hello");
        assert_eq!(p.from.as_deref(), Some("John Doe"));
        assert_eq!(p.text, "hello");
    }

    #[test]
    fn parse_unknown_operator_kept_as_text() {
        let p = parse_search_query("foo:bar hello");
        assert_eq!(p.text, "foo:bar hello");
    }

    #[test]
    fn parse_empty_value_not_operator() {
        // "from:" with no value should not be treated as an operator
        let p = parse_search_query("hello from:");
        assert_eq!(p.text, "hello from:");
        assert!(p.from.is_none());
    }

    #[test]
    fn date_parsing_basic() {
        // 2024-01-01 00:00:00 UTC
        assert_eq!(parse_date_start("2024-01-01"), Some(1_704_067_200));
        // Invalid date
        assert_eq!(parse_date_start("not-a-date"), None);
        assert_eq!(parse_date_start("2024-13-01"), None);
    }
}
