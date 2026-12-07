//! vCards (RFC 6350, and 2426's 3.0) of CardDAV address books: what Rave
//! reads of them, surgical edits and new cards.
//!
//! - **Reading** ([`parse`]): the first `VCARD` of an object; its name (`FN`,
//!   else `N`), addresses (`EMAIL`, the preferred one first), phones (`TEL`),
//!   the first `ORG` component, `NOTE` and `UID`. Folded lines are unfolded,
//!   values unescaped. Addresses and phones have their kinds: the `TYPE`s Rave
//!   knows (`HOME`, `WORK`, `CELL`/`IPHONE`, `MAIN`, `FAX`, `PAGER`; vCard
//!   2.1's bare `;CELL` too) and their group's `X-ABLABEL` (Apple's own
//!   labels, `_$!<Mobile>!$_`, read as types, others kept as the label).
//! - **Photos** (`PHOTO`, the first one that is an image Rave shows): inline
//!   base64 (vCard 3.0's `ENCODING=b`, 2.1's `BASE64`, 4.0's `data:` URIs),
//!   JPEG, PNG, GIF or WebP by their first bytes, at most [`MAX_PHOTO_BYTES`].
//!   Photos at a URL are not fetched (the server would see when a contact is
//!   looked at).
//! - **Edits** ([`edit`]) touch only what changed: `FN` and `N` for the name,
//!   `EMAIL` and `TEL` lines (lines whose value and kind stay are kept as
//!   written, with their groups and other parameters; new ones and ones of
//!   another kind are written where the first one was, a label in a new
//!   `itemN` group; the label of a line not kept goes with it), `ORG`,
//!   `NOTE`, and `REV`. Everything else (photos, postal
//!   addresses, birthdays, other apps' X- properties, other cards in the
//!   object) stays as the server sent it.
//! - **New cards** ([`new_card`]) are vCard 3.0, which every CardDAV server
//!   accepts, with `PRODID:-//Rave//EN` and the given `UID`.
//! - Lines written are folded at 75 octets, on character boundaries, with CRLF.

use std::collections::HashSet;

pub use crate::db::contacts::{Entry, Kind};

/// What Rave reads of a vCard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    pub uid: Option<String>,
    pub fields: Fields,
    pub photo: Option<Photo>,
}

/// Largest photo shown.
pub const MAX_PHOTO_BYTES: usize = 1024 * 1024;

/// A contact's photo, as the card holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    /// `image/jpeg`, `image/png`, `image/gif` or `image/webp`, from its first bytes.
    pub mime: &'static str,
    pub data: Vec<u8>,
}

