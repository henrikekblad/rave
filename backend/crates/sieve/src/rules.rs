//! A mail filter rule as Rave keeps it (the server's `db::filters` stores
//! and evaluates them) and the values the Sieve code shares with the server.
//! Paths in the field docs (`crate::…`) are the server's: the docs are
//! also the generated TypeScript types' and stay as they were.

use serde::{Deserialize, Serialize};

/// The action type *Save attachments to Files* (the server's
/// `files::filter_save::ACTION`): Rave runs it itself, Sieve cannot.
pub const SAVE_FILES_ACTION: &str = "save_files";

/// The action type *Notify a webhook* (the server's `webhooks::filtered`):
/// the matching message's sender and subject go to one of the user's
/// webhooks as a `message.filtered` event. Rave runs it itself, Sieve cannot.
pub const NOTIFY_WEBHOOK_ACTION: &str = "notify_webhook";

/// The actions Rave runs itself, also for a rule the mail server's Sieve
/// runs (the rule's other actions still go to the server).
pub const RAVE_ACTIONS: &[&str] = &[SAVE_FILES_ACTION, NOTIFY_WEBHOOK_ACTION];

/// `Yes` when the scanner took the message for spam, else `No` (the
/// server's `fetch::spam_scan` writes it; the condition "Marked as spam"
/// reads it).
pub const SPAM_HEADER: &str = "X-Rave-Spam";
/// The value of [`SPAM_HEADER`] for spam.
pub const SPAM_YES: &str = "Yes";

/// A single condition within a filter rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FilterCondition {
    /// Message field to inspect:
    /// "from" | "to" | "cc" | "subject" | "body" | "subject_or_body" |
    /// "has_attachment" | "is_reply" | "marked_spam" | "size"
    /// ("marked_spam": the `X-Rave-Spam: Yes` header a spam scanner wrote,
    /// see `crate::fetch::spam_scan`)
    pub field: String,
    /// Comparison operator:
    /// String fields: "contains" | "not_contains" | "equals" | "not_equals"
    ///   | "starts_with" | "ends_with" | "matches_regex"
    /// Boolean fields (has_attachment, is_reply, marked_spam): operator ignored - presence check only.
    /// Numeric field (size): "greater_than" | "less_than" (value in bytes)
    pub op: String,
    /// Value to match against. Empty for boolean fields.
    pub value: String,
}

/// A single action to take when a rule matches.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FilterAction {
    /// "move" | "tag" | "mark_read" | "mark_starred" | "delete" | "forward"
    /// | "save_files" | "notify_webhook"
    pub action_type: String,
    /// - move: target folder name
    /// - tag: tag id
    /// - forward: destination email address
    /// - save_files: its options as JSON (`crate::files::filter_save::SaveFilesOptions`)
    /// - notify_webhook: the id of one of the user's webhooks (`wh_…`)
    /// - mark_read / mark_starred / delete: null
    pub action_value: Option<String>,
}

/// A complete filter rule row.
#[derive(Debug, Clone, Serialize)]
pub struct FilterRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Lower number = evaluated first.
    pub priority: i64,
    pub conditions: Vec<FilterCondition>,
    /// Whether conditions are ANDed ("all") or ORed ("any").
    pub match_mode: String,
    /// Actions to execute in order when the rule matches.
    pub actions: Vec<FilterAction>,
    /// When true, no further rules are evaluated after this one matches.
    pub stop_processing: bool,
    pub created_at: String,
    pub updated_at: String,
    /// Server-side Sieve mode only: the rule's Sieve text when it uses features the
    /// rule editor cannot represent. Such rules are shown and edited as text, kept
    /// unchanged otherwise, and never evaluated locally.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    /// Made by an AI agent (MCP `filters.write`): agents may change or delete
    /// only these. In server-side Sieve mode the mark is a `# rave:agent`
    /// comment before the rule.
    pub agent: bool,
    /// Server-side Sieve mode only: a hash of the rule's text in the script.
    /// Its id is its place in the script, which other edits shift; a change
    /// or delete that gives the version is refused when the rule at that
    /// place is no longer this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}
