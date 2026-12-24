//! Payment details read from an invoice's text: IBANs and RF references
//! anywhere (their check digits say they are ones), Bankgiro and PlusGiro
//! numbers (Luhn), Norwegian account numbers (mod 11) and Danish
//! registration and account numbers after their labels, and the values
//! after the labels in [`super::vocab`]: due date, amount to pay, OCR
//! number, KID, Finnish or Swiss reference or another, payee.
//!
//! A value is looked for after its label on the same line (`Förfallodatum:
//! 2026-12-31`), else on the next line under it (a table's header row:
//! `Förfallodatum   Att betala` over `2026-12-31   1 250,00`).

use std::sync::LazyLock;

use chrono::NaiveDate;
use regex::Regex;

use super::checks;
use super::vocab;
use super::{Account, AccountKind, Amount, Details, Reference, ReferenceKind};

/// How far (characters) a value may start from its label's column on the
/// line under it.
const COLUMN_REACH: usize = 12;
/// Longest payee kept.
const MAX_PAYEE: usize = 120;
/// Longest hint in brackets passed over after a label (bytes, brackets
/// included).
const MAX_HINT: usize = 32;

/// `text` in lower case, each character only when its lower case is as
/// long (in bytes), so offsets in one are offsets in the other.
pub(super) fn lower_same(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mut l = c.to_lowercase();
        match (l.next(), l.next()) {
            (Some(x), None) if x.len_utf8() == c.len_utf8() => out.push(x),
            _ => out.push(c),
        }
    }
    out
}

/// Where `label` stands as a whole word in `lower`: (start, end).
fn label_at(lower: &str, label: &str) -> Vec<(usize, usize)> {
    lower
        .match_indices(label)
        .filter(|(i, _)| {
            let end = i + label.len();
            let before = lower[..*i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let after = lower[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
            before && after
        })
        .map(|(i, _)| (i, i + label.len()))
        .collect()
}

/// Every place one of `labels` stands, in text order (the longer label
/// where two start at the same place).
fn labels_at(lower: &str, labels: &[&str]) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = labels.iter().flat_map(|l| label_at(lower, l)).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    all.dedup_by_key(|a| a.0);
    all
}

/// What follows a label on its line once separators (`:`, `#`, dashes) and
/// filler words (`nr`, `nummer`) are passed: its byte offset.
fn value_start(text: &str, lower: &str, mut at: usize) -> usize {
    loop {
        let rest = &lower[at..];
        let skipped = rest.len() - rest.trim_start_matches([' ', '\t', ':', '.', '#', '=', '-', '–', '|', '\u{a0}']).len();
        at += skipped;
        let rest = &lower[at..];
        let filler = vocab::FILLER
            .iter()
            .find(|f| {
                rest.starts_with(**f) && rest[f.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric() || f.ends_with('.') || f.ends_with(')'))
            })
            .map(|f| f.len())
            // A hint in brackets (`Betalningsmottagare (endast namn)`,
            // `Att betala (SEK)`).
            .or_else(|| rest.starts_with('(').then(|| rest.find(')').filter(|e| *e <= MAX_HINT).map(|e| e + 1)).flatten());
        match filler {
            Some(n) if skipped > 0 => at += n,
            _ => break,
        }
        if at >= text.len() {
            break;
        }
    }
    at
}

/// Where the next label of any kind starts on the line, after `from` and
/// before `line_end`: a header row's next column.
fn next_label_at(lower: &str, from: usize, line_end: usize) -> Option<usize> {
    let line = &lower[..line_end];
    [
        vocab::DUE,
        vocab::AMOUNT,
        vocab::AMOUNT_TOTAL,
        vocab::AMOUNT_WEAK,
        vocab::OCR,
        vocab::KID,
        vocab::FI_REFERENCE,
        vocab::FI_REFERENCE_CHECKED,
        vocab::CH_REFERENCE_CHECKED,
        vocab::REFERENCE,
        vocab::PAYEE,
        vocab::BANKGIRO,
        vocab::PLUSGIRO,
        vocab::NO_ACCOUNT,
        vocab::DK_REG,
        vocab::BIC,
    ]
    .iter()
        .flat_map(|list| labels_at(line, list))
        .map(|(s, _)| s)
        .filter(|s| *s > from)
        .min()
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}

/// How values are looked for after their labels.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    /// Names: on the line below, a value starts a run of words, not inside
    /// one (`5050-5056 Example Finans AB` under `Betalningsmottagare`: not
    /// `Finans AB`, though nearer the label's column).
    names: bool,
    /// Numbers: on the line below, a value starts a run of digit groups,
    /// not inside one (`123 45 67-4`, not `45 67-4`).
    numbers: bool,
    /// Words that, right after the label, say its value is not the one
    /// looked for (`Totalt exkl. moms`, `Summa moms`): the label is passed
    /// over, its line below too.
    not_after: &'static [&'static str],
    /// Words that, right before the label, say its value is not the one
    /// looked for (`Er referens`, `Ihre Referenz`): the label is passed
    /// over.
    not_before: &'static [&'static str],
}

