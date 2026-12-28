//! The Files search query: the mail search syntax where it fits. `tag:`
//! (and `-tag:`), `type:docs|sheets|slides|pdf|images|other` (and `-type:`),
//! `name:`, `in:` (a folder's name or path below My files, or `trash`),
//! `from:` (the sender, for mail attachments), `larger:`/`smaller:` (`500k`,
//! `10M`, `1G` or bytes), `before:`/`after:` (as in mail: `2026-12-01`,
//! `2026-12`, `2026`, `today`, `last-week`, ...), `content:` (words that
//! must be in the file's text), `sort:` (`name`, `newest`, `oldest`,
//! `largest`, `smallest`, `type`: the order of My files' results instead
//! of the best match first, for a saved view), and free text: words that
//! must all be in the name or the text (`name:` for the name only). Unknown
//! operators are free text.
//!
//! Document fields (`super::docs`): `correspondent:` (contains, and
//! `-correspondent:`), `type:` with a document type's name (any value that
//! is not a file kind; `doctype:` always), `asn:`, `field:<name>` (has a
//! value), `field:<name>:<value>` (text contains, a select's option, a
//! boolean, a date or month, or `>100`, `<=50`, ... on numbers, amounts and
//! dates), `amount>100` (any amount field; also `amount:>100`), and
//! `date:` (a day, month or year). `date:`, `after:` and `before:` use the
//! document date where a file has one, else its last change.
//!
//! Paperless-ngx's (Whoosh) date forms: `created:` (as `date:`), `added:`
//! (when the file came into Rave) and `modified:` (its last change) take a
//! day, month or year, `today`, `yesterday`, `this month`, `previous
//! quarter`, ... (quoted when there is a blank), a time relative to now
//! (`-1 month`, `-2 weeks`: from then until now) or a range `[A to B]` of
//! any of these and `now`, either end open with `*` or left out
//! (`created:[-1 month to now]`, `added:[* to 2026-01-01]`). `date:` takes
//! the same. The text is the Files search index's (`crate::search::files`);
//! where there is none (mail attachments, chat files) free text is matched
//! against the name only.

use crate::db::tags::MessageTag;
use chrono::{DateTime, Datelike, Days, Months, NaiveDate, Utc};

use rave_search::query_syntax::{parse_date_range, parse_date_start, split_operator, tokenize_query_brackets};

/// A comparison on a number or date (`>100`, `<=2026-12`, `=5`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
}

impl Cmp {
    /// The comparison at the start of `s`, and the rest.
    fn split(s: &str) -> Option<(Cmp, &str)> {
        for (p, c) in [(">=", Cmp::Ge), ("<=", Cmp::Le), (">", Cmp::Gt), ("<", Cmp::Lt), ("=", Cmp::Eq)] {
            if let Some(rest) = s.strip_prefix(p) {
                return Some((c, rest.trim()));
            }
        }
        None
    }

    fn holds(self, a: f64, b: f64) -> bool {
        match self {
            Cmp::Gt => a > b,
            Cmp::Ge => a >= b,
            Cmp::Lt => a < b,
            Cmp::Le => a <= b,
            Cmp::Eq => (a - b).abs() < 0.005,
        }
    }
}

/// `field:<name>[:<value>]`.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldFilter {
    /// Lower case.
    pub name: String,
    /// Lower case; `None`: any value.
    pub value: Option<String>,
}

