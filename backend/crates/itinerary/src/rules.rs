//! Per-sender extractors: small declarative rules in TOML for senders that
//! put no schema.org data in their confirmations. A rule names the sender
//! (the From address's domain, or one under it), markers the subject and
//! the text must have, and a pattern per field over the mail's text (its
//! HTML made plain), the text of a PDF attachment, or a rail ticket's
//! printed layout. A rule matches only when the sender and every marker
//! match and the fields a booking needs are found; else it yields nothing
//! (a sender that changes its mail gives no booking rather than a wrong one).
//!
//! ```toml
//! id = "example-rail"            # unique, for logs and tests
//! kind = "train"                 # flight, train, bus, lodging, restaurant, event, rental_car
//! from = ["rail.example.com"]    # the sender's domain (or one under it)
//! subject = ["Booking confirmation", "Bokningsbekräftelse"]  # one of these, any case (optional)
//! markers = ["Your journey"]     # every one of these in the text, any case (optional)
//! source = "body"                # body (default), pdf or ticket
//! name = "Example Rail"          # a fixed value for a field (name, number, gate, seat)
//! cancelled = ["has been cancelled"]  # one of these: the booking is cancelled
//! each = '^(Outbound|Return)\b'  # one booking per part starting at a match (optional)
//!
//! [fields]                       # a regex per field, its first group the value
//! reference = 'Booking reference:\s*([A-Z0-9]{6})'
//! number = '^Train\s+(\d{1,5})'
//! from = '^From:\s*(.+)$'
//! to = '^To:\s*(.+)$'
//! # Dates and times by named groups: day, month (number or name), year
//! # (optional: from the mail's date), hour, minute, ampm (optional); or iso.
//! start = '^Departs:\s*(?P<day>\d{1,2}) (?P<month>\p{L}+) (?P<year>\d{4}) (?P<hour>\d{1,2}):(?P<minute>\d{2})'
//! end = '^Arrives:\s*(?P<hour>\d{1,2}):(?P<minute>\d{2})'   # a time alone: the start's day (or the next)
//! people = '^Passenger:\s*(.+)$' # every match
//! ```
//!
//! Fields: `reference`, `number`, `name`, `from`, `to`, `from_code`,
//! `to_code`, `place`, `address`, `start`, `end`, `seat`, `gate`,
//! `party_size`, `people`, `url`. A booking needs `start`; travel also
//! `from` and `to` (or their codes), the others a `name` or `place`.
//! Patterns are multi-line (`^` and `$` are lines) and case-sensitive
//! unless they say `(?i)`; the text has its spaces made single and its
//! lines trimmed first. The `regex` crate runs in time linear in the text,
//! and a rule reads at most [`MAX_TEXT`] bytes, split by `each` into at most
//! [`MAX_PARTS`] parts (a pattern that can match nothing is refused); the
//! fields given once for the whole mail (reference, name, people) are read
//! over the whole text once per rule, not once per part. So the work per
//! mail grows with the rules for its sender, their fields and its text,
//! nothing more.
//!
//! The rules Rave ships are `rules/*.toml` ([`builtin`]); `rules/examples`
//! has rules for made-up senders, with their sample mails in `fixtures/`,
//! to show the format and test it ([`examples`]). An administrator can add
//! rule files of their own in a directory ([`Rules::builtin_with_dir`], the
//! server's `BOOKING_RULES_DIR`): checked as the built-in ones, a bad file
//! skipped with the reason, and one with a built-in rule's id replacing it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use chrono::{NaiveDate, NaiveDateTime};
use regex::{Captures, Regex, RegexBuilder};
use serde::Deserialize;

use crate::when::{self, When};
use crate::{Booking, Kind, MAX_BOOKINGS, Mail, Place, Status, clip, web_link};

/// The most text a rule reads (bytes; a confirmation made plain is a few kB).
pub const MAX_TEXT: usize = 64 << 10;
/// Most parts a rule's `each` splits a text into (each may be a booking).
pub const MAX_PARTS: usize = MAX_BOOKINGS * 2;
/// Compiled size a pattern may have.
const MAX_REGEX: usize = 1 << 20;

/// Largest rule file read from an administrator's directory (bytes; a rule
/// is a few hundred).
pub const MAX_RULE_FILE: usize = 64 << 10;
/// Most rule files read from an administrator's directory.
pub const MAX_RULE_FILES: usize = 200;

/// The rule files Rave ships (`rules/*.toml`), each with a sample mail in
/// `fixtures/`: made up in the sender's layout, or one of KDE Itinerary's
/// CC0 test samples with its personal data replaced (`fixtures/README.md`).
const BUILTIN: &[(&str, &str)] = &[
    ("sj", include_str!("../rules/sj.toml")),
    ("amadeus", include_str!("../rules/amadeus.toml")),
    ("aohostels", include_str!("../rules/aohostels.toml")),
    ("bookingcom", include_str!("../rules/bookingcom.toml")),
    ("bookingcom-sv", include_str!("../rules/bookingcom-sv.toml")),
    ("brusselsairlines", include_str!("../rules/brusselsairlines.toml")),
    ("eurowings", include_str!("../rules/eurowings.toml")),
    ("fcmtravel", include_str!("../rules/fcmtravel.toml")),
    ("iberia", include_str!("../rules/iberia.toml")),
    ("norwegian", include_str!("../rules/norwegian.toml")),
    ("regiojet-bus", include_str!("../rules/regiojet-bus.toml")),
    ("regiojet-train", include_str!("../rules/regiojet-train.toml")),
    ("swiss", include_str!("../rules/swiss.toml")),
    ("witbooking", include_str!("../rules/witbooking.toml")),
    ("witbooking-es", include_str!("../rules/witbooking-es.toml")),
];