impl Photo {
    /// Changes with the photo (part of its URL, so a browser may keep it).
    pub fn version(&self) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(&self.data).iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// An image type Rave shows, from its first bytes (never SVG).
fn image_type(data: &[u8]) -> Option<&'static str> {
    match data {
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// The photo of a `PHOTO` line, when it is inline and an image Rave shows.
fn photo_of(l: &Line) -> Option<Photo> {
    use base64::Engine;
    let value = l.value.trim();
    let encoded = if let Some(rest) = value.strip_prefix("data:").or_else(|| value.strip_prefix("DATA:")) {
        let (head, data) = rest.split_once(',')?;
        if !head.to_ascii_lowercase().ends_with(";base64") {
            return None;
        }
        data
    } else if l.params.iter().any(|p| p == "ENCODING=B" || p == "ENCODING=BASE64" || p == "BASE64") {
        value
    } else {
        return None;
    };
    let clean: String = encoded.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() > MAX_PHOTO_BYTES / 3 * 4 + 4 {
        return None;
    }
    let engine = base64::engine::general_purpose::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let data = engine.decode(clean.as_bytes()).ok()?;
    let mime = image_type(&data)?;
    (data.len() <= MAX_PHOTO_BYTES).then_some(Photo { mime, data })
}

/// The parts of a contact Rave shows and changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    pub name: String,
    /// The preferred address first.
    pub emails: Vec<Entry>,
    pub phones: Vec<Entry>,
    pub company: String,
    pub notes: String,
}

impl Fields {
    /// Trimmed, empty entries and repeated addresses (case-insensitive) dropped.
    pub fn cleaned(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.company = self.company.trim().to_string();
        self.notes = self.notes.trim().to_string();
        let tidy = |e: Entry| Entry { value: e.value.trim().to_string(), kind: e.kind.cleaned() };
        let mut seen = HashSet::new();
        self.emails = self.emails.into_iter().map(tidy).filter(|e| !e.value.is_empty() && seen.insert(e.value.to_lowercase())).collect();
        let mut seen = HashSet::new();
        self.phones = self.phones.into_iter().map(tidy).filter(|p| !p.value.is_empty() && seen.insert(p.value.clone())).collect();
        self
    }
}

/// One content line, unfolded.
#[derive(Debug, Clone)]
struct Line {
    /// As it came (unfolded), written back unchanged unless replaced.
    text: String,
    /// Upper-case group (`ITEM1` of `item1.EMAIL`), or empty.
    group: String,
    /// Upper-case property name without its group.
    name: String,
    /// Upper-case parameters (`TYPE=WORK,PREF`), raw.
    params: Vec<String>,
    value: String,
}

fn unfold(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in raw.split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        if (l.starts_with(' ') || l.starts_with('\t')) && !out.is_empty() {
            out.last_mut().unwrap().push_str(&l[1..]);
        } else {
            out.push(l.to_string());
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// Split at the first `:` outside a quoted parameter value.
fn split_line(text: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some((&text[..i], &text[i + 1..])),
            _ => {}
        }
    }
    None
}

fn read_line(text: &str) -> Line {
    let Some((head, value)) = split_line(text) else {
        return Line { text: text.to_string(), group: String::new(), name: String::new(), params: Vec::new(), value: String::new() };
    };
    let mut parts = head.split(';');
    let full = parts.next().unwrap_or_default();
    let (group, name) = full.rsplit_once('.').unwrap_or(("", full));
    Line {
        text: text.to_string(),
        group: group.to_ascii_uppercase(),
        name: name.to_ascii_uppercase(),
        params: parts.map(|p| p.to_ascii_uppercase()).collect(),
        value: value.to_string(),
    }
}

/// A text value unescaped (`\n`, `\,`, `\;`, `\\`).
pub fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// A text value escaped for writing.
pub fn escape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// The components of a structured value (split at unescaped `;`), unescaped.
fn components(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                cur.push('\\');
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ';' => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|c| unescape(&c)).collect()
}

fn is_pref(l: &Line) -> bool {
    l.params.iter().any(|p| {
        let p = p.trim();
        p == "PREF" || p.starts_with("PREF=") || p.strip_prefix("TYPE=").is_some_and(|t| t.split(',').any(|t| t.trim_matches('"') == "PREF"))
    })
}

/// An address as written in a vCard (`mailto:` of vCard 4 URIs dropped).
fn address(v: &str) -> String {
    let v = unescape(v.trim());
    v.strip_prefix("mailto:").or_else(|| v.strip_prefix("MAILTO:")).unwrap_or(&v).trim().to_string()
}

/// A phone number as written (`tel:` URIs of vCard 4 read as the number).
fn phone(v: &str) -> String {
    let v = unescape(v.trim());
    v.strip_prefix("tel:").unwrap_or(&v).trim().to_string()
}

/// Apple's own labels (`_$!<Mobile>!$_`) as types; `None`: not one of them.
fn apple_label(v: &str) -> Option<&'static [&'static str]> {
    let inner = v.strip_prefix("_$!<")?.strip_suffix(">!$_")?;
    Some(match inner.to_ascii_lowercase().as_str() {
        "mobile" | "iphone" => &["cell"],
        "home" => &["home"],
        "work" => &["work"],
        "main" => &["main"],
        "homefax" => &["home", "fax"],
        "workfax" => &["work", "fax"],
        "otherfax" => &["fax"],
        "pager" => &["pager"],
        _ => &[],
    })
}