/// `amount>100`, `amount:<=50`.
fn amount_filter(token: &str) -> Option<(Cmp, f64)> {
    let lower = token.to_lowercase();
    let rest = lower.strip_prefix("amount")?;
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let (cmp, num) = Cmp::split(rest)?;
    Some((cmp, super::docs::store::parse_decimal(num)?))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct FileQuery {
    /// Lower-case words the name (or, for My files, the text) must contain.
    pub words: Vec<String>,
    /// `name:`: lower-case words the name must contain.
    pub name_words: Vec<String>,
    /// `content:`: words the file's text must contain.
    pub content_words: Vec<String>,
    pub tags: Vec<String>,
    pub not_tags: Vec<String>,
    pub kinds: Vec<&'static str>,
    pub not_kinds: Vec<&'static str>,
    /// Lower case.
    pub folder: Option<String>,
    /// `in:trash`.
    pub trash: bool,
    /// Lower case.
    pub from: Option<String>,
    pub larger: Option<u64>,
    pub smaller: Option<u64>,
    pub after: Option<i64>,
    pub before: Option<i64>,
    /// `date:`, `created:`: [start, end] (seconds), of the document date
    /// (else the last change).
    pub date: Option<(i64, i64)>,
    /// `added:`: [start, end] of when the file came into Rave.
    pub added: Option<(i64, i64)>,
    /// `modified:`: [start, end] of the last change.
    pub modified: Option<(i64, i64)>,
    /// `correspondent:` (lower case, contained).
    pub correspondents: Vec<String>,
    pub not_correspondents: Vec<String>,
    /// `type:` with a document type, `doctype:` (lower case, the whole name).
    pub doc_types: Vec<String>,
    pub not_doc_types: Vec<String>,
    pub asn: Option<i64>,
    pub fields: Vec<FieldFilter>,
    /// `amount>100`: some amount field compares so.
    pub amounts: Vec<(Cmp, f64)>,
    /// `sort:`; `None`: the best match first.
    pub sort: Option<ResultOrder>,
}

/// `sort:` of a Files search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultOrder {
    /// A to Z.
    Name,
    /// Last changed first.
    Newest,
    Oldest,
    Largest,
    Smallest,
    /// By type (folders, documents, ...), then name.
    Type,
}

impl ResultOrder {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "name" => Self::Name,
            "newest" | "modified" | "date" => Self::Newest,
            "oldest" => Self::Oldest,
            "largest" | "size" => Self::Largest,
            "smallest" => Self::Smallest,
            "type" | "kind" => Self::Type,
            _ => return None,
        })
    }
}

/// `500k`, `10M`, `1.5G`, `2048` (bytes); KB/MB/GB too, powers of 1024.
pub fn parse_size(value: &str) -> Option<u64> {
    let v = value.trim().to_ascii_lowercase();
    let v = v.strip_suffix('b').filter(|s| !s.is_empty() && !s.ends_with(|c: char| c.is_ascii_digit())).unwrap_or(&v);
    let (num, mult) = match v.chars().last()? {
        'k' => (&v[..v.len() - 1], 1024f64),
        'm' => (&v[..v.len() - 1], 1024f64 * 1024.0),
        'g' => (&v[..v.len() - 1], 1024f64 * 1024.0 * 1024.0),
        _ => (v, 1f64),
    };
    let n: f64 = num.parse().ok()?;
    (n.is_finite() && n >= 0.0).then_some((n * mult) as u64)
}

/// The UTC day's first second.
fn day_start(d: NaiveDate) -> i64 {
    d.and_hms_opt(0, 0, 0).map_or(0, |t| t.and_utc().timestamp())
}

/// `-1 month`, `-2 weeks`, `+3 days`, `-1year`: now moved so (the sign is
/// needed; units: minute(s)/min, hour(s)/h, day(s)/d, week(s)/w, month(s)/mo,
/// year(s)/y).
fn relative_time(s: &str, now: DateTime<Utc>) -> Option<i64> {
    let (back, rest) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => return None,
    };
    let rest = rest.trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let n: u32 = rest[..digits].parse().ok()?;
    let unit = rest[digits..].trim();
    let t = match unit {
        "min" | "mins" | "minute" | "minutes" => {
            let d = chrono::Duration::minutes(n.into());
            if back { now.checked_sub_signed(d) } else { now.checked_add_signed(d) }
        }
        "h" | "hour" | "hours" => {
            let d = chrono::Duration::hours(n.into());
            if back { now.checked_sub_signed(d) } else { now.checked_add_signed(d) }
        }
        "d" | "day" | "days" | "w" | "week" | "weeks" => {
            let days = Days::new(if unit.starts_with('w') { u64::from(n) * 7 } else { n.into() });
            if back { now.checked_sub_days(days) } else { now.checked_add_days(days) }
        }
        "mo" | "month" | "months" | "y" | "yr" | "year" | "years" => {
            let months = Months::new(if unit.starts_with('y') { n.checked_mul(12)? } else { n });
            if back { now.checked_sub_months(months) } else { now.checked_add_months(months) }
        }
        _ => None,
    }?;
    Some(t.timestamp())
}