/// The example rules (`rules/examples/*.toml`), for the format's tests.
const EXAMPLES: &[(&str, &str)] = &[
    ("example-rail", include_str!("../rules/examples/example-rail.toml")),
    ("example-air", include_str!("../rules/examples/example-air.toml")),
    ("example-cars", include_str!("../rules/examples/example-cars.toml")),
    ("example-salon", include_str!("../rules/examples/example-salon.toml")),
    ("example-coach", include_str!("../rules/examples/example-coach.toml")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Body,
    Pdf,
    Ticket,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    id: String,
    kind: String,
    from: Vec<String>,
    #[serde(default)]
    subject: Vec<String>,
    #[serde(default)]
    markers: Vec<String>,
    #[serde(default)]
    source: Source,
    #[serde(default)]
    cancelled: Vec<String>,
    each: Option<String>,
    name: Option<String>,
    number: Option<String>,
    gate: Option<String>,
    seat: Option<String>,
    fields: BTreeMap<String, String>,
}

const FIELDS: [&str; 16] = ["reference", "number", "name", "from", "to", "from_code", "to_code", "place", "address", "start", "end", "seat", "gate", "party_size", "people", "url"];

/// A rule, checked and compiled.
#[derive(Debug)]
pub struct Rule {
    pub id: String,
    pub kind: Kind,
    pub source: Source,
    from: Vec<String>,
    subject: Vec<String>,
    markers: Vec<String>,
    cancelled: Vec<String>,
    each: Option<Regex>,
    fixed: BTreeMap<&'static str, String>,
    fields: BTreeMap<&'static str, Regex>,
}

/// Where a rule file fails to parse, by line and column only: the parser's
/// message quotes the file's text, which is not for the log.
fn toml_error(e: &toml::de::Error, text: &str) -> String {
    match e.span() {
        Some(span) => {
            let before = &text[..span.start.min(text.len())];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
            format!("not a valid rule file (line {line}, column {column})")
        }
        None => "not a valid rule file".into(),
    }
}

fn compile(pattern: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern).multi_line(true).size_limit(MAX_REGEX).build().map_err(|e| e.to_string())
}

impl Rule {
    /// Parses and checks a rule file.
    pub fn parse(toml_text: &str) -> Result<Rule, String> {
        let f: RuleFile = toml::from_str(toml_text).map_err(|e| toml_error(&e, toml_text))?;
        let id = f.id.clone();
        let err = |e: String| format!("rule {id}: {e}");
        let kind = Kind::parse(&f.kind).ok_or_else(|| err(format!("unknown kind {}", f.kind)))?;
        if f.from.is_empty() || f.from.iter().any(|d| !d.contains('.') || d.contains('@') || d.trim() != d) {
            return Err(err("`from` must list the sender's domains".into()));
        }
        let mut fields = BTreeMap::new();
        for (k, v) in &f.fields {
            let key = FIELDS.iter().copied().find(|f| f == k).ok_or_else(|| err(format!("unknown field {k}")))?;
            let re = compile(v).map_err(|e| err(format!("field {k}: {e}")))?;
            let named = |n: &str| re.capture_names().flatten().any(|c| c == n);
            if matches!(key, "start" | "end") {
                let date = named("iso") || (named("day") && named("month"));
                let time = named("hour") && named("minute");
                if !(date || (key == "end" && time)) {
                    return Err(err(format!("field {k}: needs the groups day and month (or iso)")));
                }
            } else if re.captures_len() < 2 {
                return Err(err(format!("field {k}: needs a group for the value")));
            }
            fields.insert(key, re);
        }
        if !fields.contains_key("start") {
            return Err(err("a rule needs a `start` field".into()));
        }
        let mut fixed = BTreeMap::new();
        for (k, v) in [("name", f.name), ("number", f.number), ("gate", f.gate), ("seat", f.seat)] {
            if let Some(v) = v.as_deref().and_then(clip) {
                fixed.insert(k, v);
            }
        }
        let lower = |l: Vec<String>| l.into_iter().map(|s| s.to_lowercase()).filter(|s| !s.is_empty()).collect::<Vec<_>>();
        Ok(Rule {
            id: f.id,
            kind,
            source: f.source,
            from: lower(f.from),
            subject: lower(f.subject),
            markers: lower(f.markers),
            cancelled: lower(f.cancelled),
            each: match f.each.as_deref().map(compile).transpose().map_err(|e| err(format!("each: {e}")))? {
                // A pattern that matches nothing at all would start a part anywhere.
                Some(re) if re.is_match("") => return Err(err("each: must not match empty text".into())),
                each => each,
            },
            fixed,
            fields,
        })
    }

    /// Whether the rule is for this sender (`From`, with or without a name).
    pub fn is_for(&self, from: &str) -> bool {
        let Some(domain) = domain_of(from) else { return false };
        self.from.iter().any(|d| domain == *d || domain.ends_with(&format!(".{d}")))
    }

    fn markers_in(&self, subject: &str, text_lower: &str) -> bool {
        let subject = subject.to_lowercase();
        (self.subject.is_empty() || self.subject.iter().any(|s| subject.contains(s.as_str()))) && self.markers.iter().all(|m| text_lower.contains(m.as_str()))
    }

