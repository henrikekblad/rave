//! The texts of the mails to bookers, their guests and the people in a
//! meeting poll, in the reader's language: one catalog per interface
//! language (`mail_text/<lang>.json`, flat keys, `{name}` placeholders),
//! built into the binary, as the pushes' (`rave_push::push_text`).
//!
//! The language is the one the booker booked in, or the poll's participant
//! last answered in, on the public page (the page's interface language,
//! sent with the booking or the answer and kept with it); without one (a
//! booking from before, a booking's guests, someone invited to a poll who
//! never opened it) the owner's own language in Rave (`rave_core::lang`).
//! The mails to the owner are in the owner's language. A key a catalog
//! lacks comes from English.
//!
//! Dates are written with the catalog's own weekday and month names and
//! order (`date.*`, `weekday.*`, `month.*`), times on the 24-hour clock.

use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Utc};
use chrono_tz::Tz;

/// The catalogs, by interface language code (`rave_core::lang::LANGS`).
const CATALOGS: [(&str, &str); 13] = [
    ("en", include_str!("en.json")),
    ("sv", include_str!("sv.json")),
    ("da", include_str!("da.json")),
    ("de", include_str!("de.json")),
    ("es", include_str!("es.json")),
    ("fi", include_str!("fi.json")),
    ("fr", include_str!("fr.json")),
    ("it", include_str!("it.json")),
    ("nb", include_str!("nb.json")),
    ("nl", include_str!("nl.json")),
    ("pt", include_str!("pt.json")),
    ("ru", include_str!("ru.json")),
    ("zh-Hans", include_str!("zh-Hans.json")),
];

type Catalog = HashMap<String, String>;

static PARSED: LazyLock<HashMap<&'static str, Catalog>> = LazyLock::new(|| {
    CATALOGS
        .iter()
        .map(|(lang, json)| {
            // The catalogs are checked by the tests: a broken one is a build that never ships.
            let map: Catalog = serde_json::from_str(json).unwrap_or_default();
            (*lang, map)
        })
        .collect()
});

/// The language a public page sent, if Rave has it (kept with the booking
/// or the poll's participant); anything else is none, and the owner's
/// language is used.
pub fn given(lang: Option<&str>) -> Option<&'static str> {
    lang.map(str::trim).and_then(rave_core::lang::supported)
}

/// The owner's own language in Rave (`rave_core::lang::lang_for`).
pub async fn owner_lang(services: &rave_app::Services, owner_hash: &str) -> &'static str {
    rave_core::lang::lang_for(&services.db_pool_manager, Some(&services.server_db), owner_hash).await
}

/// One reader's mail texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Texts {
    lang: &'static str,
}

impl Texts {
    /// English, the fallback.
    pub const EN: Texts = Texts { lang: "en" };

    pub fn new(lang: &str) -> Self {
        Texts { lang: rave_core::lang::supported(lang).unwrap_or("en") }
    }

    /// The kept language, else `fallback` (the owner's).
    pub fn kept_or(kept: Option<&str>, fallback: &str) -> Self {
        Texts::new(given(kept).unwrap_or(fallback))
    }

    pub fn lang(&self) -> &'static str {
        self.lang
    }

    /// The raw text of `key`, from English when this catalog lacks it (and
    /// empty when English does too).
    pub fn raw(&self, key: &str) -> &'static str {
        PARSED.get(self.lang).and_then(|c| c.get(key)).or_else(|| PARSED.get("en").and_then(|c| c.get(key))).map(String::as_str).unwrap_or("")
    }

    /// `key` with its placeholders filled in.
    pub fn get(&self, key: &str, args: &[(&str, &str)]) -> String {
        fill(self.raw(key), args)
    }

    /// `key` with the one placeholder `{title}` (the subjects).
    pub fn titled(&self, key: &str, title: &str) -> String {
        self.get(key, &[("title", title)])
    }

    /// `Hello,`, or `Hello Dana,` with a name.
    pub fn hello(&self, name: Option<&str>) -> String {
        match name {
            Some(n) => self.get("helloName", &[("name", n)]),
            None => self.raw("hello").to_string(),
        }
    }

    /// A day as this language writes it in full: `Monday 1 March 2027`.
    pub fn date(&self, d: chrono::NaiveDate) -> String {
        let weekday = self.raw(&format!("weekday.{}", d.weekday().number_from_monday()));
        let month = self.raw(&format!("month.{}", d.month()));
        self.get("date.full", &[("weekday", weekday), ("day", &d.day().to_string()), ("month", month), ("year", &d.year().to_string())])
    }

    /// A time from `t` to `end` on `zone`: `Monday 1 March 2027, 09:00–10:00
    /// (Europe/Stockholm)`, the end's day too when it is another.
    pub fn when(&self, t: DateTime<Utc>, end: DateTime<Utc>, zone: Tz) -> String {
        let (s, e) = (t.with_timezone(&zone), end.with_timezone(&zone));
        let (start, finish) = (s.format("%H:%M").to_string(), e.format("%H:%M").to_string());
        if s.date_naive() == e.date_naive() {
            self.get("date.sameDay", &[("date", &self.date(s.date_naive())), ("start", &start), ("end", &finish), ("zone", zone.name())])
        } else {
            self.get("date.days", &[("date", &self.date(s.date_naive())), ("start", &start), ("endDate", &self.date(e.date_naive())), ("end", &finish), ("zone", zone.name())])
        }
    }

    /// A moment on `zone`, with the zone's abbreviation: `Monday 1 March
    /// 2027, 17:00 (CET)`.
    pub fn at(&self, t: DateTime<Utc>, zone: Tz) -> String {
        let l = t.with_timezone(&zone);
        self.get("date.at", &[("date", &self.date(l.date_naive())), ("time", &l.format("%H:%M").to_string()), ("zone", &l.format("%Z").to_string())])
    }
}

/// `s` with its first letter a capital (a date on a line of its own: some
/// languages write weekdays in lower case).
pub fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Put `args` into `template`'s `{name}` placeholders, in one pass: a value
/// (a page's title, a booker's name) that looks like a placeholder stays
/// as it is.
fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}').and_then(|j| args.iter().find(|(n, _)| *n == &after[..j]).map(|(_, v)| (j, v))) {
            Some((j, value)) => {
                out.push_str(value);
                rest = &after[j + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