/// One end of a Whoosh date, as [start, end]: `now`, `today`, `yesterday`,
/// `this week|month|year`, `previous week|month|quarter|year`, a relative
/// time (a single second), or what `date:` takes.
fn date_point(value: &str, now: i64) -> Option<(i64, i64)> {
    let s = value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let now_t = DateTime::from_timestamp(now, 0)?;
    let today = now_t.date_naive();
    // [a, b) as seconds.
    let span = |a: NaiveDate, b: NaiveDate| Some((day_start(a), day_start(b) - 1));
    let week = today - Days::new(today.weekday().num_days_from_monday().into());
    let month = today.with_day(1)?;
    let quarter = month.with_month0(month.month0() / 3 * 3)?;
    let year = NaiveDate::from_ymd_opt(today.year(), 1, 1)?;
    match s.as_str() {
        "now" => return Some((now, now)),
        "today" => return span(today, today + Days::new(1)),
        "yesterday" => return span(today - Days::new(1), today),
        "this week" => return span(week, week + Days::new(7)),
        "this month" => return span(month, month + Months::new(1)),
        "this quarter" => return span(quarter, quarter + Months::new(3)),
        "this year" => return span(year, year + Months::new(12)),
        "previous week" => return span(week - Days::new(7), week),
        "previous month" => return span(month - Months::new(1), month),
        "previous quarter" => return span(quarter - Months::new(3), quarter),
        "previous year" => return span(year - Months::new(12), year),
        _ => {}
    }
    if let Some(t) = relative_time(&s, now_t) {
        return Some((t, t));
    }
    parse_date_range(&s)
}

/// A date operator's value as [start, end] at `now`: a [`date_point`], a
/// relative time alone meaning from then until now, or `[A to B]` (`to` in
/// any case; an end left out or `*` is open).
fn date_value(value: &str, now: i64) -> Option<(i64, i64)> {
    let v = value.trim();
    let Some(inner) = v.strip_prefix('[') else {
        if let Some(t) = DateTime::from_timestamp(now, 0).and_then(|n| relative_time(&v.to_lowercase(), n)) {
            return Some((t.min(now), t.max(now)));
        }
        return date_point(v, now);
    };
    let inner = inner.strip_suffix(']').unwrap_or(inner);
    let words: Vec<&str> = inner.split_whitespace().collect();
    let at = words.iter().position(|w| w.eq_ignore_ascii_case("to"))?;
    // `None`: open.
    let end = |part: &[&str]| Some(part.join(" ")).filter(|p| !p.is_empty() && p != "*");
    let start = match end(&words[..at]) {
        None => i64::MIN,
        Some(a) => date_point(&a, now)?.0,
    };
    let stop = match end(&words[at + 1..]) {
        None => i64::MAX,
        Some(b) => date_point(&b, now)?.1,
    };
    Some((start, stop))
}

/// Both of two [start, end] ranges.
fn narrow(old: Option<(i64, i64)>, new: (i64, i64)) -> Option<(i64, i64)> {
    Some(old.map_or(new, |(a, b)| (a.max(new.0), b.min(new.1))))
}

fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

pub fn parse(input: &str) -> FileQuery {
    parse_at(input, now_epoch())
}