    /// The bookings this rule reads in `text` (made plain by [`plain`]).
    fn read(&self, mail: &Mail, text: &str) -> Vec<Booking> {
        let lower = text.to_lowercase();
        if !self.markers_in(mail.subject, &lower) {
            return Vec::new();
        }
        let cancelled = self.cancelled.iter().any(|c| lower.contains(c.as_str()) || mail.subject.to_lowercase().contains(c.as_str()));
        let parts: Vec<&str> = match &self.each {
            Some(re) => {
                // An empty match starts no part (the pattern is checked not
                // to match empty text, but may match empty at a boundary).
                let starts: Vec<usize> = re.find_iter(text).filter(|m| !m.is_empty()).map(|m| m.start()).take(MAX_PARTS).collect();
                starts.iter().enumerate().map(|(i, &s)| &text[s..starts.get(i + 1).copied().unwrap_or(text.len())]).collect()
            }
            None => vec![text],
        };
        // A reference, name or people given once for the whole mail count
        // for each part: read once here.
        let whole = Whole {
            reference: self.first_value("reference", text),
            name: self.first_value("name", text),
            people: self.fields.get("people").map(|re| people_in(re, text)).unwrap_or_default(),
        };
        let mut out = Vec::new();
        for part in parts {
            if let Some(mut b) = self.booking(mail.date, part, &whole) {
                if cancelled {
                    b.status = Status::Cancelled;
                }
                crate::merge::add_all(&mut out, vec![b]);
            }
            if out.len() >= MAX_BOOKINGS {
                break;
            }
        }
        out
    }

    /// The value of `field`'s first match in `text`.
    fn first_value(&self, field: &str, text: &str) -> Option<String> {
        let caps = self.fields.get(field)?.captures(text)?;
        let m = caps.name("v").or_else(|| caps.iter().skip(1).flatten().next())?;
        clip(m.as_str())
    }

    /// `field` in `part`, else (reference, name) as the whole mail gives it.
    fn value(&self, field: &str, part: &str, whole: &Whole) -> Option<String> {
        self.first_value(field, part).or_else(|| match field {
            "reference" => whole.reference.clone(),
            "name" => whole.name.clone(),
            _ => None,
        })
    }

    fn booking(&self, mail_date: NaiveDate, part: &str, whole: &Whole) -> Option<Booking> {
        let start = self.fields.get("start").and_then(|re| re.captures(part)).and_then(|c| when_of(&c, mail_date, None))?;
        let mut b = Booking::new(self.kind, start.wall());
        b.start_offset = start.offset_minutes();
        if let Some(end) = self.fields.get("end").and_then(|re| re.captures(part)).and_then(|c| when_of(&c, mail_date, Some(start)))
            && (end.epoch() >= start.epoch() || end.date_only)
        {
            b.end = Some(end.wall());
            b.end_offset = end.offset_minutes();
        }
        let get = |f: &str| self.value(f, part, whole).or_else(|| self.fixed.get(f).cloned());
        b.reference = get("reference");
        b.number = get("number");
        b.name = get("name");
        b.seat = get("seat");
        b.gate = get("gate");
        b.url = get("url").and_then(|u| web_link(&u));
        b.party_size = get("party_size").and_then(|p| p.parse().ok()).filter(|n| (1..1000).contains(n));
        let place = |name: Option<String>, code: Option<String>| {
            let p = Place { name, code: code.filter(|c| c.len() <= 4).map(|c| c.to_uppercase()), address: None };
            (!p.is_empty()).then_some(p)
        };
        b.from = place(get("from"), get("from_code"));
        b.to = place(get("to"), get("to_code"));
        b.place = get("place").map(|n| Place { name: Some(n), code: None, address: get("address") });
        if let Some(re) = self.fields.get("people") {
            let here = people_in(re, part);
            for p in if here.is_empty() { &whole.people } else { &here } {
                b.add_person(p);
            }
        }
        let complete = if self.kind.is_travel() { b.from.is_some() && b.to.is_some() } else { b.name.is_some() || b.place.is_some() };
        complete.then_some(b)
    }
}

/// What a rule reads once over the whole text, for every part.
struct Whole {
    reference: Option<String>,
    name: Option<String>,
    people: Vec<String>,
}

/// The people `re` matches in `text` (its first group or `v`), a few more
/// than a booking takes (some may be the same name twice).
fn people_in(re: &Regex, text: &str) -> Vec<String> {
    re.captures_iter(text)
        .take(crate::MAX_PEOPLE * 2)
        .filter_map(|c| c.name("v").or_else(|| c.iter().skip(1).flatten().next()).map(|m| m.as_str().to_string()))
        .collect()
}

