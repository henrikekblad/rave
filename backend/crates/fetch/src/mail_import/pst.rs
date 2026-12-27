//! Outlook data files (.pst) as a mail import's source, read with
//! craft-pst: a page or a block at a time over the file, never the whole of
//! it in memory, with caps on what one item, attachment or listing may take.
//!
//! - Folders: the owner's mail folders (under *Top of Personal Folders*),
//!   their paths from there. Search folders, and folders of contacts,
//!   calendars, tasks, notes and the journal are left out (a later step).
//!   Deleted Items is the Trash (as the file's store says), the Outbox is
//!   not imported (unsent mail), the rest go where an IMAP import puts them.
//! - Items: mail (`IPM.Note…`, meeting requests and answers, `IPM.Post`,
//!   reports such as delivery failures) is imported; other items are counted
//!   as not mail. Unsent items are drafts (not imported).
//! - Each message is written as RFC 5322 again: with the internet headers
//!   Outlook kept (`PidTagTransportMessageHeaders`) when it has them (their
//!   `Content-*` fields go: the body is new), else headers made from its
//!   properties (From, To, Cc, Bcc, Subject, Date, Message-ID, In-Reply-To,
//!   References). The body: the HTML, else the HTML or text of the
//!   compressed RTF (craft-rtf), with the plain text beside it; attachments
//!   by value as files (inline when they have a Content-ID), attached
//!   messages as `message/rfc822` (built the same way, at most
//!   craft-pst's depth), OLE objects as `application/octet-stream`; links to
//!   files elsewhere have nothing to bring.
//! - Read state (`MSGFLAG_READ`), follow-up flags (`\Flagged`), replied
//!   (`\Answered`) and forwarded (`$Forwarded`), the delivery time and
//!   Outlook's categories (as tags) are kept.
//! - Text in a code page (ANSI files) is read in the item's own code page.

use std::collections::HashMap;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use craft_mime::{Boundaries, Entity, File as MimeFile, Mailbox};
use craft_pst::{AttachmentContent, Message, MessageRef, Nid, PropName, PropValue, Properties, Pst, RecipientKind};

use super::mbox::{Marks, Skip};
use super::source::{Item, MailSource, Position, SourceError, Unit};

type Reader = Pst<BufReader<std::fs::File>>;

/// Property ids ([MS-OXPROPS]).
mod prop {
    pub const SUBJECT: u16 = 0x0037;
    pub const CLIENT_SUBMIT_TIME: u16 = 0x0039;
    pub const SENT_REPRESENTING_NAME: u16 = 0x0042;
    pub const SENT_REPRESENTING_EMAIL: u16 = 0x0065;
    pub const TRANSPORT_HEADERS: u16 = 0x007D;
    pub const SENDER_NAME: u16 = 0x0C1A;
    pub const SENDER_EMAIL: u16 = 0x0C1F;
    pub const DELIVERY_TIME: u16 = 0x0E06;
    pub const MESSAGE_FLAGS: u16 = 0x0E07;
    pub const MESSAGE_SIZE: u16 = 0x0E08;
    pub const BODY: u16 = 0x1000;
    pub const RTF_COMPRESSED: u16 = 0x1009;
    pub const BODY_HTML: u16 = 0x1013;
    pub const MESSAGE_ID: u16 = 0x1035;
    pub const REFERENCES: u16 = 0x1039;
    pub const IN_REPLY_TO: u16 = 0x1042;
    pub const LAST_VERB: u16 = 0x1081;
    pub const FLAG_STATUS: u16 = 0x1090;
    pub const INTERNET_CODEPAGE: u16 = 0x3FDE;
    pub const MESSAGE_CODEPAGE: u16 = 0x3FFD;
    pub const SENDER_SMTP: u16 = 0x5D01;
    pub const SENT_REPRESENTING_SMTP: u16 = 0x5D02;
    pub const ATTACHMENT_HIDDEN: u16 = 0x7FFE;
}

const MSGFLAG_READ: i64 = 0x01;
const MSGFLAG_UNSENT: i64 = 0x08;