/// Whether `rest` (lower case, right after a label) starts with one of
/// `words`, a bracket or separators before it.
fn starts_with_word(rest: &str, words: &[&str]) -> bool {
    let rest = rest.trim_start_matches([' ', '\t', ':', '(', '-', '–', '\u{a0}']);
    words.iter().any(|w| rest.starts_with(w) && rest[w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric() || w.ends_with('.')))
}

/// The values after each of `labels` (in text order), parsed by `parse`
/// from the rest of the line after the label, else from the line below in
/// the label's column. Each label gives one value at most.
fn after_labels<T>(text: &str, lower: &str, labels: &[&str], parse: &dyn Fn(&str) -> Option<T>) -> Vec<T> {
    after_labels_with(text, lower, labels, parse, Look::default())
}

/// [`after_labels`], looking as `look` says.
fn after_labels_with<T>(text: &str, lower: &str, labels: &[&str], parse: &dyn Fn(&str) -> Option<T>, look: Look) -> Vec<T> {
    let mut out = Vec::new();
    for (start, end) in labels_at(lower, labels) {
        if starts_with_word(&lower[end..line_end(text, end)], look.not_after) {
            continue;
        }
        if !look.not_before.is_empty() {
            let before = lower[..start].trim_end_matches([' ', '\t', '\u{a0}']);
            let word: String = before.chars().rev().take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
            if look.not_before.contains(&word.as_str()) {
                continue;
            }
        }
        let from = value_start(text, lower, end);
        let le = line_end(text, end);
        if from < le
            && let Some(v) = parse(&text[from..le])
        {
            out.push(v);
            continue;
        }
        // The line under it (a blank line passed over), in the label's column.
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let col = text[line_start..start].chars().count();
        // The label's cell on the header row: to the next label on it (a
        // value line may be shifted, `Faktura 5286… 2026-11-30` under
        // `OCR/Fakturanummer Förfallodag`), else the label's own width.
        let reach_to = next_label_at(lower, end, le).map_or(end, |n| n.max(end));
        let width = text[start..reach_to].chars().count();
        let mut next = le + 1;
        if next < text.len() && text[next..].starts_with('\n') {
            next += 1;
        }
        if next >= text.len() {
            continue;
        }
        let next_end = line_end(text, next);
        let below = &text[next..next_end];
        // Value starts (a character after a space, or the line's first)
        // near the label's column, nearest first.
        let mut starts: Vec<(usize, usize)> = Vec::new();
        let mut prev_space = true;
        for (ci, (bi, c)) in below.char_indices().enumerate() {
            if !c.is_whitespace() && prev_space && ci + COLUMN_REACH >= col && ci <= col + width && !continues(&below[..bi], look) {
                starts.push((ci.abs_diff(col), bi));
            }
            prev_space = c.is_whitespace();
        }
        starts.sort();
        if let Some(v) = starts.iter().find_map(|(_, bi)| parse(&below[*bi..])) {
            out.push(v);
        }
    }
    out
}

/// Whether a value starting after `before` would go on the word before
/// it: a name after letters, a number after digits (as `look` says).
fn continues(before: &str, look: Look) -> bool {
    let Some(w) = before.trim_end().rsplit(' ').next().filter(|w| !w.is_empty()) else { return false };
    (look.names && w.chars().all(char::is_alphabetic)) || (look.numbers && w.chars().all(|c| c.is_ascii_digit()))
}

/// A date at the start of `s` that can be a due date (not years away).
fn due_at_start(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    super::date_at_start(s, today).filter(|d| super::plausible_due(*d, today))
}