/// [`parse`] with relative dates (`-1 month`, `today`) from `now`.
pub fn parse_at(input: &str, now: i64) -> FileQuery {
    let mut q = FileQuery::default();
    for token in tokenize_query_brackets(input) {
        let (negated, bare) = match token.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, token.as_str()),
        };
        if !negated && let Some(a) = amount_filter(bare) {
            q.amounts.push(a);
            continue;
        }
        let Some((op, value)) = split_operator(bare) else {
            q.words.extend(token.to_lowercase().split_whitespace().map(str::to_string));
            continue;
        };
        let lower = value.to_lowercase();
        let handled = match (op.to_lowercase().as_str(), negated) {
            ("tag" | "label", false) => {
                q.tags.push(lower);
                true
            }
            ("tag" | "label", true) => {
                q.not_tags.push(lower);
                true
            }
            ("type", n) => match super::kinds::parse_kind(&lower) {
                Some(k) if n => {
                    q.not_kinds.push(k);
                    true
                }
                Some(k) => {
                    q.kinds.push(k);
                    true
                }
                // Not a file kind: a document type.
                None if n => {
                    q.not_doc_types.push(lower.trim().to_string());
                    true
                }
                None => {
                    q.doc_types.push(lower.trim().to_string());
                    true
                }
            },
            ("doctype", n) => {
                (if n { &mut q.not_doc_types } else { &mut q.doc_types }).push(lower.trim().to_string());
                true
            }
            ("correspondent", n) => {
                (if n { &mut q.not_correspondents } else { &mut q.correspondents }).push(lower.trim().to_string());
                true
            }
            ("asn", false) => lower.trim().trim_start_matches('#').parse::<i64>().map(|a| q.asn = Some(a)).is_ok(),
            ("field", false) => {
                let (name, v) = match lower.split_once(':') {
                    Some((n, v)) => (n.trim().to_string(), Some(v.trim().to_string()).filter(|v| !v.is_empty())),
                    None => (lower.trim().to_string(), None),
                };
                let named = !name.is_empty();
                if named {
                    q.fields.push(FieldFilter { name, value: v });
                }
                named
            }
            ("date" | "created", false) => date_value(&value, now).map(|r| q.date = narrow(q.date, r)).is_some(),
            ("added", false) => date_value(&value, now).map(|r| q.added = narrow(q.added, r)).is_some(),
            ("modified", false) => date_value(&value, now).map(|r| q.modified = narrow(q.modified, r)).is_some(),
            ("name" | "filename", false) => {
                q.name_words.extend(lower.split_whitespace().map(str::to_string));
                true
            }
            ("content" | "text", false) if !lower.trim().is_empty() => {
                q.content_words.extend(lower.split_whitespace().map(str::to_string));
                true
            }
            ("in" | "folder", false) if lower == "trash" => {
                q.trash = true;
                true
            }
            ("in" | "folder", false) => {
                q.folder = Some(lower.trim_matches('/').to_string());
                true
            }
            ("from", false) => {
                q.from = Some(lower);
                true
            }
            ("sort" | "order", false) => ResultOrder::parse(&lower).map(|o| q.sort = Some(o)).is_some(),
            ("larger", false) | ("smaller", true) => parse_size(&value).map(|s| q.larger = Some(s)).is_some(),
            ("smaller", false) | ("larger", true) => parse_size(&value).map(|s| q.smaller = Some(s)).is_some(),
            ("after", n) | ("before", n) => match parse_date_start(&value) {
                Some(epoch) if (op.eq_ignore_ascii_case("after")) != n => {
                    q.after = Some(epoch);
                    true
                }
                Some(epoch) => {
                    q.before = Some(epoch);
                    true
                }
                None => false,
            },
            _ => false,
        };
        if !handled {
            q.words.extend(token.to_lowercase().split_whitespace().map(str::to_string));
        }
    }
    q
}

/// What a candidate (a file, or a mail attachment) shows to the query.
pub struct Candidate<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub size: u64,
    /// Seconds: the file's document date or else its last change, the
    /// message's date.
    pub time: i64,
    /// Seconds: when the file came into Rave (the message's date).
    pub added: i64,
    /// Seconds: the file's last change (the message's date).
    pub modified: i64,
    pub folder: bool,
    /// The folder path it is in, lower case, `/`-separated (empty at the top).
    pub path: &'a str,
    pub tags: &'a [MessageTag],
    /// Sender (name and address), for mail attachments.
    pub from: Option<&'a str>,
    /// Its document fields (My files' files that have any).
    pub doc: Option<&'a super::docs::Doc>,
}

impl FileQuery {
    /// Whether the candidate matches, the free text in its name: for what
    /// has no text in an index (mail attachments, chat files), where
    /// `content:` matches nothing.
    pub fn matches(&self, c: &Candidate) -> bool {
        self.content_words.is_empty() && self.name_has_words(c.name) && self.matches_filters(c)
    }

    /// Whether a document field is asked for (`correspondent:`, a
    /// document `type:`, `asn:`, `field:`, `amount>`).
    pub fn has_doc_filters(&self) -> bool {
        !self.correspondents.is_empty()
            || !self.not_correspondents.is_empty()
            || !self.doc_types.is_empty()
            || !self.not_doc_types.is_empty()
            || self.asn.is_some()
            || !self.fields.is_empty()
            || !self.amounts.is_empty()
    }