/// Whether an item of this class is mail.
pub fn is_mail(class: Option<&str>) -> bool {
    let Some(class) = class else { return true };
    let c = class.to_ascii_lowercase();
    let family = |p: &str| c == p || c.starts_with(&format!("{p}."));
    family("ipm.note") || family("ipm.schedule.meeting") || family("ipm.post") || c == "ipm" || c.starts_with("report.")
}

/// An Outlook data file.
pub struct PstSource {
    path: PathBuf,
    units: Vec<Unit>,
    max: usize,
}

fn open(path: &Path, max: usize) -> Result<Reader, SourceError> {
    let file = std::fs::File::open(path)?;
    let limits = craft_pst::Limits { max_attachment_bytes: max as u64, ..craft_pst::Limits::default() };
    let pst = Pst::open_with(BufReader::with_capacity(64 * 1024, file), limits).map_err(|e| SourceError::Bad(format!("Not an Outlook data file this import reads ({e})")))?;
    if pst.password_required() {
        return Err(SourceError::Bad("The Outlook data file has a password; remove it in Outlook first".into()));
    }
    Ok(pst)
}

impl PstSource {
    /// Open the file and list its mail folders.
    pub fn open(path: &Path, max: usize) -> Result<Self, SourceError> {
        let mut pst = open(path, max)?;
        let store = pst.store().map_err(|e| SourceError::Bad(format!("The file's store cannot be read ({e})")))?;
        let tree = pst.walk_folders().map_err(|e| SourceError::Bad(format!("The file's folders cannot be read ({e})")))?;
        let names: HashMap<u32, (String, Option<u32>)> = tree.folders.iter().map(|f| (f.folder.id.0, (f.folder.name.clone(), f.folder.parent.map(|p| p.0)))).collect();
        let top = store.ipm_subtree.map(|n| n.0);
        let mut units = Vec::new();
        for entry in &tree.folders {
            let f = &entry.folder;
            if !entry.in_ipm_subtree || Some(f.id.0) == top || f.kind != craft_pst::FolderKind::Mail {
                continue;
            }
            // The path from below the top folder.
            let mut path = Vec::new();
            let mut at = Some(f.id.0);
            let mut hops = 0;
            while let Some(id) = at.filter(|id| Some(*id) != top) {
                let Some((name, parent)) = names.get(&id) else { break };
                let clean: String = name.replace('/', "_").chars().filter(|c| !c.is_control()).collect();
                path.push(if clean.trim().is_empty() { "_".to_string() } else { clean.trim().to_string() });
                at = *parent;
                hops += 1;
                if hops > 64 {
                    break;
                }
            }
            path.reverse();
            let special = if Some(f.id) == store.deleted_items {
                Some("\\Trash".to_string())
            } else if path.len() == 1 && path[0].eq_ignore_ascii_case("Outbox") {
                Some("\\Drafts".to_string())
            } else {
                None
            };
            units.push(Unit { name: path.join("/"), entry: Some(f.id.0.to_string()), special, bytes: 0, messages: Some(f.content_count) });
        }
        if units.is_empty() {
            return Err(SourceError::Bad("The Outlook data file has no mail folders".into()));
        }
        Ok(PstSource { path: path.to_path_buf(), units, max })
    }
}

impl MailSource for PstSource {
    fn units(&self) -> &[Unit] {
        &self.units
    }