static AMOUNT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:(?:(?:i|in)\s+)?(sek|eur|usd|gbp|nok|dkk|chf|pln|rub|kr\.?|€|us\$|\$|£)\s*)?(-?\d{1,3}(?:[ \u{a0}.,']\d{3})+(?:[.,]\d{1,2})?|-?\d+(?:[.,]\d{1,2})?)(?:\s*(sek|eur|usd|gbp|nok|dkk|chf|pln|rub|kr\.?|:-|€|us\$|\$|£|руб\.?|₽))?",
    )
    .expect("regex")
});

fn currency_of(word: &str) -> String {
    let w = word.trim_end_matches('.').to_lowercase();
    match w.as_str() {
        "kr" | ":-" => "SEK".into(),
        "€" => "EUR".into(),
        "$" | "us$" => "USD".into(),
        "£" => "GBP".into(),
        "руб" | "₽" => "RUB".into(),
        "" => String::new(),
        other => other.to_uppercase(),
    }
}

/// Words a whole number may stand before and still be an amount
/// (`Totalt 1250 inkl. moms`): what may follow it but the line's end.
const AFTER_WHOLE: &[&str] = &["inkl", "ink", "incl", "inc", "exkl", "excl", "moms", "vat", "mva", "mwst"];

/// Whether a number as written has no cents (`1 250`, `1.250`, not `12,50`).
fn whole_number(n: &str) -> bool {
    !n.rfind(['.', ',']).is_some_and(|i| n.len() - i - 1 <= 2)
}

/// The amount after the due date on its line (`Oss tillhanda 2026-12-31
/// 1 250,00 SEK`): with cents or a currency, so that a count of days
/// (`2026-12-31 30 dagar netto`) is not one.
fn amount_after_due(s: &str, today: NaiveDate) -> Option<Amount> {
    let words: Vec<&str> = s.trim_start().split(' ').collect();
    let k = (1..=words.len().min(3)).find(|k| due_at_start(&words[..*k].join(" "), today).is_some())?;
    let tail = words[k..].join(" ");
    let c = AMOUNT_RE.captures(tail.trim_start())?;
    let a = amount_at_start(&tail)?;
    (!a.currency.is_empty() || !whole_number(&c[2])).then_some(a)
}

/// An amount at the start of `s` (`1 250,00 kr`, `SEK 1250.00`, `€ 12.50`,
/// `i USD 25,00`).
pub fn amount_at_start(s: &str) -> Option<Amount> {
    let c = AMOUNT_RE.captures(s.trim_start())?;
    let all = c.get(0)?;
    let rest = &s.trim_start()[all.end()..];
    // Not the start of a longer number or word (a date, an account).
    if rest.chars().next().is_some_and(|ch| ch.is_alphanumeric() || ch == '-' || ch == '/') && c.get(3).is_none() {
        return None;
    }
    // A currency sign that goes with the next number (`2026 €12.00`).
    if c.get(3).is_some() && rest.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return None;
    }
    // A whole number without a currency ends its line or stands before
    // words of VAT; else it counts something else (`Sida 2 av 2`, `3 st`,
    // `30 dagar`) or is part of a date or a number (`May 4, 2026`).
    if whole_number(&c[2]) && c.get(1).is_none() && c.get(3).is_none() {
        let after = rest.trim_start();
        let word: String = after.chars().take_while(|ch| ch.is_alphabetic()).collect::<String>().to_lowercase();
        let ends = after.is_empty() || after.starts_with('\n');
        if !ends && !AFTER_WHOLE.contains(&word.as_str()) {
            return None;
        }
    }
    let value = crate::number::parse_decimal(&c[2])?;
    if !(value > 0.0 && value < 1e10) {
        return None;
    }
    let currency = c.get(1).or(c.get(3)).map(|m| currency_of(m.as_str())).unwrap_or_default();
    Some(Amount { value, currency })
}

/// Groups of digits at the start of `s`, single spaces between them
/// (`1234 5678 9012`): the groups.
fn digit_groups(s: &str) -> Vec<&str> {
    let s = s.trim_start();
    let mut groups = Vec::new();
    let mut rest = s;
    loop {
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            break;
        }
        groups.push(&rest[..n]);
        rest = &rest[n..];
        let after = rest.as_bytes();
        if after.len() >= 2 && after[0] == b' ' && after[1].is_ascii_digit() {
            rest = &rest[1..];
        } else {
            if after.first().is_some_and(|c| c.is_ascii_alphabetic()) {
                return Vec::new();
            }
            break;
        }
    }
    groups
}