/// The kind of an `EMAIL` or `TEL` line of `body`: its types (`TYPE=a,b`,
/// repeated, or bare as in vCard 2.1) and its group's label.
fn kind_of(l: &Line, body: &[Line]) -> Kind {
    let mut types: Vec<String> = Vec::new();
    for p in &l.params {
        let list = match p.split_once('=') {
            Some(("TYPE", v)) => v,
            Some(_) => continue,
            None => p.as_str(),
        };
        for t in list.split(',') {
            match t.trim().trim_matches('"').to_ascii_lowercase().as_str() {
                "iphone" | "mobile" => types.push("cell".into()),
                t => types.push(t.to_string()),
            }
        }
    }
    let mut label = String::new();
    if let Some(x) = (!l.group.is_empty()).then(|| body.iter().find(|o| o.group == l.group && o.name == "X-ABLABEL")).flatten() {
        let v = unescape(x.value.trim());
        match apple_label(&v) {
            Some(known) => types.extend(known.iter().map(|t| t.to_string())),
            None => label = v,
        }
    }
    Kind { types, label }.cleaned()
}

/// The lines of the first VCARD: (start, end) indexes, END excluded.
fn first_card(lines: &[Line]) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| l.name == "BEGIN" && l.value.trim().eq_ignore_ascii_case("VCARD"))?;
    let end = lines[start + 1..].iter().position(|l| l.name == "END" && l.value.trim().eq_ignore_ascii_case("VCARD"))? + start + 1;
    Some((start, end))
}

fn read_card(lines: &[Line]) -> Card {
    let mut card = Card::default();
    let mut n_name = String::new();
    let mut emails: Vec<(bool, Entry)> = Vec::new();
    for l in lines {
        match l.name.as_str() {
            "FN" if card.fields.name.is_empty() => card.fields.name = unescape(l.value.trim()).trim().to_string(),
            "N" if n_name.is_empty() => {
                let c = components(&l.value);
                let (family, given) = (c.first().map(|s| s.trim()).unwrap_or(""), c.get(1).map(|s| s.trim()).unwrap_or(""));
                n_name = format!("{given} {family}").trim().to_string();
            }
            "EMAIL" => {
                let a = address(&l.value);
                if !a.is_empty() {
                    emails.push((is_pref(l), Entry { value: a, kind: kind_of(l, lines) }));
                }
            }
            "TEL" => {
                let p = phone(&l.value);
                if !p.is_empty() {
                    card.fields.phones.push(Entry { value: p, kind: kind_of(l, lines) });
                }
            }
            "ORG" if card.fields.company.is_empty() => card.fields.company = components(&l.value).into_iter().next().unwrap_or_default().trim().to_string(),
            "NOTE" if card.fields.notes.is_empty() => card.fields.notes = unescape(&l.value).trim().to_string(),
            "PHOTO" if card.photo.is_none() => card.photo = photo_of(l),
            "UID" if card.uid.is_none() => card.uid = Some(unescape(l.value.trim())).filter(|u| !u.is_empty()),
            _ => {}
        }
    }
    if card.fields.name.is_empty() {
        card.fields.name = n_name;
    }
    // The preferred address first, the others in their order.
    emails.sort_by_key(|(pref, _)| !*pref);
    card.fields.emails = emails.into_iter().map(|(_, a)| a).collect();
    card.fields = std::mem::take(&mut card.fields).cleaned();
    card
}

/// What Rave reads of the first vCard in `raw`; `None`: there is none.
pub fn parse(raw: &str) -> Option<Card> {
    let lines: Vec<Line> = unfold(raw).iter().map(|l| read_line(l)).collect();
    let (start, end) = first_card(&lines)?;
    Some(read_card(&lines[start + 1..end]))
}

/// Whether `raw` holds a vCard (a GET's body, before it is stored).
pub fn looks_like_vcard(raw: &str) -> bool {
    parse(raw).is_some()
}

/// A content line folded at 75 octets (continuations start with a space).
fn fold(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + line.len() / 74 * 3);
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out
}

fn join(lines: &[String]) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(&fold(l));
        out.push_str("\r\n");
    }
    out
}

