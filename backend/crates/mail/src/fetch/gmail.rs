//! Gmail's side of "Import the whole account" (`import`): where a message of
//! All Mail goes here, which tags it gets, and the headers that keep its
//! labels and ids.
//!
//! - `\Draft` → not imported (drafts at the source are not final mail).
//! - `\Inbox` → INBOX here, unless Gmail filed it under a category
//!   (Promotions, Social, Updates, Forums): those go to Archive, tagged with
//!   the category, or the Inbox here would get every newsletter of the years.
//! - `\Sent` (and not `\Inbox`) → Sent here. Both → INBOX (one's replies to
//!   oneself, mail sent to a list one is on).
//! - Everything else → Archive here.
//! - User labels (decoded from modified UTF-7; nested ones keep their full
//!   name, `Work/Clients`) become Rave tags; `\Important` and unknown system
//!   labels are dropped, `\Starred` is the `\Flagged` flag.
//! - Every imported message gets `X-Gmail-Labels:` (Takeout's form),
//!   `X-GM-MSGID:` and `X-GM-THRID:` at the top, so labels and threads can be
//!   rebuilt later without downloading again (Dovecot keeps only 26 keywords
//!   per folder in file names; the headers stay with the message).

use super::remote::RemoteMeta;

/// Gmail's inbox categories: the `X-GM-RAW` search word and the tag name.
pub const CATEGORIES: [(&str, &str); 4] = [("promotions", "Promotions"), ("social", "Social"), ("updates", "Updates"), ("forums", "Forums")];

/// Where a message goes here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Inbox,
    Sent,
    Archive,
    /// A draft: not imported.
    Skip,
}

/// What the import does with one message.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    pub place: Place,
    /// Tag names (user labels and the category), each once.
    pub tags: Vec<String>,
    /// `\Seen`, `\Flagged`, `\Answered`.
    pub flags: Vec<&'static str>,
    /// For `X-Gmail-Labels:`: system labels by Takeout's names, then the
    /// category, then user labels.
    pub labels: Vec<String>,
}

/// The name of a system label (`\Inbox` → `Inbox`); `None` for user labels
/// and for system labels Rave does not know (dropped).
fn system_label(raw: &str) -> Option<Option<&'static str>> {
    let rest = raw.strip_prefix('\\')?;
    Some(match rest.to_ascii_lowercase().as_str() {
        "inbox" => Some("Inbox"),
        "sent" => Some("Sent"),
        "draft" | "drafts" => Some("Draft"),
        "important" => Some("Important"),
        "starred" => Some("Starred"),
        "trash" => Some("Trash"),
        "spam" | "junk" => Some("Spam"),
        _ => None,
    })
}

/// A user label as text: modified UTF-7 decoded, control characters dropped.
pub fn decode_label(raw: &str) -> String {
    let decoded = if raw.contains('&') { crate::imap_utf7::decode(raw) } else { raw.to_string() };
    decoded.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}

/// Map a message from its labels, flags and the categories it is in.
pub fn map_message(raw_labels: &[String], flags: &[String], categories: &[&str]) -> Mapping {
    let mut system: Vec<&'static str> = Vec::new();
    let mut user: Vec<String> = Vec::new();
    for raw in raw_labels {
        match system_label(raw) {
            Some(Some(name)) => {
                if !system.contains(&name) {
                    system.push(name);
                }
            }
            Some(None) => {}
            None => {
                let name = decode_label(raw);
                if !name.is_empty() && !user.iter().any(|u| u.to_lowercase() == name.to_lowercase()) {
                    user.push(name);
                }
            }
        }
    }
    let has = |n: &str| system.contains(&n);
    let place = if has("Draft") {
        Place::Skip
    } else if has("Inbox") && categories.is_empty() {
        Place::Inbox
    } else if has("Inbox") {
        Place::Archive
    } else if has("Sent") {
        Place::Sent
    } else {
        Place::Archive
    };
    let mut flags: Vec<&'static str> = ["\\Seen", "\\Flagged", "\\Answered"]
        .into_iter()
        .filter(|f| flags.iter().any(|g| g.eq_ignore_ascii_case(f)))
        .collect();
    if has("Starred") && !flags.contains(&"\\Flagged") {
        flags.push("\\Flagged");
    }
    let mut tags: Vec<String> = Vec::new();
    for t in categories.iter().map(|c| c.to_string()).chain(user.iter().cloned()) {
        if !tags.iter().any(|x| x.to_lowercase() == t.to_lowercase()) {
            tags.push(t);
        }
    }
    let labels = system
        .iter()
        .map(|s| s.to_string())
        .chain(categories.iter().map(|c| format!("Category {c}")))
        .chain(user)
        .collect();
    Mapping { place, tags, flags, labels }
}

/// One label in `X-Gmail-Labels:`, quoted when it holds a comma or a quote.
fn label_token(label: &str) -> String {
    let clean: String = label.chars().filter(|c| !c.is_control()).collect();
    if clean.contains([',', '"']) {
        format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        clean
    }
}

/// The header lines added at the top of an imported message: where it came
/// from, its labels (folded at commas), and Gmail's ids.
pub fn import_headers(account_name: &str, labels: &[String], msgid: Option<u64>, thrid: Option<u64>) -> Vec<u8> {
    let mut out = crate::headers::fetched_from_header(account_name);
    if !labels.is_empty() {
        let mut line = String::from("X-Gmail-Labels: ");
        let mut width = line.len();
        for (i, label) in labels.iter().enumerate() {
            let token = label_token(label);
            if i > 0 {
                line.push(',');
                width += 1;
                if width + token.len() > 76 {
                    line.push_str("\r\n ");
                    width = 1;
                }
            }
            width += token.len();
            line.push_str(&token);
        }
        line.push_str("\r\n");
        out.extend(line.into_bytes());
    }
    if let Some(id) = msgid {
        out.extend(format!("X-GM-MSGID: {id}\r\n").into_bytes());
    }
    if let Some(id) = thrid {
        out.extend(format!("X-GM-THRID: {id}\r\n").into_bytes());
    }
    out
}