/// A date and time from a pattern's named groups (`iso`, or `day`,
/// `month`, `year`, `hour`, `minute`, `ampm`). A time alone is on the day
/// of `after` (an end), or the next day when earlier than it.
fn when_of(c: &Captures, mail_date: NaiveDate, after: Option<When>) -> Option<When> {
    if let Some(iso) = c.name("iso") {
        return when::parse_iso(iso.as_str());
    }
    let time = match (c.name("hour"), c.name("minute")) {
        (Some(h), Some(m)) => Some(when::time_of(h.as_str(), m.as_str(), c.name("ampm").map(|m| m.as_str()))?),
        _ => None,
    };
    let date = match (c.name("day"), c.name("month")) {
        (Some(d), Some(m)) => when::date_of(d.as_str(), m.as_str(), c.name("year").map(|y| y.as_str()), mail_date)?,
        _ => {
            let a = after?;
            let t = time?;
            let d = a.local.date();
            return Some(if a.date_only || t >= a.local.time() {
                When { local: NaiveDateTime::new(d, t), offset: a.offset, date_only: false }
            } else {
                When { local: NaiveDateTime::new(d.succ_opt()?, t), offset: a.offset, date_only: false }
            });
        }
    };
    Some(match time {
        Some(t) => When { local: NaiveDateTime::new(date, t), offset: None, date_only: false },
        None => When::date(date),
    })
}

/// The domain of a From address (`Example Rail <no-reply@mail.rail.example.com>`).
/// Of a From with several addresses only the first counts (the one the
/// server stores, and the one DMARC is about): a second address cannot
/// borrow a rule's sender.
pub fn domain_of(from: &str) -> Option<String> {
    let addr = match from.find('<') {
        Some(a) => {
            let rest = &from[a + 1..];
            &rest[..rest.find('>')?]
        }
        None => from.split(',').next()?,
    };
    // A quoted local part may hold an `@`; else the first one ends it.
    let addr = addr.trim();
    let local_end = if let Some(quoted) = addr.strip_prefix('"') { quoted.find('"')? + 2 } else { 0 };
    let domain = addr[local_end..].split_once('@')?.1.trim().trim_end_matches('.').to_lowercase();
    (domain.contains('.') && domain.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.')).then_some(domain)
}

/// Text as the rules read it: no-break and other spaces made single
/// spaces, lines trimmed, runs of blank lines made one, at most [`MAX_TEXT`].
pub fn plain(text: &str) -> String {
    let mut text = text;
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text = &text[..end];
    }
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for line in text.lines() {
        let line = line.split(|c: char| c.is_whitespace() || c == '\u{a0}').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            if !blank && !out.is_empty() {
                out.push('\n');
            }
            blank = true;
            continue;
        }
        blank = false;
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A set of rules.
#[derive(Debug, Default)]
pub struct Rules(pub Vec<Rule>);

/// What became of a rule file in an administrator's directory
/// ([`Rules::builtin_with_dir`]), for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// Read: a rule beside the built-in ones.
    Added { file: String, id: String },
    /// Read, in place of the built-in rule with the same id.
    Replaced { file: String, id: String },
    /// Not read, and why.
    Skipped { file: String, reason: String },
}

/// Rule files by name, each with its text or why it is not read.
type RuleFiles = Vec<(String, Result<String, String>)>;

/// The `*.toml` files of `dir` by name, each with its text or why it is
/// not read (too large, not UTF-8, not a file, one too many). A symbolic
/// link is followed only to a regular file (as a container's mounted
/// configuration has them): a link to a directory, a device or a pipe is
/// skipped, and nothing is read past [`MAX_RULE_FILE`] bytes however the
/// file grows.
fn read_dir(dir: &Path) -> Result<RuleFiles, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<(String, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let toml = Path::new(&name).extension().is_some_and(|x| x.eq_ignore_ascii_case("toml"));
            (toml && !name.starts_with('.')).then(|| (name, e.path()))
        })
        .collect();
    names.sort();
    let mut out = Vec::with_capacity(names.len());
    for (i, (name, path)) in names.into_iter().enumerate() {
        let text = if i >= MAX_RULE_FILES {
            Err(format!("more than {MAX_RULE_FILES} rule files"))
        } else {
            read_rule_file(&path)
        };
        out.push((name, text));
    }
    Ok(out)
}

/// One rule file's text ([`read_dir`]).
fn read_rule_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let link = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    // A link: what it points to (it must be a regular file, as any other).
    let meta = if link.file_type().is_symlink() { std::fs::metadata(path).map_err(|e| e.to_string())? } else { link };
    if !meta.is_file() {
        return Err("not a file".into());
    }
    let too_large = || format!("larger than {} kB", MAX_RULE_FILE >> 10);
    if meta.len() > MAX_RULE_FILE as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(MAX_RULE_FILE as u64 + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_RULE_FILE {
        return Err(too_large());
    }
    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".into())
}

/// The texts of a mail the rules read.
#[derive(Debug, Clone, Default)]
pub struct Texts<'a> {
    /// The mail's text: its HTML made plain, else its plain text part.
    pub body: &'a str,
    /// The text layers of its PDF attachments.
    pub pdfs: &'a [String],
    /// The printed layouts of the rail tickets in its barcodes.
    pub tickets: &'a [String],
}

impl Rules {
    pub fn parse(files: &[(&str, &str)]) -> Result<Rules, String> {
        let mut rules = Vec::new();
        for (name, text) in files {
            let rule = Rule::parse(text).map_err(|e| format!("{name}: {e}"))?;
            if rules.iter().any(|r: &Rule| r.id == rule.id) {
                return Err(format!("{name}: rule id {} twice", rule.id));
            }
            rules.push(rule);
        }
        Ok(Rules(rules))
    }

    /// The built-in rules and an administrator's rule files in `dir`
    /// (`*.toml`, read in name order), each checked as the built-in ones
    /// are. A file that does not parse or is too large is skipped, as is
    /// one whose id an earlier file of `dir` has; one with a built-in
    /// rule's id replaces that rule. Err when `dir` cannot be read (the
    /// built-in rules alone then apply).
    pub fn builtin_with_dir(dir: &Path) -> Result<(Rules, Vec<Loaded>), String> {
        Ok(Rules::with_files(BUILTIN, read_dir(dir)?))
    }