/// `N` from a full name: the last word the family name, the rest given names.
fn n_value(name: &str) -> String {
    let name = name.trim();
    match name.rsplit_once(char::is_whitespace) {
        Some((given, family)) => format!("{};{};;;", escape(family.trim()), escape(given.trim())),
        None => format!("{};;;;", escape(name)),
    }
}

/// `REV` now, as vCard 3.0 and 4.0 both read it.
fn rev(now: chrono::DateTime<chrono::Utc>) -> String {
    format!("REV:{}", now.format("%Y%m%dT%H%M%SZ"))
}

/// A parameter list without any preference (`PREF`, `PREF=n`, `TYPE=...,pref`).
fn without_pref(text: &str) -> String {
    let Some((head, value)) = split_line(text) else { return text.to_string() };
    let mut parts = head.split(';');
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        let upper = p.to_ascii_uppercase();
        if upper == "PREF" || upper.starts_with("PREF=") {
            continue;
        }
        if p.len() >= 5 && p.is_char_boundary(5) && p[..5].eq_ignore_ascii_case("TYPE=") {
            let kept: Vec<&str> = p[5..].split(',').filter(|t| !t.trim_matches('"').eq_ignore_ascii_case("pref")).collect();
            if kept.is_empty() {
                continue;
            }
            out.push(';');
            out.push_str(&p[..5]);
            out.push_str(&kept.join(","));
            continue;
        }
        out.push(';');
        out.push_str(p);
    }
    format!("{out}:{value}")
}

/// The first `itemN` group number not taken in `body`.
fn free_item(body: &[Line]) -> usize {
    body.iter().filter_map(|l| l.group.strip_prefix("ITEM")?.parse::<usize>().ok()).max().unwrap_or(0) + 1
}

/// The lines of a new `EMAIL` or `TEL` entry: its types as `TYPE` (vCard
/// 3.0 upper-case, addresses `INTERNET` too), a label in group `itemN`
/// (`next` moves on).
fn entry_lines(prop: &str, e: &Entry, v4: bool, next: &mut usize) -> Vec<String> {
    let mut types: Vec<String> = e.kind.types.iter().map(|t| if v4 { t.clone() } else { t.to_ascii_uppercase() }).collect();
    let mut head = prop.to_string();
    match (prop, v4) {
        ("TEL", true) => head.push_str(";VALUE=TEXT"),
        ("EMAIL", false) => types.insert(0, "INTERNET".into()),
        _ => {}
    }
    if !types.is_empty() {
        head.push_str(";TYPE=");
        head.push_str(&types.join(","));
    }
    let line = format!("{head}:{}", escape(&e.value));
    if e.kind.label.is_empty() {
        return vec![line];
    }
    let group = format!("item{next}");
    *next += 1;
    vec![format!("{group}.{line}"), format!("{group}.X-ABLABEL:{}", escape(&e.kind.label))]
}

/// The `prop` lines (`EMAIL`, `TEL`) of `body` changed to `want`: a line
/// whose value and kind stay is kept as written (`keep` may change it), the
/// others are written new; labels of lines not kept are removed.
fn set_entries(body: &mut Vec<Line>, prop: &str, want: &[Entry], v4: bool, value_of: fn(&str) -> String, keep: &dyn Fn(&Line) -> String) {
    let old: Vec<(Line, String, Kind)> =
        body.iter().filter(|l| l.name == prop).map(|l| (l.clone(), value_of(&l.value), kind_of(l, body))).collect();
    let same = |a: &str, b: &str| if prop == "EMAIL" { a.eq_ignore_ascii_case(b) } else { a == b };
    let label_of = |group: &str| body.iter().find(|l| !group.is_empty() && l.group == group && l.name == "X-ABLABEL").map(|l| l.text.clone());
    let mut next = free_item(body);
    let mut kept = HashSet::new();
    let mut new = Vec::new();
    for e in want {
        match old.iter().enumerate().find(|(i, (_, v, k))| !kept.contains(i) && same(v, &e.value) && *k == e.kind) {
            Some((i, (l, _, _))) => {
                kept.insert(i);
                new.push(keep(l));
                new.extend(label_of(&l.group));
            }
            None => new.extend(entry_lines(prop, e, v4, &mut next)),
        }
    }
    // Labels move with their lines (kept) or go with them.
    let groups: HashSet<String> = old.iter().map(|(l, _, _)| l.group.clone()).filter(|g| !g.is_empty()).collect();
    body.retain(|l| !(l.name == "X-ABLABEL" && groups.contains(&l.group)));
    replace_all(body, prop, new);
}

