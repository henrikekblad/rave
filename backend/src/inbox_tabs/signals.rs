//! The header facts a message's category is worked out from, as bits
//! (`messages.mail_signals`, V162), read from the small header fetch the sync
//! uses (`HEADER.FIELDS`, see [`FETCH_FIELDS`]) or from a cached header block.
//!
//! Only facts are stored, not the category rules, so the category can be
//! worked out again (a sender rule, a new contact) without asking the server.

use super::Category;

/// A List-Id header.
pub const LIST_ID: i64 = 1;
/// A List-Unsubscribe header.
pub const LIST_UNSUBSCRIBE: i64 = 1 << 1;
/// A List-Post address (RFC 2369; not `NO`): a list people write to.
pub const LIST_POST: i64 = 1 << 2;
/// `Precedence: bulk` or `junk`.
pub const PRECEDENCE_BULK: i64 = 1 << 3;
/// `Precedence: list`.
pub const PRECEDENCE_LIST: i64 = 1 << 4;
/// `Auto-Submitted: auto-generated` (or any value but `no` and `auto-replied`).
pub const AUTO_GENERATED: i64 = 1 << 5;
/// `Auto-Submitted: auto-replied` (an out-of-office reply: a person's).
pub const AUTO_REPLIED: i64 = 1 << 6;
/// A bulk-mail service's marker ([`ESP_FIELDS`]).
pub const ESP: i64 = 1 << 7;
/// Gmail's category ([`GMAIL_CATEGORY_HEADER`]), 3 bits from here: 0 none,
/// else 1 + the category's code.
pub const GMAIL_SHIFT: u32 = 8;
const GMAIL_MASK: i64 = 0b111 << GMAIL_SHIFT;
/// The user put this message in its tab themselves ("Only this message"):
/// rules and reclassification leave it alone.
pub const MANUAL: i64 = 1 << 12;

/// The header that carries Gmail's category of fetched mail. Only Rave may
/// write it: fetching and importing remove any copy a message brings
/// (`fetch::deliver`), and the rules never let it put mail into Primary
/// (`classify`).
pub const GMAIL_CATEGORY_HEADER: &str = "X-Rave-Gmail-Category";

/// Any of the list headers: list mail, whoever sent it.
pub const LIST_ANY: i64 = LIST_ID | LIST_UNSUBSCRIBE | LIST_POST | PRECEDENCE_BULK | PRECEDENCE_LIST;

/// Bulk-mail services' own headers. Mail with one and no list headers is
/// mostly transactional (receipts, confirmations). Compiled in; no lists are
/// fetched at runtime.
pub const ESP_FIELDS: &[&str] = &[
    "Feedback-ID",
    "X-CSA-Complaints",
    "X-Mailgun-Sid",
    "X-SG-EID",
    "X-MC-User",
    "X-PM-Message-Id",
    "X-SES-Outgoing",
];

/// The header fields read for the category, as they go in a
/// `HEADER.FIELDS (...)` list (with `ESP_FIELDS`).
pub const FETCH_FIELDS: &str = "List-Id List-Unsubscribe List-Post Precedence Auto-Submitted X-Rave-Gmail-Category \
     Feedback-ID X-CSA-Complaints X-Mailgun-Sid X-SG-EID X-MC-User X-PM-Message-Id X-SES-Outgoing";

/// The longest List-Id kept (characters).
const MAX_LIST_ID: usize = 200;

/// What a message's header says: the bits and its List-Id.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HeaderSignals {
    pub bits: i64,
    /// The List-Id's id (inside the angle brackets, lower case).
    pub list_id: Option<String>,
}

impl HeaderSignals {
    /// From a header block (a `HEADER.FIELDS` answer or a whole cached
    /// header). Folded lines are joined; only the header section is read.
    pub fn from_header_block(raw: &[u8]) -> Self {
        let text = String::from_utf8_lossy(raw);
        let mut out = HeaderSignals::default();
        for (name, value) in unfolded(&text) {
            out.add(&name, value.trim());
        }
        out
    }

    fn add(&mut self, name: &str, value: &str) {
        let lower = value.to_ascii_lowercase();
        if name.eq_ignore_ascii_case("List-Id") {
            self.bits |= LIST_ID;
            if self.list_id.is_none() {
                self.list_id = list_id_value(value);
            }
        } else if name.eq_ignore_ascii_case("List-Unsubscribe") {
            if !value.is_empty() {
                self.bits |= LIST_UNSUBSCRIBE;
            }
        } else if name.eq_ignore_ascii_case("List-Post") {
            let refused = lower == "no" || lower.starts_with("no ") || lower.starts_with("no(");
            if !value.is_empty() && !refused {
                self.bits |= LIST_POST;
            }
        } else if name.eq_ignore_ascii_case("Precedence") {
            match lower.as_str() {
                "bulk" | "junk" => self.bits |= PRECEDENCE_BULK,
                "list" => self.bits |= PRECEDENCE_LIST,
                _ => {}
            }
        } else if name.eq_ignore_ascii_case("Auto-Submitted") {
            let kind = lower.split(';').next().unwrap_or("").trim();
            match kind {
                "" | "no" => {}
                "auto-replied" => self.bits |= AUTO_REPLIED,
                _ => self.bits |= AUTO_GENERATED,
            }
        } else if name.eq_ignore_ascii_case("X-Rave-Gmail-Category") {
            if let Some(c) = gmail_category(&lower)
                && self.bits & GMAIL_MASK == 0
            {
                self.bits |= (c.code() + 1) << GMAIL_SHIFT;
            }
        } else if ESP_FIELDS.iter().any(|f| name.eq_ignore_ascii_case(f)) && !value.is_empty() {
            self.bits |= ESP;
        }
    }
}

/// Gmail's category in `bits`, if the header named one.
pub fn gmail(bits: i64) -> Option<Category> {
    match (bits & GMAIL_MASK) >> GMAIL_SHIFT {
        0 => None,
        n => Category::from_code(n - 1),
    }
}

/// A Gmail category as `X-Rave-Gmail-Category` carries it: Gmail's label
/// (`CATEGORY_PROMOTIONS`) or search word (`promotions`); `personal` and
/// `primary` are Primary.
pub fn gmail_category(value: &str) -> Option<Category> {
    let v = value.trim().to_ascii_lowercase();
    let v = v.strip_prefix("category_").unwrap_or(&v);
    match v {
        "personal" | "primary" => Some(Category::Primary),
        other => Category::parse(other).filter(|c| *c != Category::Primary),
    }
}

/// The id of a List-Id value: what is inside the angle brackets (the text
/// before them is a description), else the whole value; lower case.
fn list_id_value(value: &str) -> Option<String> {
    let id = match (value.rfind('<'), value.rfind('>')) {
        (Some(a), Some(b)) if b > a => &value[a + 1..b],
        _ => value,
    };
    let id = id.trim().to_ascii_lowercase();
    if id.is_empty() {
        return None;
    }
    Some(id.chars().take(MAX_LIST_ID).collect())
}

/// The fields of a header block, folded lines joined, up to the blank line.
fn unfolded(text: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    fields
}
