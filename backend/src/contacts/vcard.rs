//! vCards (RFC 6350, and 2426's 3.0) of CardDAV address books: what Rave
//! reads of them, surgical edits and new cards.
//!
//! - **Reading** ([`parse`]): the first `VCARD` of an object; its name (`FN`,
//!   else `N`), addresses (`EMAIL`, the preferred one first), phones (`TEL`),
//!   the first `ORG` component, `NOTE` and `UID`. Folded lines are unfolded,
//!   values unescaped, property groups (`item1.EMAIL`) and parameters ignored.
//! - **Edits** ([`edit`]) touch only what changed: `FN` and `N` for the name,
//!   `EMAIL` and `TEL` lines (lines whose value stays are kept as written,
//!   with their groups and types; new ones are appended where the first one
//!   was), `ORG`, `NOTE`, and `REV`. Everything else (photos, postal
//!   addresses, birthdays, other apps' X- properties, other cards in the
//!   object) stays as the server sent it.
//! - **New cards** ([`new_card`]) are vCard 3.0, which every CardDAV server
//!   accepts, with `PRODID:-//Rave//EN` and the given `UID`.
//! - Lines written are folded at 75 octets, on character boundaries, with CRLF.

/// What Rave reads of a vCard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    pub uid: Option<String>,
    pub fields: Fields,
}

/// The parts of a contact Rave shows and changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    pub name: String,
    /// The preferred address first.
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub company: String,
    pub notes: String,
}

impl Fields {
    /// Trimmed, empty entries and repeated addresses (case-insensitive) dropped.
    pub fn cleaned(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.company = self.company.trim().to_string();
        self.notes = self.notes.trim().to_string();
        let mut seen = std::collections::HashSet::new();
        self.emails = self.emails.into_iter().map(|e| e.trim().to_string()).filter(|e| !e.is_empty() && seen.insert(e.to_lowercase())).collect();
        let mut seen = std::collections::HashSet::new();
        self.phones = self.phones.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty() && seen.insert(p.clone())).collect();
        self
    }
}

/// One content line, unfolded.
#[derive(Debug, Clone)]
struct Line {
    /// As it came (unfolded), written back unchanged unless replaced.
    text: String,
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
        return Line { text: text.to_string(), name: String::new(), params: Vec::new(), value: String::new() };
    };
    let mut parts = head.split(';');
    let full = parts.next().unwrap_or_default();
    let name = full.rsplit('.').next().unwrap_or(full).to_ascii_uppercase();
    Line { text: text.to_string(), name, params: parts.map(|p| p.to_ascii_uppercase()).collect(), value: value.to_string() }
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

/// The lines of the first VCARD: (start, end) indexes, END excluded.
fn first_card(lines: &[Line]) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| l.name == "BEGIN" && l.value.trim().eq_ignore_ascii_case("VCARD"))?;
    let end = lines[start + 1..].iter().position(|l| l.name == "END" && l.value.trim().eq_ignore_ascii_case("VCARD"))? + start + 1;
    Some((start, end))
}