    fn matches_doc(&self, doc: Option<&super::docs::Doc>) -> bool {
        let empty = super::docs::Doc::default();
        let d = doc.unwrap_or(&empty);
        let corr = d.correspondent.as_deref();
        if !self.correspondents.iter().all(|c| corr.is_some_and(|x| x.contains(c.as_str()))) {
            return false;
        }
        if self.not_correspondents.iter().any(|c| corr.is_some_and(|x| x.contains(c.as_str()))) {
            return false;
        }
        let ty = d.doc_type.as_deref();
        if !self.doc_types.iter().all(|t| ty == Some(t.as_str())) || self.not_doc_types.iter().any(|t| ty == Some(t.as_str())) {
            return false;
        }
        if self.asn.is_some() && self.asn != d.asn {
            return false;
        }
        if !self.fields.iter().all(|f| d.fields.iter().any(|(name, kind, value, num)| *name == f.name && field_value_matches(kind, value, *num, f.value.as_deref()))) {
            return false;
        }
        self.amounts.iter().all(|(cmp, want)| d.fields.iter().any(|(_, kind, _, num)| kind == "monetary" && num.is_some_and(|n| cmp.holds(n, *want))))
    }

    /// Free text or `content:` was given: the text index has a say.
    pub fn has_text(&self) -> bool {
        !self.words.is_empty() || !self.content_words.is_empty()
    }

    /// Every free-text word is in the name (also when there are none).
    pub fn name_has_words(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.words.iter().all(|w| name.contains(w.as_str()))
    }

    /// Everything but the free text and `content:`: the operators, and the
    /// `name:` words.
    pub fn matches_filters(&self, c: &Candidate) -> bool {
        let name = c.name.to_lowercase();
        if !self.name_words.iter().all(|w| name.contains(w.as_str())) {
            return false;
        }
        let tag_hit = |want: &String| c.tags.iter().any(|t| t.name.to_lowercase() == *want || t.id.eq_ignore_ascii_case(want));
        if !self.tags.iter().all(tag_hit) || self.not_tags.iter().any(tag_hit) {
            return false;
        }
        let kind = if c.folder { "folder" } else { super::kinds::kind_of(c.name, c.mime) };
        if (!self.kinds.is_empty() && !self.kinds.contains(&kind)) || self.not_kinds.contains(&kind) {
            return false;
        }
        if let Some(folder) = &self.folder {
            let inside = c.path == folder || c.path.starts_with(&format!("{folder}/")) || c.path.split('/').any(|l| l == folder);
            if !inside {
                return false;
            }
        }
        if let Some(from) = &self.from
            && !c.from.is_some_and(|f| f.to_lowercase().contains(from.as_str()))
        {
            return false;
        }
        let sized = self.larger.is_some() || self.smaller.is_some();
        if sized && c.folder {
            return false;
        }
        if self.larger.is_some_and(|l| c.size <= l) || self.smaller.is_some_and(|s| c.size >= s) {
            return false;
        }
        if self.after.is_some_and(|a| c.time < a) || self.before.is_some_and(|b| c.time >= b) {
            return false;
        }
        let outside = |range: Option<(i64, i64)>, t: i64| range.is_some_and(|(start, end)| t < start || t > end);
        if outside(self.date, c.time) || outside(self.added, c.added) || outside(self.modified, c.modified) {
            return false;
        }
        if self.has_doc_filters() && (c.folder || !self.matches_doc(c.doc)) {
            return false;
        }
        true
    }
}