/// Fewest digits of an OCR number read from the text: Bankgirot allows 2,
/// but a short number near the label is a house number or a page under it
/// (`Examplevägen 59 D 1234567890128` under `OCR-nummer`), and invoices
/// print longer ones.
const MIN_OCR: usize = 5;

/// An OCR number at the start of `s`: the most groups of digits that make
/// a Luhn-valid number of [`MIN_OCR`] to 25 digits; else the first group
/// (as many digits) as a reference without a check digit.
fn ocr_at_start(s: &str) -> Option<Reference> {
    let groups = digit_groups(s);
    for n in (1..=groups.len()).rev() {
        let digits: String = groups[..n].concat();
        if (MIN_OCR..=25).contains(&digits.len()) && checks::luhn(&digits) {
            return Some(Reference { kind: ReferenceKind::Ocr, value: digits });
        }
    }
    let first = groups.first()?;
    (MIN_OCR..=25).contains(&first.len()).then(|| Reference { kind: ReferenceKind::Other, value: first.to_string() })
}

/// A KID number at the start of `s`: all its groups of digits, when they
/// make a valid KID ([`checks::kid`], a mod 11 `-` at its end too) of at
/// least [`MIN_OCR`] characters. Not the first few groups only, nor a short
/// number: a check digit passes one time in ten by chance (as
/// [`checked_digits`]). Else the first group as a reference without a check
/// digit (as an OCR number's).
fn kid_at_start(s: &str) -> Option<Reference> {
    let groups = digit_groups(s);
    let first = groups.first()?;
    let digits = groups.concat();
    let after = &s.trim_start()[digits.len() + groups.len() - 1..];
    let kid = if after.starts_with('-') && !after[1..].starts_with(|c: char| c.is_ascii_digit()) { format!("{digits}-") } else { digits.clone() };
    if (MIN_OCR..=25).contains(&kid.len()) && checks::kid(&kid) {
        return Some(Reference { kind: ReferenceKind::Kid, value: kid });
    }
    if kid != digits && (MIN_OCR..=25).contains(&digits.len()) && checks::kid(&digits) {
        return Some(Reference { kind: ReferenceKind::Kid, value: digits });
    }
    (MIN_OCR..=25).contains(&first.len()).then(|| Reference { kind: ReferenceKind::Other, value: first.to_string() })
}

/// The groups of digits at the start of `s`, all of them, when they pass
/// `valid`: not the first few of them, whose check digit would pass one
/// time in ten by chance (`55958` of `55958 22432 94672`).
fn checked_digits(s: &str, valid: impl Fn(&str) -> bool) -> Option<String> {
    Some(digit_groups(s).concat()).filter(|d| !d.is_empty() && valid(d))
}

/// A Finnish reference at the start of `s` (or an RF reference), else a
/// reference of another kind as [`reference_at_start`] reads it.
fn fi_reference_at_start(s: &str) -> Option<Reference> {
    fi_checked_at_start(s).or_else(|| reference_at_start(s))
}

/// Only a Finnish reference (7-3-1) or an RF reference at the start of `s`.
fn fi_checked_at_start(s: &str) -> Option<Reference> {
    if let Some(value) = checked_digits(s, checks::fi_reference) {
        return Some(Reference { kind: ReferenceKind::FiReference, value });
    }
    rf_at_start(s)
}

/// Only a Swiss QR reference or an RF reference at the start of `s`.
fn ch_checked_at_start(s: &str) -> Option<Reference> {
    if let Some(value) = checked_digits(s, checks::qr_reference) {
        return Some(Reference { kind: ReferenceKind::QrReference, value });
    }
    rf_at_start(s)
}

/// An RF reference at the very start of `s`.
fn rf_at_start(s: &str) -> Option<Reference> {
    let s = s.trim_start();
    if !s.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("rf")) {
        return None;
    }
    rf_in(s.lines().next().unwrap_or_default())
}

/// A date at the start of a value (`2026-01-02`, `02.01.2026`): not a
/// reference (a table row's period stands before the reference under its
/// header).
static DATE_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{4}[-./]\d{1,2}[-./]\d{1,2}|\d{1,2}[-./]\d{1,2}[-./]\d{2,4})(?:$|[^\d])").expect("regex"));

