//! The document date read from a file's text (Paperless' "created"): every
//! date written in a Swedish or English way is a candidate, and the one
//! that reads most like the document's own date wins.
//!
//! - Formats: `2026-12-22`, `2026/12/22`, `22/12/2026`, `22.12.2026`,
//!   `22-12-2026`, two-digit years (`22.12.26`), `22 december 2026`,
//!   `22 dec. 2026`, `den 22 december 2026`, `December 22, 2026`,
//!   `Dec 22nd 2026`. Numbers with `/` are day first unless the first one
//!   cannot be a day's month (`12/22/2026` is then US month first).
//! - Each candidate is scored by the words before it: on its line (the
//!   nearest such word wins: `Fakturadatum 1/12 Förfallodatum 31/12`), or,
//!   for a date at the start of its line, the word above it in the same
//!   column (a table's header). Document-date words (Datum, Fakturadatum,
//!   Invoice date, Date, Issued, ...) raise it; due dates, periods, birth
//!   dates and the like lower it, so they are only taken when there is
//!   nothing better. Then: earlier in the text, written with the month's
//!   name, four-digit years and not far in the future count a little.

use chrono::{Datelike, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

/// Months by name, Swedish and English, full and short (lower case).
fn month_of(word: &str) -> Option<u32> {
    let w = word.trim_end_matches('.').to_lowercase();
    let m = match w.as_str() {
        "januari" | "january" | "jan" => 1,
        "februari" | "february" | "feb" => 2,
        "mars" | "march" | "mar" => 3,
        "april" | "apr" => 4,
        "maj" | "may" => 5,
        "juni" | "june" | "jun" => 6,
        "juli" | "july" | "jul" => 7,
        "augusti" | "august" | "aug" => 8,
        "september" | "sept" | "sep" => 9,
        "oktober" | "october" | "okt" | "oct" => 10,
        "november" | "nov" => 11,
        "december" | "dec" => 12,
        _ => return None,
    };
    Some(m)
}

const MONTHS: &str = r"(?:januari|january|jan|februari|february|feb|mars|march|mar|april|apr|maj|may|juni|june|jun|juli|july|jul|augusti|august|aug|september|sept|sep|oktober|october|okt|oct|november|nov|december|dec)\.?";

static ISO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^\d.,/-])((\d{4})([-/.])(\d{1,2})([-/.])(\d{1,2}))").expect("regex"));
static NUMERIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^\d.,/-])((\d{1,2})([./-])(\d{1,2})([./-])(\d{4}|\d{2}))").expect("regex"));
static DAY_MONTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)(?:^|[^\p{{L}}\d])((\d{{1,2}})(?:\.|:e|:a|st|nd|rd|th)?\s+(?:of\s+)?({MONTHS})\s*,?\s+(\d{{4}}))\b")).expect("regex"));
static MONTH_DAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)(?:^|[^\p{{L}}\d])(({MONTHS})\s+(\d{{1,2}})(?:st|nd|rd|th)?\s*,?\s+(\d{{4}}))\b")).expect("regex")
});

/// Words that say the date after them is the document's own, strongest first.
const DOC_WORDS: &[(&str, i32)] = &[
    ("fakturadatum", 14),
    ("invoice date", 14),
    ("kvittodatum", 14),
    ("receipt date", 14),
    ("dokumentdatum", 14),
    ("document date", 14),
    ("date of issue", 14),
    ("issue date", 14),
    ("utfärdandedatum", 14),
    ("utfärdad", 12),
    ("utfärdat", 12),
    ("issued", 12),
    ("orderdatum", 11),
    ("order date", 11),
    ("köpdatum", 11),
    ("purchase date", 11),
    ("beslutsdatum", 11),
    ("avtalsdatum", 11),
    ("utskriftsdatum", 9),
    ("dated", 10),
    ("datum", 10),
    ("date", 9),
    ("den", 3),
];

/// Words that say it is some other date: these lose to any other.
const OTHER_WORDS: &[&str] = &[
    "förfallodatum",
    "förfallodag",
    "förfaller",
    "förfall",
    "betalas senast",
    "betala senast",
    "sista betalningsdag",
    "sista dag",
    "senast",
    "due date",
    "payment due",
    "due",
    "pay by",
    "expiry",
    "expires",
    "giltig till",
    "giltigt till",
    "giltig t.o.m",
    "valid until",
    "valid to",
    "valid through",
    "t.o.m",
    "tom",
    "till och med",
    "period",
    "perioden",
    "from",
    "fr.o.m",
    "leveransdatum",
    "delivery date",
    "född",
    "födelsedatum",
    "date of birth",
    "born",
    "dob",
    "deklarationsdag",
    "utbetalningsdag",
];

/// How near before a date a word may be on its line, in characters.
const LINE_REACH: usize = 48;
/// How far apart a header word and a date may be in columns.
const COLUMN_REACH: usize = 12;