/// Whether a field's value (lower case) matches `want` (lower case; `None`: any).
fn field_value_matches(kind: &str, value: &str, num: Option<f64>, want: Option<&str>) -> bool {
    let Some(want) = want else { return true };
    match kind {
        "number" | "monetary" => match Cmp::split(want) {
            Some((cmp, n)) => super::docs::store::parse_decimal(n).zip(num).is_some_and(|(n, v)| cmp.holds(v, n)),
            None => super::docs::store::parse_decimal(want).zip(num).is_some_and(|(n, v)| Cmp::Eq.holds(v, n)),
        },
        "date" => {
            let Some(v) = super::docs::store::date_epoch(value) else { return false };
            match Cmp::split(want) {
                Some((cmp, d)) => {
                    let Some((start, end)) = parse_date_range(d) else { return false };
                    match cmp {
                        Cmp::Gt => v > end,
                        Cmp::Ge => v >= start,
                        Cmp::Lt => v < start,
                        Cmp::Le => v <= end,
                        Cmp::Eq => v >= start && v <= end,
                    }
                }
                None => parse_date_range(want).is_some_and(|(start, end)| v >= start && v <= end),
            }
        }
        "boolean" => match want {
            "true" | "yes" | "ja" | "1" => value == "true",
            "false" | "no" | "nej" | "0" => value == "false",
            _ => false,
        },
        "select" => value == want,
        _ => value.contains(want),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand<'a>(name: &'a str, path: &'a str, tags: &'a [MessageTag]) -> Candidate<'a> {
        Candidate { name, mime: "", size: 2048, time: 1_700_000_000, added: 1_700_000_000, modified: 1_700_000_000, folder: false, path, tags, from: Some("Alice <alice@example.com>"), doc: None }
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("500k"), Some(512_000));
        assert_eq!(parse_size("10M"), Some(10 * 1024 * 1024));
        assert_eq!(parse_size("10MB"), Some(10 * 1024 * 1024));
        assert_eq!(parse_size("1.5g"), Some(1_610_612_736));
        assert_eq!(parse_size("2048"), Some(2048));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size("-1"), None);
    }

    #[test]
    fn operators() {
        let q = parse(r#"budget tag:Receipts -tag:old type:sheets -type:pdf in:"Projects/Specs" larger:1k smaller:1M after:2026-01-01 before:2027 name:q4 from:alice unknown:x"#);
        assert_eq!(q.words, ["budget", "unknown:x"]);
        assert_eq!(q.name_words, ["q4"]);
        let c = parse("content:invoice report tag:x");
        assert_eq!((c.words.as_slice(), c.content_words.as_slice()), (&["report".to_string()][..], &["invoice".to_string()][..]));
        assert!(c.has_text() && !parse("tag:x").has_text());
        assert_eq!((q.tags.as_slice(), q.not_tags.as_slice()), (&["receipts".to_string()][..], &["old".to_string()][..]));
        assert_eq!((q.kinds.as_slice(), q.not_kinds.as_slice()), (&["sheets"][..], &["pdf"][..]));
        assert_eq!(q.folder.as_deref(), Some("projects/specs"));
        assert_eq!((q.larger, q.smaller), (Some(1024), Some(1024 * 1024)));
        assert!(q.after.is_some() && q.before.is_some());
        assert_eq!(q.from.as_deref(), Some("alice"));
        assert_eq!(parse("in:trash"), FileQuery { trash: true, ..Default::default() });
        assert_eq!(q.sort, None);
    }

    #[test]
    fn sort_orders_a_saved_view() {
        assert_eq!(parse("in:Receipts sort:newest").sort, Some(ResultOrder::Newest));
        assert_eq!(parse("sort:NAME").sort, Some(ResultOrder::Name));
        assert_eq!(parse("sort:size type:pdf").sort, Some(ResultOrder::Largest));
        // Unknown orders are words, as unknown operators are.
        let q = parse("sort:random");
        assert_eq!((q.sort, q.words.as_slice()), (None, &["sort:random".to_string()][..]));
        // Not a filter: every candidate matches it.
        assert!(parse("sort:oldest").matches(&cand("a.txt", "", &[])));
    }

    #[test]
    fn matching() {
        let tags = [MessageTag { id: "t1".into(), name: "Receipts".into(), color: String::new(), keyword: String::new() }];
        let c = cand("Budget Q4.xlsx", "projects/specs", &tags);
        for yes in ["budget", "BUDGET q4", "tag:receipts", "type:sheets", "in:projects", "in:specs", "in:projects/specs", "larger:1k", "smaller:1M", "after:2023-01-01", "before:2024", "from:example.com"] {
            assert!(parse(yes).matches(&c), "{yes}");
        }
        for no in ["report", "tag:other", "-tag:receipts", "type:pdf", "-type:sheets", "in:proj", "in:other", "larger:1M", "smaller:1k", "after:2024", "before:2023", "from:bob"] {
            assert!(!parse(no).matches(&c), "{no}");
        }
        // Without a text index, `content:` finds nothing; `name:` is the name.
        assert!(!parse("content:budget").matches(&c));
        assert!(parse("name:budget").matches(&c) && !parse("name:report").matches(&c));
        assert!(parse("report").matches_filters(&c) && !parse("report").name_has_words(c.name));
        let folder = Candidate { folder: true, ..cand("Budget", "", &[]) };
        assert!(parse("budget").matches(&folder));
        assert!(!parse("type:sheets").matches(&folder));
        assert!(!parse("larger:0").matches(&folder));
    }

    fn doc() -> crate::files::docs::Doc {
        crate::files::docs::Doc {
            date: crate::files::docs::store::date_epoch("2026-11-28"),
            correspondent: Some("example energy ab".into()),
            doc_type: Some("invoice".into()),
            asn: Some(42),
            fields: vec![
                ("amount".into(), "monetary".into(), "1250.50".into(), Some(1250.5)),
                ("paid".into(), "boolean".into(), "true".into(), None),
                ("due".into(), "date".into(), "2026-12-28".into(), None),
                ("invoice no".into(), "string".into(), "inv-10234".into(), None),
                ("status".into(), "select".into(), "open".into(), None),
            ],
        }
    }

    #[test]
    fn document_operators() {
        let q = parse(r#"correspondent:energy -correspondent:bank type:Invoice -doctype:receipt asn:#42 field:Paid field:"Invoice no":inv amount>100 amount:<=2000 date:2026-11"#);
        assert_eq!(q.correspondents, ["energy"]);
        assert_eq!(q.not_correspondents, ["bank"]);
        assert_eq!((q.doc_types.as_slice(), q.not_doc_types.as_slice()), (&["invoice".to_string()][..], &["receipt".to_string()][..]));
        assert_eq!(q.asn, Some(42));
        assert_eq!(q.fields, [FieldFilter { name: "paid".into(), value: None }, FieldFilter { name: "invoice no".into(), value: Some("inv".into()) }]);
        assert_eq!(q.amounts, [(Cmp::Gt, 100.0), (Cmp::Le, 2000.0)]);
        assert!(q.date.is_some() && q.words.is_empty() && q.has_doc_filters());
        // A file kind stays a kind.
        assert_eq!(parse("type:pdf").kinds, ["pdf"]);
        assert!(!parse("type:pdf").has_doc_filters());
    }

    #[test]
    fn document_matching() {
        let d = doc();
        let time = d.date.unwrap();
        let c = Candidate { time, doc: Some(&d), ..cand("scan.pdf", "", &[]) };
        for yes in [
            "correspondent:energy",
            "correspondent:\"example energy\"",
            "-correspondent:bank",
            "type:invoice",
            "doctype:Invoice",
            "-type:receipt",
            "asn:42",
            "field:paid",
            "field:paid:yes",
            "field:amount:>1000",
            "field:amount:1250,50",
            "field:due:2026-12",
            "field:due:>2026-12-01",
            "field:due:<2027",
            "field:\"invoice no\":10234",
            "field:status:open",
            "amount>1000",
            "amount<=1250.50",
            "date:2026-11-28",
            "date:2026-11",
            "date:2026",
            "after:2026-11-01",
            "before:2026-12",
        ] {
            assert!(parse(yes).matches(&c), "{yes}");
        }
        for no in [
            "correspondent:bank",
            "-correspondent:energy",
            "type:receipt",
            "-type:invoice",
            "asn:41",
            "field:missing",
            "field:paid:no",
            "field:amount:<1000",
            "field:due:2027",
            "field:status:closed",
            "amount>2000",
            "date:2026-12",
            "after:2026-12-01",
            "before:2026-11-28",
        ] {
            assert!(!parse(no).matches(&c), "{no}");
        }
        // Without document fields (a mail attachment, a folder), document
        // operators find nothing.
        assert!(!parse("type:invoice").matches(&cand("scan.pdf", "", &[])));
        assert!(!parse("amount>0").matches(&cand("scan.pdf", "", &[])));
        let folder = Candidate { folder: true, doc: Some(&d), ..cand("Bills", "", &[]) };
        assert!(!parse("correspondent:energy").matches(&folder));
    }

    fn day(d: &str) -> i64 {
        crate::files::docs::store::date_epoch(d).unwrap()
    }

    #[test]
    fn paperless_date_forms() {
        // Wednesday 2026-12-23, noon UTC.
        let now = day("2026-12-23") + 12 * 3600;
        let range = |q: &str| parse_at(q, now).date;
        // Single values, as `date:`.
        assert_eq!(range("created:2026"), Some((day("2026-01-01"), day("2027-01-01") - 1)));
        assert_eq!(range("created:2026-03"), Some((day("2026-03-01"), day("2026-04-01") - 1)));
        assert_eq!(range("created:2026-03-14"), Some((day("2026-03-14"), day("2026-03-15") - 1)));
        assert_eq!(range("CREATED:today"), Some((day("2026-12-23"), day("2026-12-24") - 1)));
        assert_eq!(range("created:yesterday"), Some((day("2026-12-22"), day("2026-12-23") - 1)));
        // Paperless's named periods (quoted there).
        assert_eq!(range(r#"created:"this year""#), Some((day("2026-01-01"), day("2027-01-01") - 1)));
        assert_eq!(range(r#"created:"this month""#), Some((day("2026-12-01"), day("2027-01-01") - 1)));
        assert_eq!(range(r#"created:"previous week""#), Some((day("2026-12-14"), day("2026-12-21") - 1)));
        assert_eq!(range(r#"created:"previous month""#), Some((day("2026-11-01"), day("2026-12-01") - 1)));
        assert_eq!(range(r#"created:"previous quarter""#), Some((day("2026-07-01"), day("2026-10-01") - 1)));
        assert_eq!(range(r#"created:"previous year""#), Some((day("2025-01-01"), day("2026-01-01") - 1)));
        // Ranges: `to` in any case, relative ends, open ends.
        assert_eq!(range("created:[-1 month to now]"), Some((day("2026-11-23") + 12 * 3600, now)));
        assert_eq!(range("created:[-1 week TO now]"), Some((day("2026-12-16") + 12 * 3600, now)));
        assert_eq!(range("created:[-3 days to today]"), Some((day("2026-12-20") + 12 * 3600, day("2026-12-24") - 1)));
        assert_eq!(range("created:[-1 year to -6 months]"), Some((day("2025-12-23") + 12 * 3600, day("2026-06-23") + 12 * 3600)));
        assert_eq!(range("created:[-2weeks to now]"), Some((day("2026-12-09") + 12 * 3600, now)));
        assert_eq!(range("created:[* to 2026-01-01]"), Some((i64::MIN, day("2026-01-02") - 1)));
        assert_eq!(range("created:[2026-03 to]"), Some((day("2026-03-01"), i64::MAX)));
        assert_eq!(range("created:[2025 to 2026-02]"), Some((day("2025-01-01"), day("2026-03-01") - 1)));
        // A relative time alone: from then until now.
        assert_eq!(range("created:-3d"), Some((day("2026-12-20") + 12 * 3600, now)));
        // `date:` takes the same; two narrow each other.
        assert_eq!(range("date:[-1 month to now]"), range("created:[-1 month to now]"));
        assert_eq!(range("created:2026 date:2026-03"), Some((day("2026-03-01"), day("2026-04-01") - 1)));
        // The rest of the query is untouched by the blanks in the brackets.
        let q = parse_at("budget created:[-1 month to now] tag:bills", now);
        assert_eq!((q.words.as_slice(), q.tags.as_slice()), (&["budget".to_string()][..], &["bills".to_string()][..]));
        // Only the date operators take a bracket: after another one it is a
        // character, and the rest of the query stays its own.
        let q = parse_at("name:[draft tag:bills", now);
        assert_eq!(q.tags, ["bills".to_string()]);
        let q = parse_at("Modified:[2026-01 to 2026-02] tag:bills", now);
        assert_eq!((q.modified, q.tags.as_slice()), (Some((day("2026-01-01"), day("2026-03-01") - 1)), &["bills".to_string()][..]));
        // added: and modified: have ranges of their own.
        let q = parse_at("added:[-1 week to now] modified:2026-12", now);
        assert_eq!((q.date, q.added), (None, Some((day("2026-12-16") + 12 * 3600, now))));
        assert_eq!(q.modified, Some((day("2026-12-01"), day("2027-01-01") - 1)));
        // What cannot be read is text, as other unknown values.
        for bad in ["created:[soon to now]", "created:[-1 month]", "created:-1 fortnight", "created:someday"] {
            let q = parse_at(bad, now);
            assert!(q.date.is_none() && !q.words.is_empty(), "{bad}");
        }
    }

    #[test]
    fn paperless_dates_match_their_own_times() {
        let now = day("2026-12-23") + 12 * 3600;
        let c = Candidate { time: day("2026-12-10"), added: day("2026-12-20"), modified: day("2026-06-01"), ..cand("scan.pdf", "", &[]) };
        for yes in ["created:[-1 month to now]", "created:2026-12", "added:[-1 week to now]", "added:\"this month\"", "modified:[* to 2026-06-30]", "modified:2026"] {
            assert!(parse_at(yes, now).matches(&c), "{yes}");
        }
        for no in ["created:[-1 week to now]", "created:2025", "added:[* to 2026-12-19]", "modified:[-1 month to now]", "modified:\"this month\""] {
            assert!(!parse_at(no, now).matches(&c), "{no}");
        }
    }
}