/// Labels for a message whose X-GM-LABELS could not be read (`import`
/// falls back to one search per system label): `found` are those it is in.
pub fn fallback_labels(found: &[&str]) -> Vec<String> {
    found.iter().map(|s| format!("\\{s}")).collect()
}

/// The system labels the fallback searches for, in IMAP form without the backslash.
pub const FALLBACK_LABELS: [&str; 4] = ["Inbox", "Sent", "Draft", "Starred"];

/// The message key of a Gmail message in the ledger.
pub fn ledger_key(msgid: Option<u64>, uid_validity: u32, uid: u32) -> String {
    match msgid {
        Some(id) => format!("gm:{id}"),
        None => format!("gmuid:{uid_validity}:{uid}"),
    }
}

/// Whether a message (by its meta) has a Message-ID usable for lookups.
pub fn message_id(meta: &RemoteMeta) -> Option<&str> {
    meta.message_id.as_deref().filter(|m| m.len() > 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn placement_by_labels() {
        let none: &[&str] = &[];
        assert_eq!(map_message(&labels(&["\\Inbox"]), &[], none).place, Place::Inbox);
        assert_eq!(map_message(&labels(&["\\Sent"]), &[], none).place, Place::Sent);
        assert_eq!(map_message(&labels(&["\\Inbox", "\\Sent"]), &[], none).place, Place::Inbox, "both: INBOX");
        assert_eq!(map_message(&labels(&["\\Draft"]), &[], none).place, Place::Skip);
        assert_eq!(map_message(&labels(&["\\Draft", "\\Inbox"]), &[], none).place, Place::Skip);
        assert_eq!(map_message(&labels(&["Work"]), &[], none).place, Place::Archive);
        assert_eq!(map_message(&[], &[], none).place, Place::Archive, "archived without labels");
        assert_eq!(map_message(&labels(&["\\Important"]), &[], none).place, Place::Archive);
    }

    #[test]
    fn categories_leave_the_inbox_tagged() {
        let m = map_message(&labels(&["\\Inbox", "Kvitton"]), &[], &["Promotions"]);
        assert_eq!(m.place, Place::Archive);
        assert_eq!(m.tags, vec!["Promotions".to_string(), "Kvitton".to_string()]);
        assert_eq!(m.labels, vec!["Inbox", "Category Promotions", "Kvitton"]);
        // Already archived: stays in Archive, still tagged.
        assert_eq!(map_message(&[], &[], &["Social"]).tags, vec!["Social".to_string()]);
    }

    #[test]
    fn labels_become_tags_and_flags_carry_over() {
        // "Räkningar" and "Jobb/Kunder åäö" in modified UTF-7; \Important and an
        // unknown system label are dropped; \Starred is \Flagged.
        let raw = labels(&["R&AOQ-kningar", "Jobb/Kunder &AOUA5AD2-", "\\Important", "\\Muted", "\\Starred", "r&AOQ-kningar"]);
        let m = map_message(&raw, &["\\Seen".into(), "$NotPhishing".into()], &[]);
        assert_eq!(m.tags, vec!["Räkningar".to_string(), "Jobb/Kunder åäö".to_string()]);
        assert_eq!(m.flags, vec!["\\Seen", "\\Flagged"]);
        assert_eq!(m.labels, vec!["Important", "Starred", "Räkningar", "Jobb/Kunder åäö"]);
        let m = map_message(&labels(&["\\Inbox"]), &["\\Answered".into(), "\\Flagged".into()], &[]);
        assert_eq!(m.flags, vec!["\\Flagged", "\\Answered"]);
        assert!(m.tags.is_empty());
    }

    #[test]
    fn headers_keep_labels_and_ids() {
        let h = String::from_utf8(import_headers("Gmail", &labels(&["Inbox", "a,b", "Räkningar"]), Some(1_786_000_000_000_000_001), Some(42))).unwrap();
        assert_eq!(
            h,
            "X-Rave-Fetched-From: Gmail\r\nX-Gmail-Labels: Inbox,\"a,b\",Räkningar\r\nX-GM-MSGID: 1786000000000000001\r\nX-GM-THRID: 42\r\n"
        );
        // Many labels: folded at commas, every line short.
        let many: Vec<String> = (0..30).map(|i| format!("Label number {i}")).collect();
        let h = String::from_utf8(import_headers("Gmail", &many, None, None)).unwrap();
        assert!(h.lines().all(|l| l.len() <= 80), "{h}");
        assert!(h.contains("\r\n Label number"));
        // A label cannot break out of its header.
        let h = String::from_utf8(import_headers("G", &labels(&["x\r\nBcc: evil@example.com"]), None, None)).unwrap();
        assert_eq!(h.matches("\r\n").count(), 2);
        assert_eq!(import_headers("G", &[], None, None), b"X-Rave-Fetched-From: G\r\n".to_vec());
    }

    #[test]
    fn ledger_keys() {
        assert_eq!(ledger_key(Some(7), 1, 2), "gm:7");
        assert_eq!(ledger_key(None, 1, 2), "gmuid:1:2");
    }
}