    /// `base` (checked rule files, as [`Rules::parse`]) with `files` added
    /// over them ([`Rules::builtin_with_dir`]).
    fn with_files(base: &[(&str, &str)], files: RuleFiles) -> (Rules, Vec<Loaded>) {
        let mut rules = Rules::parse(base).map(|r| r.0).unwrap_or_default();
        let mut theirs: Vec<(String, String)> = Vec::new();
        let mut log = Vec::with_capacity(files.len());
        for (file, text) in files {
            let rule = match text.and_then(|t| Rule::parse(&t)) {
                Ok(rule) => rule,
                Err(reason) => {
                    log.push(Loaded::Skipped { file, reason });
                    continue;
                }
            };
            if let Some((other, _)) = theirs.iter().find(|(_, id)| *id == rule.id) {
                log.push(Loaded::Skipped { reason: format!("rule id {} is in {other} already", rule.id), file });
                continue;
            }
            let id = rule.id.clone();
            theirs.push((file.clone(), id.clone()));
            // Ids in `theirs` are unique, so a rule found here is a built-in one.
            match rules.iter().position(|r| r.id == id) {
                Some(i) => {
                    rules[i] = rule;
                    log.push(Loaded::Replaced { file, id });
                }
                None => {
                    rules.push(rule);
                    log.push(Loaded::Added { file, id });
                }
            }
        }
        (Rules(rules), log)
    }

    /// Whether any rule is for this sender (a quick look before reading).
    pub fn any_for(&self, from: &str) -> bool {
        self.0.iter().any(|r| r.is_for(from))
    }

    /// Whether a rule for this sender reads the text of PDF attachments
    /// (`source = "pdf"`): only then is that text worth extracting.
    pub fn reads_pdfs_for(&self, from: &str) -> bool {
        self.0.iter().any(|r| r.source == Source::Pdf && r.is_for(from))
    }

    /// The bookings the rules for this sender read in the mail's texts.
    pub fn bookings(&self, mail: &Mail, texts: &Texts) -> Vec<Booking> {
        let mut out = Vec::new();
        for rule in self.0.iter().filter(|r| r.is_for(mail.from)) {
            let sources: Vec<&str> = match rule.source {
                Source::Body => vec![texts.body],
                Source::Pdf => texts.pdfs.iter().map(String::as_str).collect(),
                Source::Ticket => texts.tickets.iter().map(String::as_str).collect(),
            };
            for s in sources {
                crate::merge::add_all(&mut out, rule.read(mail, &plain(s)));
            }
        }
        out
    }
}

/// The rules Rave ships.
pub fn builtin() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| Rules::parse(BUILTIN).expect("the built-in rules are checked by the tests"))
}