/// A reference of another kind at the start of `s`: an RF reference, else
/// letters and digits (at least four digits, mostly digits). A group after
/// a space belongs to it when it holds a digit (`12345 67890`), not a name
/// after it (`1234567890 EXAMPLE AB`).
fn reference_at_start(s: &str) -> Option<Reference> {
    let s = s.trim_start();
    if DATE_START.is_match(s) {
        return None;
    }
    // An RF reference may have groups of letters only.
    if s.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("rf"))
        && let Some(rf) = rf_in(s.lines().next().unwrap_or_default())
    {
        return Some(rf);
    }
    let token: String = {
        let mut out = String::new();
        for (i, word) in s.split(' ').enumerate() {
            let mut part = String::new();
            let mut chars = word.chars().peekable();
            while let Some(c) = chars.next() {
                let joins = c == '-' && chars.peek().is_some_and(|n| n.is_ascii_alphanumeric());
                if c.is_ascii_alphanumeric() || joins {
                    part.push(c);
                } else {
                    break;
                }
            }
            if i > 0 && (part.is_empty() || !part.chars().any(|c| c.is_ascii_digit()) || out.len() >= 35) {
                break;
            }
            if i > 0 {
                out.push(' ');
            }
            out.push_str(&part);
            if part.len() < word.len() {
                break;
            }
        }
        out
    };
    if let Some(rf) = rf_in(&token) {
        return Some(rf);
    }
    let ok = |t: &str| {
        let digits = t.chars().filter(char::is_ascii_digit).count();
        let all = t.chars().filter(char::is_ascii_alphanumeric).count();
        digits >= 4 && digits * 2 >= all && all <= 35
    };
    let compact: String = token.chars().filter(|c| *c != ' ').collect();
    if ok(&compact) {
        return Some(Reference { kind: ReferenceKind::Other, value: compact });
    }
    let first = token.split(' ').next().unwrap_or_default();
    ok(first).then(|| Reference { kind: ReferenceKind::Other, value: first.to_string() })
}

/// A payee's name at the start of `s`: up to a gap of two spaces, a tab,
/// a label of another value (`Example AB Bankgiro 5050-5056`) or the end
/// of the line.
fn payee_at_start(s: &str) -> Option<String> {
    let s = s.trim_start();
    if s.starts_with('(') {
        return None;
    }
    let lower = lower_same(s);
    // An account on the line (the QR-bill's IBAN under `Konto / Zahlbar an`).
    if IBAN_START.is_match(s) {
        return None;
    }
    let others: [&[&str]; 12] = [
        vocab::DUE,
        vocab::AMOUNT,
        vocab::OCR,
        vocab::KID,
        vocab::FI_REFERENCE,
        vocab::REFERENCE,
        vocab::BANKGIRO,
        vocab::PLUSGIRO,
        vocab::NO_ACCOUNT,
        vocab::DK_REG,
        vocab::BIC,
        &["iban"],
    ];
    let label = others
        .iter()
        .flat_map(|list| labels_at(&lower, list))
        .map(|(at, _)| at)
        .filter(|at| *at > 0)
        .min();
    let end = [s.find("  "), s.find('\t'), s.find(" | "), label].into_iter().flatten().min().unwrap_or(s.len());
    let name = s[..end].trim().trim_end_matches([',', ';', '.']).trim();
    if name.is_empty() || !name.chars().any(char::is_alphabetic) || name.chars().count() > MAX_PAYEE {
        return None;
    }
    // A label of something else (a header row: the value is below).
    let lower = name.to_lowercase();
    if [vocab::DUE, vocab::AMOUNT, vocab::OCR, vocab::REFERENCE, vocab::BANKGIRO, vocab::PLUSGIRO].iter().any(|l| l.contains(&lower.as_str())) {
        return None;
    }
    Some(name.to_string())
}

static BG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(\d{3,4})-(\d{4})|(\d{7,8}))(?:$|[^\d-])").expect("regex"));
static PG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(\d{1,7}(?: \d{1,2})*)-(\d)|(\d{2,8}))(?:$|[^\d-])").expect("regex"));
static IBAN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^A-Za-z0-9])([a-z]{2}\d{2}(?: ?[a-z0-9]){11,32})").expect("regex"));
static RF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^A-Za-z0-9])(RF\d{2}(?: ?[A-Za-z0-9]){1,21})").expect("regex"));
static IBAN_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z]{2}\d{2} ?[A-Za-z0-9]{4}").expect("regex"));
static NO_ACCOUNT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})[. ]?(\d{2})[. ]?(\d{5})(?:$|[^\d.\-])").expect("regex"));
static DK_REG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})(?:$|[^\d\-])").expect("regex"));
static DK_REG_ACCOUNT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})(?: ?[-/] ?| )(\d{6,10})(?:$|[^\d\-])").expect("regex"));
static DK_ACCOUNT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4,10})(?:$|[^\d\-])").expect("regex"));
static BIC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([A-Z]{6}[A-Z0-9]{2}(?:[A-Z0-9]{3})?)(?:$|[^A-Za-z0-9])").expect("regex"));