/// Replace every line named `name` by `new` (in order, at the first one's
/// place; appended before `END` when there was none).
fn replace_all(body: &mut Vec<Line>, name: &str, new: Vec<String>) {
    let first = body.iter().position(|l| l.name == name);
    body.retain(|l| l.name != name);
    let at = first.unwrap_or(body.len()).min(body.len());
    for (i, text) in new.into_iter().enumerate() {
        body.insert(at + i, read_line(&text));
    }
}

/// `raw` with the first vCard changed to `want` (only what differs from what
/// it holds); `None` when nothing changes.
pub fn edit(raw: &str, want: &Fields, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let want = want.clone().cleaned();
    let lines: Vec<Line> = unfold(raw).iter().map(|l| read_line(l)).collect();
    let (start, end) = first_card(&lines)?;
    let mut body: Vec<Line> = lines[start + 1..end].to_vec();
    let have = read_card(&body).fields;
    if have == want {
        return None;
    }
    let v4 = body.iter().any(|l| l.name == "VERSION" && l.value.trim() == "4.0");

    if have.name != want.name {
        let shown = if want.name.is_empty() { want.emails.first().map(|e| e.value.clone()).unwrap_or_default() } else { want.name.clone() };
        replace_all(&mut body, "FN", vec![format!("FN:{}", escape(&shown))]);
        if !want.name.is_empty() || body.iter().any(|l| l.name == "N") {
            replace_all(&mut body, "N", vec![format!("N:{}", n_value(&want.name))]);
        }
    }
    if have.emails != want.emails {
        // Kept lines lose their preference when there are several, so the
        // first one is the first read.
        let several = have.emails.len() > 1 || want.emails.len() > 1;
        set_entries(&mut body, "EMAIL", &want.emails, v4, address, &|l| if several { without_pref(&l.text) } else { l.text.clone() });
    }
    if have.phones != want.phones {
        set_entries(&mut body, "TEL", &want.phones, v4, phone, &|l| l.text.clone());
    }
    if have.company != want.company {
        let new = if want.company.is_empty() { vec![] } else { vec![format!("ORG:{}", escape(&want.company))] };
        replace_all(&mut body, "ORG", new);
    }
    if have.notes != want.notes {
        let new = if want.notes.is_empty() { vec![] } else { vec![format!("NOTE:{}", escape(&want.notes))] };
        replace_all(&mut body, "NOTE", new);
    }
    replace_all(&mut body, "REV", vec![rev(now)]);

    let mut out: Vec<String> = lines[..=start].iter().map(|l| l.text.clone()).collect();
    out.extend(body.into_iter().map(|l| l.text));
    out.extend(lines[end..].iter().map(|l| l.text.clone()));
    Some(join(&out))
}