#[derive(Debug, Clone, PartialEq)]
struct Found {
    date: NaiveDate,
    /// Byte offset in the text.
    at: usize,
    /// Written with the month's name.
    named: bool,
    two_digit_year: bool,
}

fn full_year(y: i32, today: NaiveDate) -> i32 {
    if y >= 100 {
        return y;
    }
    // 26 is 2026 up to a year ahead of today, else the 1900s.
    if 2000 + y <= today.year() + 1 { 2000 + y } else { 1900 + y }
}

fn plausible(d: NaiveDate, today: NaiveDate) -> bool {
    d.year() >= 1950 && d.year() <= today.year() + 10
}

/// Whether a number ends at `end`: no digit after it, nor a separator
/// and a digit (`22.12.2026.5`, `2026-11-28-3`).
fn ends_there(text: &str, end: usize) -> bool {
    let mut rest = text[end..].chars();
    match (rest.next(), rest.next()) {
        (Some(c), _) if c.is_ascii_digit() => false,
        (Some('.' | ',' | '-' | '/'), Some(d)) if d.is_ascii_digit() => false,
        _ => true,
    }
}

fn candidates(text: &str, today: NaiveDate) -> Vec<Found> {
    let mut out = Vec::new();
    let mut push = |at: usize, y: i32, m: u32, d: u32, named: bool, two: bool| {
        if let Some(date) = NaiveDate::from_ymd_opt(y, m, d).filter(|d| plausible(*d, today)) {
            out.push(Found { date, at, named, two_digit_year: two });
        }
    };
    for c in ISO.captures_iter(text) {
        let Some(all) = c.get(1) else { continue };
        if c[3] != c[5] || !ends_there(text, all.end()) {
            continue;
        }
        let (Ok(y), Ok(m), Ok(d)) = (c[2].parse::<i32>(), c[4].parse::<u32>(), c[6].parse::<u32>()) else { continue };
        push(all.start(), y, m, d, false, false);
    }
    for c in NUMERIC.captures_iter(text) {
        let Some(all) = c.get(1) else { continue };
        // The same separator twice (22.12.2026, not 22.12-2026).
        if c[3] != c[5] || !ends_there(text, all.end()) {
            continue;
        }
        let (Ok(a), Ok(b), Ok(y)) = (c[2].parse::<u32>(), c[4].parse::<u32>(), c[6].parse::<i32>()) else { continue };
        let two = c[6].len() == 2;
        let y = full_year(y, today);
        // Day first (Swedish and British); month first only when the
        // second number cannot be a month (12/22/2026).
        let (d, m) = if b > 12 && a <= 12 { (b, a) } else { (a, b) };
        push(all.start(), y, m, d, false, two);
    }
    for c in DAY_MONTH.captures_iter(text) {
        let Some(all) = c.get(1) else { continue };
        let (Ok(d), Some(m), Ok(y)) = (c[2].parse::<u32>(), month_of(&c[3]), c[4].parse::<i32>()) else { continue };
        push(all.start(), y, m, d, true, false);
    }
    for c in MONTH_DAY.captures_iter(text) {
        let Some(all) = c.get(1) else { continue };
        let (Some(m), Ok(d), Ok(y)) = (month_of(&c[2]), c[3].parse::<u32>(), c[4].parse::<i32>()) else { continue };
        push(all.start(), y, m, d, true, false);
    }
    out.sort_by_key(|f| f.at);
    out.dedup_by_key(|f| f.at);
    out
}

/// Whether `word`, found at `i` in `hay`, is a word there: it starts one
/// (not "date" in "uppdatera"), and a short one ends there too ("tom" is
/// not "Tomas" nor "tomt", "den" not "Dennis"); longer ones may go on
/// ("senast" in "senaste").
fn word_at(hay: &str, i: usize, word: &str) -> bool {
    let starts = hay[..i].chars().next_back().is_none_or(|c| !c.is_alphabetic());
    let ends = word.chars().count() > 4 || hay[i + word.len()..].chars().next().is_none_or(|c| !c.is_alphabetic());
    starts && ends
}

/// The keyword nearest the end of `before` (lower case), as (score, is
/// another kind of date); `None`: none.
fn nearest_word(before: &str) -> Option<(i32, bool)> {
    let mut best: Option<(usize, usize, i32, bool)> = None; // (end, len, score, other)
    let mut consider = |word: &str, score: i32, other: bool| {
        for (i, _) in before.match_indices(word) {
            if !word_at(before, i, word) {
                continue;
            }
            let end = i + word.len();
            // Nearest the date wins; at the same place the longer word
            // ("förfallodatum" over "datum" inside it cannot happen as it
            // must start a word, but "due date" over "date" can).
            let better = match best {
                None => true,
                Some((e, l, _, _)) => end > e || (end == e && word.len() > l),
            };
            if better {
                best = Some((end, word.len(), score, other));
            }
        }
    };
    for (w, s) in DOC_WORDS {
        consider(w, *s, false);
    }
    for w in OTHER_WORDS {
        consider(w, -12, true);
    }
    best.map(|(_, _, s, o)| (s, o))
}