fn bankgiro_at_start(s: &str) -> Option<Account> {
    let c = BG_RE.captures(s.trim_start())?;
    let digits = match (c.get(1), c.get(2), c.get(3)) {
        (Some(a), Some(b), _) => format!("{}{}", a.as_str(), b.as_str()),
        (_, _, Some(d)) => d.as_str().to_string(),
        _ => return None,
    };
    checks::bankgiro(&digits).then_some(Account { kind: AccountKind::Bankgiro, number: digits, bic: None })
}

fn plusgiro_at_start(s: &str) -> Option<Account> {
    let c = PG_RE.captures(s.trim_start())?;
    let digits = match (c.get(1), c.get(2), c.get(3)) {
        (Some(a), Some(b), _) => format!("{}{}", a.as_str().replace(' ', ""), b.as_str()),
        (_, _, Some(d)) => d.as_str().to_string(),
        _ => return None,
    };
    checks::plusgiro(&digits).then_some(Account { kind: AccountKind::Plusgiro, number: digits, bic: None })
}

/// A Norwegian account number at the start of `s` (`1234.56.78903`,
/// `1234 56 78903`, `12345678903`).
fn no_account_at_start(s: &str) -> Option<Account> {
    let c = NO_ACCOUNT_RE.captures(s.trim_start())?;
    let digits = format!("{}{}{}", &c[1], &c[2], &c[3]);
    checks::no_account(&digits).then_some(Account { kind: AccountKind::NoAccount, number: digits, bic: None })
}

/// A Danish registration and account number at the start of `s`
/// (`1234-0001234567`, `1234 0001234567`).
fn dk_reg_account_at_start(s: &str) -> Option<(String, String)> {
    DK_REG_ACCOUNT_RE.captures(s.trim_start()).map(|c| (c[1].to_string(), c[2].to_string()))
}

/// The longest valid one of the first `max` down to `min` characters of
/// `compact` (an IBAN or RF reference run into what follows it).
fn longest_valid(compact: &str, min: usize, valid: impl Fn(&str) -> bool) -> Option<String> {
    (min..=compact.len()).rev().map(|n| &compact[..n]).find(|c| valid(c)).map(str::to_string)
}

/// The first IBAN in the text.
fn iban_in(text: &str) -> Option<String> {
    IBAN_RE.captures_iter(text).find_map(|c| {
        let compact: String = c[1].chars().filter(|c| *c != ' ').collect::<String>().to_uppercase();
        match checks::iban_length(&compact[..2]) {
            Some(n) => (compact.len() >= n && checks::iban(&compact[..n])).then(|| compact[..n].to_string()),
            None => longest_valid(&compact, 15, checks::iban),
        }
    })
}

/// The first RF creditor reference in `text`.
fn rf_in(text: &str) -> Option<Reference> {
    RF_RE.captures_iter(text).find_map(|c| {
        let compact: String = c[1].chars().filter(|c| *c != ' ').collect::<String>().to_uppercase();
        longest_valid(&compact, 5, checks::rf).map(|value| Reference { kind: ReferenceKind::Rf, value })
    })
}

/// Bankgiro and PlusGiro numbers after their labels (a Bankgiro first),
/// else a Norwegian account number, else a Danish one.
pub fn giro(text: &str) -> Details {
    let lower = lower_same(text);
    // A PlusGiro number is written in groups (`123 45 67-4`): one starts a run.
    let groups = Look { numbers: true, ..Look::default() };
    let account = after_labels(text, &lower, vocab::BANKGIRO, &bankgiro_at_start)
        .into_iter()
        .next()
        .or_else(|| after_labels_with(text, &lower, vocab::PLUSGIRO, &plusgiro_at_start, groups).into_iter().next())
        .or_else(|| after_labels_with(text, &lower, vocab::NO_ACCOUNT, &no_account_at_start, groups).into_iter().next())
        .or_else(|| dk_account(text, &lower));
    Details { account, ..Default::default() }
}