/// A new vCard 3.0 with `uid` and `fields`.
pub fn new_card(uid: &str, fields: &Fields, now: chrono::DateTime<chrono::Utc>) -> String {
    let f = fields.clone().cleaned();
    let shown = if f.name.is_empty() { f.emails.first().map(|e| e.value.clone()).unwrap_or_default() } else { f.name.clone() };
    let mut lines = vec![
        "BEGIN:VCARD".to_string(),
        "VERSION:3.0".to_string(),
        "PRODID:-//Rave//EN".to_string(),
        format!("UID:{}", escape(uid)),
        format!("FN:{}", escape(&shown)),
        format!("N:{}", n_value(&f.name)),
    ];
    let mut next = 1;
    for e in &f.emails {
        lines.extend(entry_lines("EMAIL", e, false, &mut next));
    }
    for p in &f.phones {
        lines.extend(entry_lines("TEL", p, false, &mut next));
    }
    if !f.company.is_empty() {
        lines.push(format!("ORG:{}", escape(&f.company)));
    }
    if !f.notes.is_empty() {
        lines.push(format!("NOTE:{}", escape(&f.notes)));
    }
    lines.push(rev(now));
    lines.push("END:VCARD".to_string());
    join(&lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::contacts::values;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2027-03-01T12:00:00Z").unwrap().with_timezone(&chrono::Utc)
    }

    const APPLE: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Apple Inc.//iOS 17//EN\r\nN:Andersson;Anna;;;\r\nFN:Anna Andersson\r\n\
ORG:Example AB;Sales;\r\nitem1.EMAIL;type=INTERNET;type=HOME:anna@home.example\r\nitem1.X-ABLABEL:_$!<Home>!$_\r\n\
EMAIL;type=INTERNET;type=WORK;type=pref:anna@work.example\r\nTEL;type=CELL;type=VOICE;type=pref:+46 70 123 45 67\r\n\
ADR;type=HOME:;;Storgatan 1;Stockholm;;111 22;Sweden\r\nNOTE:Met at the fair\\, 2026\\nCall in March\r\nPHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEx\r\n \
 8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDQ\r\nUID:ABC-123\r\nEND:VCARD\r\n";

    #[test]
    fn reads_name_addresses_preferred_first_phones_company_and_notes() {
        let c = parse(APPLE).unwrap();
        assert_eq!(c.uid.as_deref(), Some("ABC-123"));
        assert_eq!(c.fields.name, "Anna Andersson");
        assert_eq!(c.fields.emails, [Entry::new("anna@work.example", &["work"]), Entry::new("anna@home.example", &["home"])]);
        assert_eq!(c.fields.phones, [Entry::new("+46 70 123 45 67", &["cell"])]);
        assert_eq!(c.fields.company, "Example AB");
        assert_eq!(c.fields.notes, "Met at the fair, 2026\nCall in March");
    }

    #[test]
    fn reads_vcard4_uris_and_n_without_fn() {
        let raw = "BEGIN:VCARD\nVERSION:4.0\nN:Berg;Bo;;;\nEMAIL;PREF=1:mailto:bo@example.com\nTEL;VALUE=uri:tel:+1-555-0100\nEND:VCARD\n";
        let c = parse(raw).unwrap();
        assert_eq!(c.fields.name, "Bo Berg");
        assert_eq!(values(&c.fields.emails), ["bo@example.com"]);
        assert_eq!(values(&c.fields.phones), ["+1-555-0100"]);
        assert!(parse("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").is_none());
    }

    #[test]
    fn an_edit_changes_only_what_changed() {
        let mut want = parse(APPLE).unwrap().fields;
        assert_eq!(edit(APPLE, &want, now()), None, "nothing changed, nothing written");
        want.phones.push("+46 8 123 456".into());
        let out = edit(APPLE, &want, now()).unwrap();
        // Untouched lines as they were: photo (refolded), address, grouped labels, UID.
        for kept in ["ADR;type=HOME:;;Storgatan 1;Stockholm;;111 22;Sweden", "item1.X-ABLABEL:_$!<Home>!$_", "UID:ABC-123", "ORG:Example AB;Sales;", "FN:Anna Andersson"] {
            assert!(out.contains(kept), "{kept} kept in {out}");
        }
        assert_eq!(values(&parse(&out).unwrap().fields.phones), ["+46 70 123 45 67", "+46 8 123 456"]);
        assert!(out.contains("TEL;type=CELL;type=VOICE;type=pref:+46 70 123 45 67\r\nTEL:+46 8 123 456\r\n"));
        assert!(out.contains("REV:20270301T120000Z"));
        let photo: String = out.split("\r\n").skip_while(|l| !l.starts_with("PHOTO")).take_while(|l| !l.starts_with("UID")).map(|l| l.trim_start()).collect();
        assert!(photo.ends_with("8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDQ"));
        assert!(out.lines().all(|l| l.len() <= 76));
    }

    #[test]
    fn a_new_first_address_loses_the_old_preference_and_keeps_its_group() {
        let mut want = parse(APPLE).unwrap().fields;
        want.emails = vec![Entry::new("anna@home.example", &["home"]), "anna@new.example".into()];
        want.name = "Anna Berg".into();
        want.company = String::new();
        want.notes = "Moved".into();
        let out = edit(APPLE, &want, now()).unwrap();
        let back = parse(&out).unwrap().fields;
        assert_eq!(back, want.clone().cleaned());
        assert!(out.contains("item1.EMAIL;type=INTERNET;type=HOME:anna@home.example\r\nitem1.X-ABLABEL:_$!<Home>!$_\r\nEMAIL;TYPE=INTERNET:anna@new.example"));
        assert!(!out.contains("anna@work.example"));
        assert!(out.contains("N:Berg;Anna;;;") && out.contains("FN:Anna Berg") && !out.contains("ORG:"));
    }

    #[test]
    fn new_cards_read_back() {
        let f = Fields { name: "Cecilia Dahl".into(), emails: vec!["c@example.com".into(), "C@example.com".into()], phones: vec!["123".into()], company: "Acme; Inc".into(), notes: "a, b".into() };
        let raw = new_card("u-1", &f, now());
        assert!(raw.starts_with("BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Rave//EN\r\nUID:u-1\r\n"));
        let c = parse(&raw).unwrap();
        assert_eq!(c.uid.as_deref(), Some("u-1"));
        assert_eq!(values(&c.fields.emails), ["c@example.com"]);
        assert_eq!(c.fields.company, "Acme; Inc");
        assert_eq!(c.fields.notes, "a, b");
        assert!(raw.contains("N:Dahl;Cecilia;;;"));
    }

    #[test]
    fn kinds_from_types_bare_parameters_and_labels() {
        let raw = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:K\r\nEMAIL;TYPE=INTERNET,WORK:k@work.example\r\n\
TEL;TYPE=IPHONE;TYPE=VOICE:1\r\nTEL;CELL;HOME:2\r\nitem1.TEL:3\r\nitem1.X-ABLABEL:_$!<WorkFAX>!$_\r\n\
item2.TEL;TYPE=VOICE:4\r\nitem2.X-ABLABEL:Grandma\r\nTEL;TYPE=\"pager,text\":5\r\nitem3.TEL:6\r\nitem3.X-ABLABEL:_$!<Other>!$_\r\nEND:VCARD\r\n";
        let f = parse(raw).unwrap().fields;
        assert_eq!(f.emails, [Entry::new("k@work.example", &["work"])]);
        let kinds: Vec<(&str, Vec<&str>, &str)> =
            f.phones.iter().map(|p| (p.value.as_str(), p.kind.types.iter().map(String::as_str).collect(), p.kind.label.as_str())).collect();
        assert_eq!(
            kinds,
            [("1", vec!["cell"], ""), ("2", vec!["home", "cell"], ""), ("3", vec!["work", "fax"], ""), ("4", vec![], "Grandma"), ("5", vec!["pager"], ""), ("6", vec![], "")]
        );
    }

    #[test]
    fn another_kind_rewrites_the_line_and_its_label_goes() {
        let raw = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:K\r\nEMAIL:k@example.com\r\nitem1.TEL;TYPE=VOICE:1\r\nitem1.X-ABLABEL:Grandma\r\n\
item2.TEL:2\r\nitem2.X-ABLABEL:_$!<Mobile>!$_\r\nEND:VCARD\r\n";
        let mut want = parse(raw).unwrap().fields;
        want.phones[0].kind = Kind::of(&["home"]);
        want.phones.push(Entry { value: "3".into(), kind: Kind { types: vec![], label: "Boat".into() } });
        let out = edit(raw, &want, now()).unwrap();
        assert!(out.contains("TEL;TYPE=HOME:1\r\nitem2.TEL:2\r\nitem2.X-ABLABEL:_$!<Mobile>!$_\r\nitem3.TEL:3\r\nitem3.X-ABLABEL:Boat\r\n"), "{out}");
        assert!(!out.contains("Grandma"));
        assert_eq!(parse(&out).unwrap().fields, want.cleaned());

        // vCard 4: lower-case types, addresses without INTERNET.
        let v4 = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:K\r\nEMAIL:k@example.com\r\nEND:VCARD\r\n";
        let mut want = parse(v4).unwrap().fields;
        want.emails[0].kind = Kind::of(&["work"]);
        want.phones = vec![Entry::new("+1 555", &["work", "fax"])];
        let out = edit(v4, &want, now()).unwrap();
        assert!(out.contains("EMAIL;TYPE=work:k@example.com\r\nTEL;VALUE=TEXT;TYPE=work,fax:+1 555\r\n"), "{out}");
    }

    #[test]
    fn new_cards_have_kinds_and_labels() {
        let f = Fields {
            name: "K".into(),
            emails: vec![Entry::new("k@example.com", &["home"])],
            phones: vec![Entry::new("1", &["cell"]), Entry { value: "2".into(), kind: Kind { types: vec!["pager".into()], label: "Night".into() } }],
            ..Default::default()
        };
        let raw = new_card("u", &f, now());
        assert!(raw.contains("EMAIL;TYPE=INTERNET,HOME:k@example.com\r\nTEL;TYPE=CELL:1\r\nitem1.TEL;TYPE=PAGER:2\r\nitem1.X-ABLABEL:Night\r\n"), "{raw}");
        assert_eq!(parse(&raw).unwrap().fields, f.cleaned());
    }

    #[test]
    fn entries_read_from_plain_strings_and_objects() {
        let e: Vec<Entry> = serde_json::from_str(r#"["1", {"value":"2","types":["CELL","voice","cell"]}, {"value":"3","label":" Boat "}]"#).unwrap();
        assert_eq!(e, [Entry::new("1", &[]), Entry::new("2", &["cell"]), Entry { value: "3".into(), kind: Kind { types: vec![], label: "Boat".into() } }]);
        assert_eq!(serde_json::to_string(&e[1]).unwrap(), r#"{"value":"2","types":["cell"]}"#);
    }

    #[test]
    fn photos_inline_in_each_version_and_none_at_a_url_or_not_an_image() {
        use base64::Engine;
        let png = [&[0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..], &[0u8; 40][..]].concat();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
        let (head, tail) = b64.split_at(20);
        let v3 = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:P\r\nPHOTO;ENCODING=b;TYPE=PNG:{head}\r\n {tail}\r\nEND:VCARD\r\n");
        let p = parse(&v3).unwrap().photo.unwrap();
        assert_eq!((p.mime, p.data.as_slice()), ("image/png", png.as_slice()));
        assert_eq!(p.version().len(), 16);
        let v4 = format!("BEGIN:VCARD\r\nVERSION:4.0\r\nFN:P\r\nPHOTO:data:image/png;base64,{}\r\nEND:VCARD\r\n", b64.trim_end_matches('='));
        assert_eq!(parse(&v4).unwrap().photo, Some(p.clone()));
        let v21 = format!("BEGIN:VCARD\r\nVERSION:2.1\r\nFN:P\r\nPHOTO;PNG;BASE64:{b64}\r\nEND:VCARD\r\n");
        assert_eq!(parse(&v21).unwrap().photo, Some(p));
        for none in [
            "PHOTO;VALUE=uri:https://example.com/p.jpg".to_string(),
            format!("PHOTO;ENCODING=b;TYPE=SVG:{}", base64::engine::general_purpose::STANDARD.encode("<svg onload=alert(1)>")),
            "PHOTO;ENCODING=b:not base64!".to_string(),
        ] {
            let raw = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:P\r\n{none}\r\nEND:VCARD\r\n");
            assert_eq!(parse(&raw).unwrap().photo, None, "{none}");
        }
        // The test card's photo is a JPEG.
        assert_eq!(parse(APPLE).unwrap().photo.map(|p| p.mime), Some("image/jpeg"));
    }
}