fn read_card(lines: &[Line]) -> Card {
    let mut card = Card::default();
    let mut n_name = String::new();
    let mut emails: Vec<(bool, String)> = Vec::new();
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
                    emails.push((is_pref(l), a));
                }
            }
            "TEL" => {
                let p = phone(&l.value);
                if !p.is_empty() {
                    card.fields.phones.push(p);
                }
            }
            "ORG" if card.fields.company.is_empty() => card.fields.company = components(&l.value).into_iter().next().unwrap_or_default().trim().to_string(),
            "NOTE" if card.fields.notes.is_empty() => card.fields.notes = unescape(&l.value).trim().to_string(),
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
        let shown = if want.name.is_empty() { want.emails.first().cloned().unwrap_or_default() } else { want.name.clone() };
        replace_all(&mut body, "FN", vec![format!("FN:{}", escape(&shown))]);
        if !want.name.is_empty() || body.iter().any(|l| l.name == "N") {
            replace_all(&mut body, "N", vec![format!("N:{}", n_value(&want.name))]);
        }
    }
    if have.emails != want.emails {
        // Lines kept as written (their groups and types), the preference
        // dropped so the first one is the first read.
        let old: Vec<Line> = body.iter().filter(|l| l.name == "EMAIL").cloned().collect();
        let new = want
            .emails
            .iter()
            .map(|a| match old.iter().find(|l| address(&l.value).eq_ignore_ascii_case(a)) {
                Some(l) if have.emails.len() > 1 || want.emails.len() > 1 => without_pref(&l.text),
                Some(l) => l.text.clone(),
                None if v4 => format!("EMAIL:{}", escape(a)),
                None => format!("EMAIL;TYPE=INTERNET:{}", escape(a)),
            })
            .collect();
        replace_all(&mut body, "EMAIL", new);
    }
    if have.phones != want.phones {
        let old: Vec<Line> = body.iter().filter(|l| l.name == "TEL").cloned().collect();
        let new = want
            .phones
            .iter()
            .map(|p| match old.iter().find(|l| phone(&l.value) == *p) {
                Some(l) => l.text.clone(),
                None if v4 => format!("TEL;VALUE=TEXT:{}", escape(p)),
                None => format!("TEL:{}", escape(p)),
            })
            .collect();
        replace_all(&mut body, "TEL", new);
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
    let shown = if f.name.is_empty() { f.emails.first().cloned().unwrap_or_default() } else { f.name.clone() };
    let mut lines = vec![
        "BEGIN:VCARD".to_string(),
        "VERSION:3.0".to_string(),
        "PRODID:-//Rave//EN".to_string(),
        format!("UID:{}", escape(uid)),
        format!("FN:{}", escape(&shown)),
        format!("N:{}", n_value(&f.name)),
    ];
    lines.extend(f.emails.iter().map(|a| format!("EMAIL;TYPE=INTERNET:{}", escape(a))));
    lines.extend(f.phones.iter().map(|p| format!("TEL:{}", escape(p))));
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
        assert_eq!(c.fields.emails, ["anna@work.example", "anna@home.example"]);
        assert_eq!(c.fields.phones, ["+46 70 123 45 67"]);
        assert_eq!(c.fields.company, "Example AB");
        assert_eq!(c.fields.notes, "Met at the fair, 2026\nCall in March");
    }

    #[test]
    fn reads_vcard4_uris_and_n_without_fn() {
        let raw = "BEGIN:VCARD\nVERSION:4.0\nN:Berg;Bo;;;\nEMAIL;PREF=1:mailto:bo@example.com\nTEL;VALUE=uri:tel:+1-555-0100\nEND:VCARD\n";
        let c = parse(raw).unwrap();
        assert_eq!(c.fields.name, "Bo Berg");
        assert_eq!(c.fields.emails, ["bo@example.com"]);
        assert_eq!(c.fields.phones, ["+1-555-0100"]);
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
        assert!(parse(&out).unwrap().fields.phones == ["+46 70 123 45 67", "+46 8 123 456"]);
        assert!(out.contains("TEL;type=CELL;type=VOICE;type=pref:+46 70 123 45 67\r\nTEL:+46 8 123 456\r\n"));
        assert!(out.contains("REV:20270301T120000Z"));
        let photo: String = out.split("\r\n").skip_while(|l| !l.starts_with("PHOTO")).take_while(|l| !l.starts_with("UID")).map(|l| l.trim_start()).collect();
        assert!(photo.ends_with("8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDQ"));
        assert!(out.lines().all(|l| l.len() <= 76));
    }

    #[test]
    fn a_new_first_address_loses_the_old_preference_and_keeps_its_group() {
        let mut want = parse(APPLE).unwrap().fields;
        want.emails = vec!["anna@home.example".into(), "anna@new.example".into()];
        want.name = "Anna Berg".into();
        want.company = String::new();
        want.notes = "Moved".into();
        let out = edit(APPLE, &want, now()).unwrap();
        let back = parse(&out).unwrap().fields;
        assert_eq!(back, want.clone().cleaned());
        assert!(out.contains("item1.EMAIL;type=INTERNET;type=HOME:anna@home.example\r\nEMAIL;TYPE=INTERNET:anna@new.example"));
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
        assert_eq!(c.fields.emails, ["c@example.com"]);
        assert_eq!(c.fields.company, "Acme; Inc");
        assert_eq!(c.fields.notes, "a, b");
        assert!(raw.contains("N:Dahl;Cecilia;;;"));
    }
}