/// The example rules for made-up senders (tests and the format's documentation).
pub fn examples() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| Rules::parse(EXAMPLES).expect("the example rules are checked by the tests"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn mail<'a>(from: &'a str, subject: &'a str) -> Mail<'a> {
        Mail { from, subject, date: NaiveDate::from_ymd_opt(2027, 2, 20).unwrap() }
    }

    fn body(rules: &Rules, m: &Mail, text: &str) -> Vec<Booking> {
        rules.bookings(m, &Texts { body: text, ..Default::default() })
    }

    #[test]
    fn the_rule_files_are_valid() {
        assert_eq!(builtin().0.len(), BUILTIN.len());
        assert_eq!(examples().0.len(), EXAMPLES.len());
    }

    #[test]
    fn a_rail_confirmation_with_two_journeys() {
        let m = mail("Example Rail <no-reply@mail.rail.example.com>", "Booking confirmation ER-4821");
        let got = body(examples(), &m, &fixture("rail-confirmation.txt"));
        assert_eq!(got.len(), 2, "{got:#?}");
        let (out, back) = (&got[0], &got[1]);
        assert_eq!(out.kind, Kind::Train);
        assert_eq!((out.start.as_str(), out.end.as_deref()), ("2027-03-12T07:42", Some("2027-03-12T10:58")));
        assert_eq!(out.from.as_ref().unwrap().name.as_deref(), Some("Example Central"));
        assert_eq!(out.to.as_ref().unwrap().name.as_deref(), Some("Sampleton"));
        assert_eq!((out.number.as_deref(), out.seat.as_deref(), out.gate.as_deref()), (Some("421"), Some("Coach 3, seat 45"), None));
        assert_eq!((out.reference.as_deref(), out.name.as_deref()), (Some("ER4821"), Some("Example Rail")));
        assert_eq!(out.people, ["Alice Example", "Bob Example"]);
        // The way back runs past midnight: it arrives the next day.
        assert_eq!((back.start.as_str(), back.end.as_deref()), ("2027-03-15T22:10", Some("2027-03-16T01:05")));
        assert_eq!(back.reference.as_deref(), Some("ER4821"));
        assert_eq!(back.people, ["Alice Example", "Bob Example"]);
    }

    #[test]
    fn a_flight_a_car_and_a_haircut() {
        let air = body(examples(), &mail("bookings@air.example.com", "Your flight is booked"), &fixture("air-confirmation.txt"));
        assert_eq!(air.len(), 1);
        let f = &air[0];
        assert_eq!((f.kind, f.start.as_str(), f.number.as_deref()), (Kind::Flight, "2027-04-02T18:25", Some("XY 1234")));
        assert_eq!((f.from.as_ref().unwrap().code.as_deref(), f.to.as_ref().unwrap().code.as_deref()), (Some("GOT"), Some("AMS")));
        assert_eq!(f.end.as_deref(), Some("2027-04-02T20:10"));

        let cars = body(examples(), &mail("Example Cars <rentals@cars.example.com>", "Reservation 77-1203"), &fixture("car-rental.txt"));
        let c = &cars[0];
        assert_eq!((c.kind, c.start.as_str(), c.end.as_deref()), (Kind::RentalCar, "2027-05-20T09:00", Some("2027-05-24T17:30")));
        assert_eq!(c.from.as_ref().unwrap().name.as_deref(), Some("Sampleton Airport, desk 4"));
        assert_eq!(c.name.as_deref(), Some("Example Cars"));

        // A salon in Swedish, the year left out: from the mail's date.
        let salon = body(examples(), &mail("salon@salon.example.com", "Bokningsbekräftelse"), &fixture("salon-booking.txt"));
        let s = &salon[0];
        assert_eq!((s.kind, s.start.as_str(), s.end.as_deref()), (Kind::Event, "2027-03-04T14:30", Some("2027-03-04T15:15")));
        assert_eq!((s.name.as_deref(), s.place.as_ref().unwrap().name.as_deref()), (Some("Klippning"), Some("Example Salong")));
        assert_eq!(s.place.as_ref().unwrap().address.as_deref(), Some("Exempelgatan 1, 123 45 Exempelstad"));
    }

    #[test]
    fn a_ticket_in_a_pdf() {
        let pdf = vec![fixture("coach-ticket.txt")];
        let m = mail("tickets@coach.example.com", "Your e-ticket");
        let got = examples().bookings(&m, &Texts { body: "See the attached ticket.", pdfs: &pdf, ..Default::default() });
        assert_eq!(got.len(), 1);
        let b = &got[0];
        assert_eq!((b.kind, b.start.as_str(), b.number.as_deref()), (Kind::Bus, "2027-06-01T08:00", Some("X12")));
        assert_eq!(b.people, ["Carol Example"]);
        // The same text in the body: the rule reads PDFs only.
        assert!(body(examples(), &m, &pdf[0]).is_empty());
        // PDFs' text is worth reading for this sender only.
        assert!(examples().reads_pdfs_for("tickets@coach.example.com"));
        assert!(!examples().reads_pdfs_for("no-reply@rail.example.com") && !examples().reads_pdfs_for(""));
    }

    #[test]
    fn a_rule_that_does_not_match_yields_nothing() {
        let rail = fixture("rail-confirmation.txt");
        // Another sender, a look-alike domain, a missing marker, a changed layout.
        for (from, subject, text) in [
            ("no-reply@rail.example.org", "Booking confirmation", rail.clone()),
            ("no-reply@notrail.example.com", "Booking confirmation", rail.clone()),
            ("no-reply@rail.example.com", "Newsletter", rail.clone()),
            ("no-reply@rail.example.com", "Booking confirmation", rail.replace("Your journey", "Your trip")),
            ("no-reply@rail.example.com", "Booking confirmation", rail.replace("Departs", "Leaves")),
            ("no-reply@rail.example.com", "Booking confirmation", rail.replace("From:", "Origin:")),
        ] {
            assert!(body(examples(), &mail(from, subject), &text).is_empty(), "{from} {subject}");
        }
        // Cancelled.
        let got = body(examples(), &mail("no-reply@rail.example.com", "Booking confirmation"), &format!("{rail}\nThis booking has been cancelled."));
        assert!(got.iter().all(|b| b.status == Status::Cancelled) && !got.is_empty());
    }

    #[test]
    fn bad_rules_are_refused() {
        let base = "id = \"x\"\nkind = \"train\"\nfrom = [\"x.example.com\"]\n";
        let start = "[fields]\nstart = '(?P<day>\\d+) (?P<month>\\w+)'\n";
        assert!(Rule::parse(&format!("{base}{start}")).is_ok());
        for bad in [
            format!("{base}[fields]\nfrom = '(.+)'\n"),
            format!("{base}[fields]\nstart = '(\\d+)'\n"),
            format!("{base}{start}from = 'no group'\n"),
            format!("{base}{start}color = '(.+)'\n"),
            format!("{base}{start}from = '(unclosed'\n"),
            format!("{base}{start}from = '(a{{1000}}){{1000}}'\n"),
            format!("{}{start}", base.replace("train", "boat")),
            format!("{}{start}", base.replace("x.example.com", "someone@example.com")),
            format!("{base}surprise = 1\n{start}"),
            format!("{base}each = '^'\n{start}"),
            format!("{base}each = '(Outbound)?'\n{start}"),
        ] {
            assert!(Rule::parse(&bad).is_err(), "{bad}");
        }
        assert!(Rules::parse(&[("a", &format!("{base}{start}")), ("b", &format!("{base}{start}"))]).is_err(), "one id twice");
    }

    #[test]
    fn a_text_of_many_parts_stays_bounded() {
        // Every line starts a part, each a complete journey but for the
        // reference and the people, which only the top of the text has:
        // these were once read again over the whole text for every part.
        let rule = Rule::parse(
            "id = \"x\"\nkind = \"train\"\nfrom = [\"x.example.com\"]\neach = '^Go'\n[fields]\n\
             start = '(?P<day>\\d+) (?P<month>\\w+) (?P<hour>\\d+):(?P<minute>\\d+)'\nfrom = 'from (\\w+)'\nto = 'to (\\w+)'\n\
             reference = 'Ref ([A-Z]+)'\npeople = 'Passenger: (.+)'\n",
        )
        .unwrap();
        let mut text = String::from("Ref ABC\nPassenger: Alice Example\n");
        let mut i = 0;
        while text.len() < MAX_TEXT {
            text.push_str(&format!("Go {} March 07:{:02} from A{i} to B{i}\n", i % 28 + 1, i % 60));
            i += 1;
        }
        let started = std::time::Instant::now();
        let got = Rules(vec![rule]).bookings(&mail("a@x.example.com", "Booking"), &Texts { body: &text, ..Default::default() });
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "took {:?}", started.elapsed());
        assert!(!got.is_empty() && got.len() <= MAX_BOOKINGS, "{}", got.len());
        assert!(got.iter().all(|b| b.reference.as_deref() == Some("ABC") && b.people == ["Alice Example"]));
    }

    #[test]
    fn senders_and_text() {
        assert_eq!(domain_of("Example <a@Mail.Example.COM>").as_deref(), Some("mail.example.com"));
        assert_eq!(domain_of("a@example.com").as_deref(), Some("example.com"));
        assert_eq!(domain_of("nobody"), None);
        // Several addresses: the first one's.
        assert_eq!(domain_of("a@example.net, b@rail.example.com").as_deref(), Some("example.net"));
        assert_eq!(domain_of("A <a@example.net>, B <b@rail.example.com>").as_deref(), Some("example.net"));
        assert_eq!(domain_of("\"Rail, Example\" <b@rail.example.com>").as_deref(), Some("rail.example.com"));
        assert_eq!(domain_of("a@example.net>b@rail.example.com"), None);
        assert_eq!(domain_of("\"a@x\"@rail.example.com").as_deref(), Some("rail.example.com"));
        assert_eq!(plain("  a \u{a0} b \n\n\n\t c  \n"), "a b\n\nc\n");
        assert!(plain(&"é".repeat(MAX_TEXT)).len() <= MAX_TEXT + 1);
        assert!(examples().any_for("x@rail.example.com") && !examples().any_for("x@example.net"));
    }

    fn sj(subject: &str, text: &str) -> Vec<Booking> {
        body(builtin(), &mail("SJ <no-reply@info.sj.se>", subject), text)
    }

    #[test]
    fn an_sj_confirmation() {
        let got = sj("Bokningsbekräftelse ABC123XY", &fixture("sj-confirmation.txt"));
        assert_eq!(got.len(), 1, "{got:#?}");
        let b = &got[0];
        assert_eq!((b.kind, b.status, b.start.as_str(), b.end.as_deref()), (Kind::Train, Status::Confirmed, "2027-03-12T07:05", Some("2027-03-12T10:12")));
        assert_eq!(b.from.as_ref().unwrap().name.as_deref(), Some("Stockholm Central"));
        assert_eq!(b.to.as_ref().unwrap().name.as_deref(), Some("Göteborg Central"));
        assert_eq!((b.number.as_deref(), b.reference.as_deref(), b.name.as_deref()), (Some("421"), Some("ABC123XY"), Some("SJ")));
        // The traveller, not who booked.
        assert_eq!(b.people, ["Alice Example"]);
        // From the tickets' sender too (the same domain), but not from another.
        assert!(!builtin().any_for("no-reply@sj.example.com") && builtin().any_for("noreply@ticket.sj.se"));
    }

    #[test]
    fn an_sj_round_trip_with_two_travellers() {
        // A second journey after the first, in the same layout, and two travellers.
        let text = fixture("sj-confirmation.txt")
            .replace(
                "Resenär\n\nAlice Example\n\nVuxen\n",
                "Göteborg Central-Stockholm Central\n\nSön 14 mars 2027\n\n22:40 Göteborg Central\n\nSJ Nattåg, tåg 3941, Liggvagn\n\n06:15 Stockholm Central\n\n\
                 Resenär\n\nAlice Example\n\nVuxen\n\nBob Example\n\nBarn\n",
            );
        let got = sj("Bokningsbekräftelse ABC123XY", &text);
        assert_eq!(got.len(), 2, "{got:#?}");
        let (out, back) = (&got[0], &got[1]);
        assert_eq!((out.start.as_str(), out.number.as_deref()), ("2027-03-12T07:05", Some("421")));
        // Overnight: it arrives the next day.
        assert_eq!((back.start.as_str(), back.end.as_deref(), back.number.as_deref()), ("2027-03-14T22:40", Some("2027-03-15T06:15"), Some("3941")));
        assert_eq!(back.from.as_ref().unwrap().name.as_deref(), Some("Göteborg Central"));
        assert_eq!(back.to.as_ref().unwrap().name.as_deref(), Some("Stockholm Central"));
        assert_eq!(back.reference.as_deref(), Some("ABC123XY"));
        for b in &got {
            assert_eq!(b.people, ["Alice Example", "Bob Example"]);
        }
    }

    #[test]
    fn other_sj_mail_gives_nothing() {
        let text = fixture("sj-confirmation.txt");
        // A reminder before the trip and the tickets mail may hold the same
        // journey, but have another subject; a changed layout reads nothing.
        for (subject, text) in [
            ("Snart dags för din resa", text.clone()),
            ("Biljetter till bokning ABC123XY", "Bokningsnummer: ABC123XY\n\nHej!\n\nDet här mejlet innehåller dina biljetter.\n".to_string()),
            ("Bokningsbekräftelse ABC123XY", text.replace("Tack för att du reser med oss", "Välkommen")),
            ("Bokningsbekräftelse ABC123XY", text.replace("tåg 421", "tågnummer 421")),
            ("Bokningsbekräftelse ABC123XY", text.replace("Fre 12 mars 2027", "12/3")),
        ] {
            assert!(sj(subject, &text).is_empty(), "{subject}");
        }
        let got = sj("Avbokningsbekräftelse ABC123XY", &text);
        assert!(!got.is_empty() && got.iter().all(|b| b.status == Status::Cancelled));
    }

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rave-itinerary-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_administrators_rule_files() {
        let dir = scratch_dir("rules");
        let rail = include_str!("../rules/examples/example-rail.toml");
        std::fs::write(dir.join("10-rail.toml"), rail).unwrap();
        // Broken, too large, not a rule file, not UTF-8, an id twice, a directory.
        std::fs::write(dir.join("20-broken.toml"), rail.replace("example-rail", "broken").replace("\"train\"", "\"boat\"")).unwrap();
        std::fs::write(dir.join("30-large.toml"), format!("{rail}\n#{}\n", "x".repeat(MAX_RULE_FILE))).unwrap();
        std::fs::write(dir.join("notes.txt"), "not read").unwrap();
        std::fs::write(dir.join("40-binary.toml"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::write(dir.join("50-again.toml"), rail).unwrap();
        std::fs::create_dir(dir.join("60-dir.toml")).unwrap();
        // A link to a directory is skipped; one to a rule file is read.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("60-dir.toml"), dir.join("65-link-dir.toml")).unwrap();
            let elsewhere = scratch_dir("rules-target");
            std::fs::write(elsewhere.join("air.toml"), include_str!("../rules/examples/example-air.toml")).unwrap();
            std::os::unix::fs::symlink(elsewhere.join("air.toml"), dir.join("80-air.toml")).unwrap();
        }
        // A syntax error: where, not what the file says.
        std::fs::write(dir.join("90-syntax.toml"), "id = \"secret-looking value\nkind = 1\n").unwrap();
        // A fix for a built-in rule: the same id.
        let fix = include_str!("../rules/sj.toml").replace(r#"markers = ["Bokningsnummer", "Tack för att du reser med oss"]"#, r#"markers = ["Bokningsnummer"]"#);
        std::fs::write(dir.join("70-sj.toml"), &fix).unwrap();

        let (rules, log) = Rules::builtin_with_dir(&dir).unwrap();
        let skipped: Vec<&str> = log.iter().filter_map(|l| if let Loaded::Skipped { file, .. } = l { Some(file.as_str()) } else { None }).collect();
        let mut expected = vec!["20-broken.toml", "30-large.toml", "40-binary.toml", "50-again.toml", "60-dir.toml"];
        if cfg!(unix) {
            expected.push("65-link-dir.toml");
        }
        expected.push("90-syntax.toml");
        assert_eq!(skipped, expected, "{log:#?}");
        let syntax = log.iter().find_map(|l| if let Loaded::Skipped { file, reason } = l { (file == "90-syntax.toml").then_some(reason) } else { None }).unwrap();
        assert!(syntax.starts_with("not a valid rule file (line 1, column ") && !syntax.contains("secret"), "{syntax}");
        assert!(log.contains(&Loaded::Added { file: "10-rail.toml".into(), id: "example-rail".into() }));
        assert!(log.contains(&Loaded::Replaced { file: "70-sj.toml".into(), id: "sj".into() }));
        assert!(matches!(&log[1], Loaded::Skipped { reason, .. } if reason.contains("unknown kind boat")), "{log:#?}");
        assert!(matches!(&log[4], Loaded::Skipped { reason, .. } if reason.contains("10-rail.toml")), "{log:#?}");
        // The built-in rule once, the administrator's in its place.
        let ids: Vec<&str> = rules.0.iter().map(|r| r.id.as_str()).collect();
        let theirs = if cfg!(unix) { ["example-rail", "example-air"].as_slice() } else { ["example-rail"].as_slice() };
        assert_eq!((ids.len(), ids[0], &ids[BUILTIN.len()..]), (BUILTIN.len() + theirs.len(), "sj", theirs), "{ids:?}");
        assert_eq!(rules.0[0].markers, ["bokningsnummer"]);
        // Both read mail.
        let m = mail("no-reply@rail.example.com", "Booking confirmation");
        assert_eq!(body(&rules, &m, &fixture("rail-confirmation.txt")).len(), 2);
        let text = fixture("sj-confirmation.txt").replace("Tack för att du reser med oss", "Hej");
        assert!(sj("Bokningsbekräftelse ABC123XY", &text).is_empty(), "the built-in rule wants the marker");
        assert_eq!(body(&rules, &mail("no-reply@info.sj.se", "Bokningsbekräftelse ABC123XY"), &text).len(), 1);

        // No such directory: an error, the caller keeps the built-in rules.
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(Rules::builtin_with_dir(&dir).is_err());
    }
}

#[cfg(test)]
mod senders;