    fn read(&mut self, from: Position, headers_only: bool, wanted: &[bool], emit: &mut dyn FnMut(Item) -> bool) -> Result<(), SourceError> {
        let mut pst = open(&self.path, self.max)?;
        let keywords = pst
            .named_properties()
            .ok()
            .and_then(|m| m.find(&craft_pst::PS_PUBLIC_STRINGS, &PropName::Name("Keywords".into())));
        for (i, unit) in self.units.iter().enumerate().skip(from.unit as usize) {
            let i = i as u32;
            if !wanted.get(i as usize).copied().unwrap_or(true) {
                continue;
            }
            let Some(nid) = unit.entry.as_deref().and_then(|e| e.parse::<u32>().ok()) else { continue };
            let list = match pst.items(Nid(nid)) {
                Ok(l) => l,
                Err(e) => {
                    tracing::warn!(error = %e, "Mail import: a folder of the Outlook file could not be listed");
                    // In the job's failures (under the folder's name), not only in the log.
                    let item = Item {
                        at: Position { unit: i, offset: 0 },
                        next: Position { unit: i + 1, offset: 0 },
                        unreadable: Some("this folder of the Outlook file could not be read; its messages are left out".into()),
                        ..Item::default()
                    };
                    if !emit(item) {
                        return Ok(());
                    }
                    continue;
                }
            };
            let start = if i == from.unit { from.offset as usize } else { 0 };
            for (k, summary) in list.items.iter().enumerate().skip(start) {
                let at = Position { unit: i, offset: k as u64 };
                let next = Position { unit: i, offset: k as u64 + 1 };
                let class = summary.class.clone();
                let mut item = Item { at, next, ..Item::default() };
                if !is_mail(class.as_deref()) {
                    item.marks.skip = Some(Skip::NotMail);
                } else if headers_only {
                    let flags = summary.properties.int(prop::MESSAGE_FLAGS).unwrap_or(0);
                    if flags & MSGFLAG_UNSENT != 0 {
                        item.marks.skip = Some(Skip::Draft);
                    }
                    item.size = summary.properties.int(prop::MESSAGE_SIZE).unwrap_or(0).max(0) as u64;
                } else {
                    match pst.message(&MessageRef::item(summary.id)) {
                        Ok(m) => fill(&mut pst, &m, keywords, self.max, &mut item),
                        Err(e) => item.unreadable = Some(format!("the item could not be read ({e})")),
                    }
                }
                if !emit(item) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// Read one mail item into `item`: its flags, tags, time and the message.
fn fill(pst: &mut Reader, m: &Message, keywords: Option<u16>, max: usize, item: &mut Item) {
    let p = &m.properties;
    let flags = p.int(prop::MESSAGE_FLAGS).unwrap_or(0);
    if flags & MSGFLAG_UNSENT != 0 {
        item.marks.skip = Some(Skip::Draft);
        return;
    }
    let mut marks = Marks::default();
    if flags & MSGFLAG_READ != 0 {
        marks.flags.push("\\Seen");
    }
    if p.int(prop::FLAG_STATUS) == Some(2) {
        marks.flags.push("\\Flagged");
    }
    match p.int(prop::LAST_VERB) {
        Some(102 | 103) => marks.flags.push("\\Answered"),
        Some(104) => marks.keywords.push("$Forwarded".into()),
        _ => {}
    }
    item.marks = marks;
    if let Some(PropValue::MultiString(v)) = keywords.and_then(|k| p.get(k)) {
        item.tags = v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 100).take(20).collect();
    }
    item.date = p.time(prop::DELIVERY_TIME).or_else(|| p.time(prop::CLIENT_SUBMIT_TIME)).and_then(filetime);
    match build(pst, m, max, 0) {
        Ok(raw) => {
            item.size = raw.len() as u64;
            if raw.len() > max {
                item.too_large = true;
            } else {
                item.raw = raw;
            }
        }
        Err(Built::TooLarge(size)) => {
            item.size = size;
            item.too_large = true;
        }
        Err(Built::Failed(why)) => item.unreadable = Some(why),
    }
}

/// A FILETIME (100 ns since 1601) as a time in UTC.
pub fn filetime(t: u64) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    const EPOCH_DIFF: i64 = 11_644_473_600;
    let secs = (t / 10_000_000) as i64 - EPOCH_DIFF;
    let utc = chrono::DateTime::from_timestamp(secs, 0)?;
    Some(utc.fixed_offset())
}

/// Why a message could not be written.
#[derive(Debug)]
enum Built {
    TooLarge(u64),
    Failed(String),
}

/// A text property in the item's code page.
fn text(p: &Properties, id: u16) -> Option<String> {
    match p.get(id)? {
        PropValue::String(s) => Some(s.clone()),
        PropValue::String8(b) => Some(decode8(p, b)),
        _ => None,
    }
}

fn decode8(p: &Properties, b: &[u8]) -> String {
    let label = p.int(prop::INTERNET_CODEPAGE).or_else(|| p.int(prop::MESSAGE_CODEPAGE)).and_then(craft_mime::charset::code_page_label).unwrap_or("windows-1252");
    craft_mime::charset::decode(b, label)
}

/// A property that may be stored on its own (larger than craft-pst reads with the rest).
fn value(pst: &mut Reader, m: &Message, id: u16, max: usize) -> Result<Option<PropValue>, Built> {
    match m.properties.get(id) {
        Some(PropValue::Large { size }) => {
            if *size > max as u64 {
                return Err(Built::TooLarge(*size));
            }
            pst.read_property(&m.id, id, max as u64).map_err(|e| Built::Failed(format!("a large property could not be read ({e})")))
        }
        Some(v) => Ok(Some(v.clone())),
        None => Ok(None),
    }
}

fn value_text(pst: &mut Reader, m: &Message, id: u16, max: usize) -> Result<Option<String>, Built> {
    Ok(match value(pst, m, id, max)? {
        Some(PropValue::String(s)) => Some(s),
        Some(PropValue::String8(b)) => Some(decode8(&m.properties, &b)),
        Some(PropValue::Binary(b)) => Some(decode8(&m.properties, &b)),
        _ => None,
    })
}

/// An address as a mailbox: the SMTP address when there is one (an
/// Exchange `EX` address is not one).
fn mailbox(name: Option<String>, address: Option<String>) -> Option<Mailbox> {
    let address = address.filter(|a| a.contains('@') && !a.starts_with('/'))?;
    Some(Mailbox { name: name.unwrap_or_default(), email: address })
}

/// The header fields that the new body replaces.
fn content_field(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("content-") || n == "mime-version"
}

/// Write one message (or an attached one, `depth` > 0) as RFC 5322 bytes.
fn build(pst: &mut Reader, m: &Message, max: usize, depth: usize) -> Result<Vec<u8>, Built> {
    let p = &m.properties;
    let mut headers: Vec<(String, String)> = Vec::new();
    let transport = value_text(pst, m, prop::TRANSPORT_HEADERS, max)?.filter(|h| h.contains(':'));
    if let Some(t) = &transport {
        let (h, _) = craft_mime::split_headers(t.as_bytes(), true, &craft_mime::Limits::default());
        for f in h.0 {
            if !content_field(&f.name) {
                headers.push((f.name, f.value));
            }
        }
    } else {
        let from = mailbox(text(p, prop::SENT_REPRESENTING_NAME), text(p, prop::SENT_REPRESENTING_SMTP).or_else(|| text(p, prop::SENT_REPRESENTING_EMAIL)))
            .or_else(|| mailbox(text(p, prop::SENDER_NAME), text(p, prop::SENDER_SMTP).or_else(|| text(p, prop::SENDER_EMAIL))));
        if let Some(from) = from {
            headers.push(("From".into(), craft_mime::format_address_list(&[from])));
        }
        let mut lists: [(&str, Vec<Mailbox>); 3] = [("To", Vec::new()), ("Cc", Vec::new()), ("Bcc", Vec::new())];
        for r in &m.recipients {
            let slot = match r.kind() {
                RecipientKind::To => 0,
                RecipientKind::Cc => 1,
                RecipientKind::Bcc => 2,
                _ => continue,
            };
            let name = text(&r.properties, 0x3001);
            if let Some(mb) = mailbox(name, r.address()) {
                lists[slot].1.push(mb);
            }
        }
        for (name, list) in &lists {
            if !list.is_empty() {
                headers.push((name.to_string(), craft_mime::format_address_list(list)));
            }
        }
        if let Some(s) = text(p, prop::SUBJECT) {
            // A subject may start with Outlook's normalisation marker (0x01, n).
            let s = match s.as_bytes() {
                [1, _, ..] => s.chars().skip(2).collect(),
                _ => s,
            };
            headers.push(("Subject".into(), craft_mime::encode_unstructured("Subject", &s)));
        }
        if let Some(date) = p.time(prop::CLIENT_SUBMIT_TIME).or_else(|| p.time(prop::DELIVERY_TIME)).and_then(filetime) {
            headers.push(("Date".into(), date.to_rfc2822()));
        }
        for (id, name) in [(prop::MESSAGE_ID, "Message-ID"), (prop::IN_REPLY_TO, "In-Reply-To"), (prop::REFERENCES, "References")] {
            // Ids only: no control characters (a CR or LF would start another field).
            if let Some(v) = text(p, id).map(|v| v.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()).filter(|v| !v.is_empty()) {
                headers.push((name.into(), v));
            }
        }
    }

    // The body: HTML (stored, or kept in the rich text), then plain text.
    let mut html = match value(pst, m, prop::BODY_HTML, max)? {
        Some(PropValue::Binary(b)) => Some(decode8(p, &b)),
        Some(PropValue::String(s)) => Some(s),
        Some(PropValue::String8(b)) => Some(decode8(p, &b)),
        _ => None,
    };
    let plain = value_text(pst, m, prop::BODY, max)?;
    if html.is_none()
        && let Some(PropValue::Binary(rtf)) = value(pst, m, prop::RTF_COMPRESSED, max)?
        && let Ok(raw) = craft_rtf::outlook::decompress_rtf(&rtf, max)
        && let Ok(Some((h, _))) = craft_rtf::outlook::rtf_html(&raw, max)
    {
        html = Some(h);
    }
    let mut boundaries = Boundaries::new("=_rave_");
    let text_part = Entity::text("plain", plain.as_deref().unwrap_or(""));
    let body = match html {
        Some(h) if plain.is_some() => Entity::multipart("alternative", &[], &[text_part, Entity::text("html", &h)], &mut boundaries),
        Some(h) => Entity::text("html", &h),
        None => text_part,
    };

    // Attachments.
    let mut parts = Vec::new();
    let mut total = body.content.len();
    for a in &m.attachments {
        if a.properties.bool(prop::ATTACHMENT_HIDDEN) == Some(true) && a.content_id.is_none() {
            continue;
        }
        let name = a.file_name.clone().unwrap_or_default();
        let entity = match &a.content {
            AttachmentContent::Data { size } | AttachmentContent::Object { size } => {
                if (*size as usize).saturating_add(total) > max {
                    return Err(Built::TooLarge(*size + total as u64));
                }
                let data = pst.attachment_bytes(&a.id).map_err(|e| Built::Failed(format!("an attachment could not be read ({e})")))?;
                let mime = match &a.content {
                    AttachmentContent::Object { .. } => "application/octet-stream".to_string(),
                    _ => a.mime_type.clone().filter(|t| t.contains('/')).unwrap_or_else(|| crate::files::kinds::mime_for(&name, None).to_string()),
                };
                let cid = a.content_id.clone().unwrap_or_default();
                let cid = cid.trim().trim_start_matches('<').trim_end_matches('>');
                Entity::file(&MimeFile { media_type: &mime, name: &name, inline: !cid.is_empty(), content_id: cid, data: &data })
            }
            AttachmentContent::Message(child) => {
                if depth >= 8 {
                    continue;
                }
                let inner = pst.message(child).map_err(|e| Built::Failed(format!("an attached message could not be read ({e})")))?;
                let bytes = build(pst, &inner, max.saturating_sub(total), depth + 1)?;
                let name = if name.is_empty() { text(&inner.properties, prop::SUBJECT).map(|s| format!("{s}.eml")).unwrap_or_default() } else { name };
                Entity::file(&MimeFile { media_type: "message/rfc822", name: &name, inline: false, content_id: "", data: &bytes })
            }
            AttachmentContent::None | AttachmentContent::MessageTooDeep => continue,
        };
        total = total.saturating_add(entity.content.len());
        if total > max {
            return Err(Built::TooLarge(total as u64));
        }
        parts.push(entity);
    }
    let body = if parts.is_empty() {
        body
    } else {
        let mut all = vec![body];
        all.extend(parts);
        Entity::multipart("mixed", &[], &all, &mut boundaries)
    };
    let refs: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    Ok(craft_mime::write_message(&refs, &body))
}