/// The score of the date at `at` from the words around it.
fn context_score(text: &str, at: usize) -> i32 {
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &text[line_start..at];
    let near: String = {
        let chars: Vec<char> = prefix.chars().collect();
        let from = chars.len().saturating_sub(LINE_REACH);
        chars[from..].iter().collect::<String>().to_lowercase()
    };
    if let Some((s, _)) = nearest_word(&near) {
        return s;
    }
    // No word before it on its line: the header above it, in the same
    // column (a table).
    if line_start > 0 {
        let column = prefix.chars().count();
        let above_end = line_start.saturating_sub(1);
        let above_start = text[..above_end].rfind('\n').map_or(0, |i| i + 1);
        let above = text[above_start..above_end].to_lowercase();
        let mut best: Option<(usize, i32)> = None;
        let mut look = |word: &str, score: i32| {
            for (i, _) in above.match_indices(word) {
                if !word_at(&above, i, word) {
                    continue;
                }
                let col = above[..i].chars().count();
                let dist = col.abs_diff(column);
                if dist <= COLUMN_REACH && best.is_none_or(|(d, s)| dist < d || (dist == d && score.abs() > s.abs())) {
                    best = Some((dist, score));
                }
            }
        };
        for (w, s) in DOC_WORDS {
            look(w, *s);
        }
        for w in OTHER_WORDS {
            look(w, -12);
        }
        if let Some((_, s)) = best {
            return s;
        }
    }
    0
}

/// The document's date in `text`, if it has one; `today` keeps dates
/// far in the future (and two-digit years) in check.
pub fn extract(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    // Only the start of a long text: a document's date is on its first pages.
    let text = match text.char_indices().nth(20_000) {
        Some((i, _)) => &text[..i],
        None => text,
    };
    let found = candidates(text, today);
    let len = text.len().max(1) as f64;
    found
        .iter()
        .map(|f| {
            let mut score = context_score(text, f.at) as f64;
            // Earlier is likelier (up to 2 points for the very start).
            score += 2.0 * (1.0 - f.at as f64 / len);
            if f.named {
                score += 1.0;
            }
            if f.two_digit_year {
                score -= 2.0;
            }
            if f.date > today + chrono::Days::new(31) {
                score -= 4.0;
            }
            (score, f)
        })
        // Best score; the earliest of equals (max_by keeps the last, so compare positions).
        .max_by(|(a, fa), (b, fb)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal).then(fb.at.cmp(&fa.at)))
        .map(|(_, f)| f.date)
}

/// The date written at the very start of `s` (after spaces), in any of the
/// formats [`extract`] reads; for a value after a label (the payment
/// details' due date).
pub fn at_start(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    let s = s.trim_start();
    let head = match s.char_indices().nth(40) {
        Some((i, _)) => &s[..i],
        None => s,
    };
    candidates(head, today).into_iter().find(|f| f.at == 0).map(|f| f.date)
}