/// A Danish account: both after their joint label (`Reg.nr./Kontonr.
/// 1234-0001234567`), else the registration number after its label and
/// the account number after its own (`Reg.nr. 1234 Kontonr. 0001234567`,
/// or a table's). No check digit is common to all Danish banks, so this is
/// the format alone, and never without the registration number.
fn dk_account(text: &str, lower: &str) -> Option<Account> {
    let account = |(reg, account): (String, String)| Account { kind: AccountKind::DkAccount, number: format!("{reg} {account}"), bic: None };
    if let Some(both) = after_labels(text, lower, vocab::DK_REG_ACCOUNT, &dk_reg_account_at_start).into_iter().next() {
        return Some(account(both));
    }
    let reg = after_labels(text, lower, vocab::DK_REG, &|s: &str| DK_REG_RE.captures(s.trim_start()).map(|c| c[1].to_string())).into_iter().next()?;
    let number = after_labels(text, lower, vocab::DK_ACCOUNT, &|s: &str| DK_ACCOUNT_RE.captures(s.trim_start()).map(|c| c[1].to_string())).into_iter().next()?;
    Some(account((reg, number)))
}

/// An IBAN (with the BIC after its label, if any) and an RF reference,
/// anywhere in the text.
pub fn iban_rf(text: &str) -> Details {
    let lower = lower_same(text);
    let account = iban_in(text).map(|number| {
        let bic = after_labels(text, &lower, vocab::BIC, &|s: &str| BIC_RE.captures(s.trim_start()).map(|c| c[1].to_string())).into_iter().next();
        Account { kind: AccountKind::Iban, number, bic }
    });
    Details { account, reference: rf_in(text), ..Default::default() }
}

/// The due date, amount to pay, OCR number or reference and payee after
/// their labels.
pub fn labelled(text: &str, today: NaiveDate) -> Details {
    let lower = lower_same(text);
    let due_date = after_labels(text, &lower, vocab::DUE, &|s: &str| due_at_start(s, today)).into_iter().next();
    let sums = Look { not_after: vocab::NOT_TO_PAY, ..Look::default() };
    let amount = after_labels_with(text, &lower, vocab::AMOUNT, &amount_at_start, sums)
        .into_iter()
        .next()
        .or_else(|| after_labels(text, &lower, vocab::DUE, &|s: &str| amount_after_due(s, today)).into_iter().next())
        // A total: the last one (after the lines and the VAT), one that
        // says what it is before a bare "Total".
        .or_else(|| after_labels_with(text, &lower, vocab::AMOUNT_TOTAL, &amount_at_start, sums).into_iter().last())
        .or_else(|| after_labels_with(text, &lower, vocab::AMOUNT_WEAK, &amount_at_start, sums).into_iter().last());
    let persons = Look { not_before: vocab::NOT_PAYMENT_REFERENCE, ..Look::default() };
    let reference = after_labels(text, &lower, vocab::OCR, &ocr_at_start)
        .into_iter()
        .next()
        .or_else(|| after_labels(text, &lower, vocab::KID, &kid_at_start).into_iter().next())
        .or_else(|| after_labels(text, &lower, vocab::FI_REFERENCE, &fi_reference_at_start).into_iter().next())
        .or_else(|| after_labels(text, &lower, vocab::REFERENCE, &reference_at_start).into_iter().next())
        .or_else(|| after_labels_with(text, &lower, vocab::FI_REFERENCE_CHECKED, &fi_checked_at_start, persons).into_iter().next())
        .or_else(|| after_labels_with(text, &lower, vocab::CH_REFERENCE_CHECKED, &ch_checked_at_start, persons).into_iter().next());
    let payee = after_labels_with(text, &lower, vocab::PAYEE, &payee_at_start, Look { names: true, ..Look::default() }).into_iter().next();
    Details { due_date, amount, account: None, reference, payee }
}