/// `extract` as `YYYY-MM-DD`, with today's date.
pub fn extract_iso(text: &str) -> Option<String> {
    extract(text, chrono::Utc::now().date_naive()).map(|d| d.format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()
    }

    fn get(text: &str) -> Option<String> {
        extract(text, today()).map(|d| d.format("%Y-%m-%d").to_string())
    }

    #[test]
    fn formats() {
        for (text, want) in [
            ("2026-12-22", "2026-12-22"),
            ("Datum: 2026/12/22", "2026-12-22"),
            ("22/12/2026", "2026-12-22"),
            ("22.12.2026", "2026-12-22"),
            ("22-12-2026", "2026-12-22"),
            ("22.12.26", "2026-12-22"),
            ("3.4.2025", "2025-04-03"),
            ("22 december 2026", "2026-12-22"),
            ("Stockholm den 22 december 2026", "2026-12-22"),
            ("22 dec. 2026", "2026-12-22"),
            ("22. Dec 2026", "2026-12-22"),
            ("1 maj 2025", "2025-05-01"),
            ("5 okt 2024", "2024-10-05"),
            ("Dec 22, 2026", "2026-12-22"),
            ("December 22nd 2026", "2026-12-22"),
            ("March 3, 2025", "2025-03-03"),
            ("12/22/2026", "2026-12-22"),
        ] {
            assert_eq!(get(text).as_deref(), Some(want), "{text}");
        }
    }

    #[test]
    fn not_dates() {
        for text in [
            "",
            "Totalt 1 234,50 kr",
            "Version 1.2.3",
            "Telefon 08-123 45 67",
            "Personnummer 19800101-1234",
            "32/13/2026",
            "2026-13-01",
            "Ordernummer 12345678",
            "IP 192.168.1.20",
            "Belopp 22.12.2026.5",
        ] {
            assert_eq!(get(text), None, "{text}");
        }
    }

    /// Invoices, receipts and letters as their text comes out of a PDF or
    /// the OCR: the document's own date, not the due date nor others.
    #[test]
    fn samples() {
        let cases: &[(&str, &str)] = &[
            (
                "Faktura\nFakturanummer 10234\nFakturadatum 2026-11-28\nFörfallodatum 2026-12-28\nAtt betala 1 250,00 kr",
                "2026-11-28",
            ),
            ("Faktura\nFörfallodatum: 2026-12-28\nFakturadatum: 2026-11-28\n", "2026-11-28"),
            ("Fakturadatum      Förfallodatum      OCR\n2026-11-28        2026-12-28         123456789\n", "2026-11-28"),
            ("Förfallodatum      Fakturadatum\n2026-12-28         2026-11-28\n", "2026-11-28"),
            ("INVOICE\nInvoice date: 03/11/2026\nDue date: 03/12/2026\nTotal EUR 99.00", "2026-11-03"),
            ("Payment due Dec 30, 2026\nInvoice date Nov 30, 2026", "2026-11-30"),
            ("KVITTO\nICA Supermarket Exempel\n2026-12-20 14:32\nMjölk 15,90\nTOTALT 15,90", "2026-12-20"),
            ("Receipt\n20.12.2026 14:32\nCoffee 3.50\nThank you", "2026-12-20"),
            ("Exempel AB\nGöteborg 15 oktober 2026\n\nHej,\nvi bekräftar ditt avtal som gäller till 2027-10-15.", "2026-10-15"),
            ("Dear customer,\nLondon, 4 March 2025\nYour policy is valid until 4 March 2026.", "2025-03-04"),
            ("Lönespecifikation\nPeriod 2026-11-01 - 2026-11-30\nUtbetalningsdag 2026-11-25\nDatum 2026-11-20", "2026-11-20"),
            ("Kontoutdrag\nPerioden 2026-11-01 – 2026-11-30\nUtskriftsdatum 2026-12-01", "2026-12-01"),
            // Only a due date: that one, rather than nothing.
            ("Betala senast 2026-12-31\nBelopp 400 kr", "2026-12-31"),
            ("Namn: Exempel Person\nFödd 1980-01-01\nIntyg utfärdat 2026-06-01", "2026-06-01"),
            ("Order confirmation\nOrder date: December 1, 2026\nEstimated delivery date: December 9, 2026", "2026-12-01"),
            // Updated dates in a footer lose to the date at the top.
            ("Avtal\n2026-02-14\n\n...\nSenast uppdaterad 2026-03-01", "2026-02-14"),
            // A date far in the future (a contract's end) loses to an earlier one.
            ("Hyresavtal 2026-01-10\nAvtalet löper till 2031-01-10", "2026-01-10"),
            ("Tack för ditt köp!\nKöpdatum: 2026-12-02\nGaranti t.o.m. 2028-12-02", "2026-12-02"),
            ("Date: 22nd December 2026\nPlease pay by 5th January 2027", "2026-12-22"),
            ("Kallelse\nDatum\n2026-12-15\nTid 10:00", "2026-12-15"),
            ("OCR-nummer 4455667788\nFörfallodag 2027-01-31\n2026-12-30", "2026-12-30"),
            // A name or word that starts like a short keyword is not it
            // ("tom" is "till och med", not Tomas).
            ("Mottagare: Kundnummer 555 Tomas Exempel 2026-03-14\nRef 2026-03-20", "2026-03-14"),
            ("Exempel Energi AB    Faktura 2026-12-05\nMätperiod 2026-11-01 - 2026-11-30\nSista betalningsdag 2026-12-31", "2026-12-05"),
        ];
        let mut right = 0;
        for (text, want) in cases {
            let got = get(text);
            assert_eq!(got.as_deref(), Some(*want), "{text}");
            right += 1;
        }
        assert_eq!(right, cases.len());
    }

    #[test]
    fn two_digit_years_and_ambiguity() {
        // Day first when both could be months.
        assert_eq!(get("05/04/2026").as_deref(), Some("2026-04-05"));
        // Two-digit years: up to a year ahead is this century.
        assert_eq!(get("01.02.27").as_deref(), Some("2027-02-01"));
        assert_eq!(get("01.02.85").as_deref(), Some("1985-02-01"));
        // A four-digit year beats a two-digit one elsewhere.
        assert_eq!(get("Ref 01.02.03\n2026-05-05").as_deref(), Some("2026-05-05"));
    }
}