/// `text` in lower case with each run of spaces and line breaks as one
/// space: phrases split over lines read whole.
fn one_line(text: &str) -> String {
    lower_same(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text says it is paid by direct debit ([`vocab::DIRECT_DEBIT`], or a
/// line of only [`vocab::DIRECT_DEBIT_LINE`]: `Betalningssätt` over
/// `Autogiro`).
pub fn direct_debit(text: &str) -> bool {
    !labels_at(&one_line(text), vocab::DIRECT_DEBIT).is_empty()
        || text.lines().any(|l| {
            let l = lower_same(l.trim().trim_end_matches([':', '.']));
            vocab::DIRECT_DEBIT_LINE.contains(&l.as_str())
        })
}

/// The text has a word of a receipt ([`vocab::RECEIPT`]). Not enough by
/// itself: an invoice may name a receipt (`Found::kind`).
pub fn receipt_words(text: &str) -> bool {
    !labels_at(&one_line(text), vocab::RECEIPT).is_empty()
}

static RATE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\(?\s*(\d{1,2}(?:[.,]\d{1,3})?)\s?%\s*\)?\s*").expect("regex"));

/// `rest` after one of `words` (whole, longest first) and the spaces after
/// it.
fn after_word<'a>(rest: &'a str, words: &[&str]) -> Option<&'a str> {
    let mut ws: Vec<&&str> = words.iter().collect();
    ws.sort_by_key(|w| std::cmp::Reverse(w.len()));
    ws.into_iter()
        .find(|w| rest.starts_with(**w) && rest[w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric() || w.ends_with('.')))
        .map(|w| rest[w.len()..].trim_start())
}

/// A rate at the start of `rest` (`25%`, `(12 %)`, `25,00 %`): the rate
/// as written (a decimal comma as a point) and what follows.
fn rate_at(rest: &str) -> (Option<String>, &str) {
    match RATE_RE.captures(rest) {
        Some(c) => {
            let r = c[1].replace(',', ".");
            let r = r.trim_end_matches('0').trim_end_matches('.').to_string();
            (Some(r), &rest[c.get(0).map_or(0, |m| m.end())..])
        }
        None => (None, rest),
    }
}

/// One VAT line: its amount, its rate (when given) and whether it is the
/// VAT of all rates. `None` when the line is no VAT line or its amount is
/// not alone after the label (`Moms 25% 1 000,00 250,00`: a table's row).
fn vat_line(line: &str) -> Option<(Amount, Option<String>, bool)> {
    let lower = lower_same(line.trim());
    let mut rest = lower.as_str();
    let mut total = false;
    if let Some(r) = after_word(rest, vocab::VAT_TOTAL) {
        (rest, total) = (r, true);
    } else if let Some(r) = after_word(rest, vocab::VAT_INCLUDED) {
        rest = r;
    }
    let (mut rate, r) = rate_at(rest);
    rest = after_word(r, vocab::VAT)?;
    if let (Some(r2), r) = rate_at(rest) {
        (rate, rest) = (rate.or(Some(r2)), r);
    }
    if let Some(r) = after_word(rest, vocab::VAT_TOTAL) {
        (rest, total) = (r, true);
    }
    if let (Some(r2), r) = rate_at(rest) {
        (rate, rest) = (rate.or(Some(r2)), r);
    }
    let rest = rest.trim_start_matches([' ', '\t', ':', '=', '-', '\u{a0}']);
    let a = amount_at_start(rest)?;
    // Nothing more of numbers on the line (a VAT table's row has the net,
    // the VAT and the gross).
    let end = AMOUNT_RE.find(rest.trim_start()).map_or(0, |m| m.end());
    if rest.trim_start()[end..].chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((a, rate, total))
}

/// A receipt's VAT: the last line of all rates' VAT (`Summa moms`,
/// `Total VAT`), else the last VAT line without a rate, else the VAT lines
/// of each rate added up (the first line of each rate: `Moms 25% 20,00`
/// and `Moms 12% 5,36`). On lines of their own, after their label.
pub fn vat(text: &str) -> Option<Amount> {
    let lines: Vec<(Amount, Option<String>, bool)> = text.lines().filter_map(vat_line).collect();
    if let Some((a, _, _)) = lines.iter().rev().find(|l| l.2) {
        return Some(a.clone());
    }
    if let Some((a, _, _)) = lines.iter().rev().find(|l| l.1.is_none()) {
        return Some(a.clone());
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut sum: Option<Amount> = None;
    for (a, rate, _) in &lines {
        let r = rate.as_deref().unwrap_or_default();
        if seen.contains(&r) {
            continue;
        }
        seen.push(r);
        match &mut sum {
            None => sum = Some(a.clone()),
            // Rates in different currencies: not added up.
            Some(s) if s.currency != a.currency && !s.currency.is_empty() && !a.currency.is_empty() => return None,
            Some(s) => {
                s.value = ((s.value + a.value) * 100.0).round() / 100.0;
                if s.currency.is_empty() {
                    s.currency = a.currency.clone();
                }
            }
        }
    }
    sum
}
