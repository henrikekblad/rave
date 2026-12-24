//! Tags as IMAP keywords.
//!
//! A tag is stored on the mail server as an IMAP keyword (a flag without a
//! leading backslash), so Thunderbird and other clients see the same tags.
//! Rav keeps only the display name and the color locally.
//!
//! Keywords are derived from the tag name the way Thunderbird does it:
//! characters that may not appear in an IMAP atom become `_`, non-ASCII text
//! is encoded as IMAP modified UTF-7, and the result is lowercased. A keyword
//! already used by another tag gets `A`, `AA`, ... appended. Thunderbird's
//! five built-in tags use `$label1` ... `$label5`.

use crate::imap_utf7;

/// Thunderbird's built-in tags and their keywords.
pub const BUILTIN_TAGS: [(&str, &str); 5] = [
    ("$label1", "Important"),
    ("$label2", "Work"),
    ("$label3", "Personal"),
    ("$label4", "To Do"),
    ("$label5", "Later"),
];

/// Keywords that mean something other than a tag. They never create a tag,
/// and a tag never gets one of them as its keyword. Compared case-insensitively.
///
/// - Message state set by clients and servers: `$Forwarded`, `$MDNSent`,
///   `$Answered`, `$SubmitPending`, `$Submitted`, `$Notify`, `$Muted`.
/// - Spam classification: `$Junk`, `$NotJunk`, `Junk`, `NonJunk`, `NotJunk`,
///   `$NonJunk`, `$Phishing`, `$Spam`.
/// - Server-computed: `$HasAttachment`, `$HasNoAttachment`, `$IsMailingList`.
/// - `$Important` (RFC 8457): usually set by a server's priority guess (Gmail),
///   which would tag a large share of all mail; Thunderbird's "Important" tag
///   is `$label1`.
/// - Apple Mail's flag colors: `$MailFlagBit0` ... `$MailFlagBit2`.
pub const IGNORED_KEYWORDS: &[&str] = &[
    "$Forwarded",
    "$MDNSent",
    "$Answered",
    "$SubmitPending",
    "$Submitted",
    "$Notify",
    "$Muted",
    "$Junk",
    "$NotJunk",
    "$NonJunk",
    "Junk",
    "NonJunk",
    "NotJunk",
    "$Phishing",
    "$Spam",
    "$HasAttachment",
    "$HasNoAttachment",
    "$IsMailingList",
    "$Important",
    "$MailFlagBit0",
    "$MailFlagBit1",
    "$MailFlagBit2",
];

/// Default color for tags created from keywords set by other clients.
pub const DEFAULT_TAG_COLOR: &str = "#6b7280";

/// The colours Rave offers for tags, by name (the web's `TAG_COLORS`).
pub const TAG_PALETTE: &[(&str, &str)] = &[
    ("red", "#ef4444"),
    ("orange", "#f97316"),
    ("yellow", "#eab308"),
    ("green", "#22c55e"),
    ("cyan", "#06b6d4"),
    ("blue", "#3b82f6"),
    ("violet", "#8b5cf6"),
    ("pink", "#ec4899"),
    ("gray", "#6b7280"),
];

/// A colour of [`TAG_PALETTE`], given by its name or its hex value (any case).
pub fn palette_color(v: &str) -> Option<&'static str> {
    let v = v.trim();
    TAG_PALETTE.iter().find(|(name, hex)| name.eq_ignore_ascii_case(v) || hex.eq_ignore_ascii_case(v)).map(|(_, hex)| *hex)
}

/// Colors of Thunderbird's built-in tags.
pub fn builtin_color(keyword: &str) -> Option<&'static str> {
    match keyword.to_ascii_lowercase().as_str() {
        "$label1" => Some("#ef4444"),
        "$label2" => Some("#f97316"),
        "$label3" => Some("#22c55e"),
        "$label4" => Some("#3b82f6"),
        "$label5" => Some("#a855f7"),
        _ => None,
    }
}

/// Dovecot's default `mail_max_keyword_length`; longer keywords are refused.
const MAX_KEYWORD_LEN: usize = 50;

/// Whether a flag from the server is a keyword that stands for a tag: not a
/// system flag (`\Seen`), not one of [`IGNORED_KEYWORDS`] and a valid atom.
pub fn is_tag_keyword(flag: &str) -> bool {
    !flag.is_empty()
        && !flag.starts_with('\\')
        && flag.bytes().all(is_keyword_byte)
        && !IGNORED_KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(flag))
}

/// Bytes Rav allows in a keyword: printable ASCII except the IMAP
/// atom-specials and `,` (the flag cache is comma-separated).
fn is_keyword_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'(' | b')' | b'{' | b'%' | b'*' | b'"' | b'\\' | b']' | b',')
}

/// The flags in a cached flag list (`\Seen,$label2`).
pub fn split_flags(flags_csv: &str) -> impl Iterator<Item = &str> {
    flags_csv.split([',', ' ']).filter(|f| !f.is_empty())
}

/// Keyword for a new tag called `name`. `taken` says whether a keyword is
/// already used by another tag; it is called with the keyword lowercased, as
/// IMAP compares keywords case-insensitively.
pub fn derive_keyword(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = name.trim();
    if let Some((kw, _)) = BUILTIN_TAGS.iter().find(|(_, n)| n.eq_ignore_ascii_case(name))
        && !taken(&kw.to_ascii_lowercase())
    {
        return (*kw).to_string();
    }

    // Thunderbird: replace " ()/{%*<>\"" with '_', encode as modified UTF-7,
    // lowercase. Also replace what else an atom or the flag cache can't hold.
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_ascii() && (!is_keyword_byte(c as u8) || matches!(c, '/' | '<' | '>')) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut keyword = imap_utf7::encode(&replaced).to_lowercase().replace(',', "_");
    truncate_keyword(&mut keyword);
    if keyword.is_empty() {
        keyword.push('_');
    }

    let reserved = |k: &str| {
        IGNORED_KEYWORDS.iter().any(|i| i.eq_ignore_ascii_case(k))
            || BUILTIN_TAGS.iter().any(|(b, _)| b.eq_ignore_ascii_case(k))
            || taken(&k.to_ascii_lowercase())
    };
    // Append A, AA, ... (shortening the base so the keyword stays in bounds).
    let mut candidate = keyword.clone();
    for n in 1..MAX_KEYWORD_LEN {
        if !reserved(&candidate) {
            break;
        }
        let mut base = keyword.clone();
        if base.len() + n > MAX_KEYWORD_LEN {
            truncate_keyword_at(&mut base, MAX_KEYWORD_LEN - n);
        }
        candidate = format!("{base}{}", "A".repeat(n));
    }
    candidate
}

/// Cut a keyword to [`MAX_KEYWORD_LEN`] without splitting a `&...-` sequence.
fn truncate_keyword(keyword: &mut String) {
    truncate_keyword_at(keyword, MAX_KEYWORD_LEN);
}

/// Cut a keyword to `max` bytes; an `&...-` sequence that would be split is
/// dropped whole.
fn truncate_keyword_at(keyword: &mut String, max: usize) {
    if keyword.len() <= max {
        return;
    }
    if let Some(open) = keyword[..max].rfind('&')
        && !keyword[open..max].contains('-')
    {
        keyword.truncate(open);
    }
    keyword.truncate(max);
}

/// Readable tag name for a keyword set by another client: the built-in names
/// for `$label1`..`$label5`, otherwise modified UTF-7 decoded and `_` shown as
/// a space.
pub fn keyword_to_name(keyword: &str) -> String {
    if let Some((_, name)) = BUILTIN_TAGS.iter().find(|(k, _)| k.eq_ignore_ascii_case(keyword)) {
        return (*name).to_string();
    }
    decode_keyword(keyword).replace('_', " ").trim().to_string()
}

/// Decode the modified UTF-7 in a keyword. Thunderbird lowercases keywords
/// after encoding, which also lowercases the base64 (`Möte` becomes
/// `m&apy-te`, not `m&APY-te`), so a plain decode gives the wrong
/// characters. For each encoded run the letter case is guessed back: the
/// variant that decodes to letters only, with the lowest code points
/// (Latin before CJK) and then the fewest capitals, wins. Runs that can't be decoded are kept as they are.
fn decode_keyword(keyword: &str) -> String {
    let mut out = String::with_capacity(keyword.len());
    let mut rest = keyword;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let run = &after[..end];
        if run.is_empty() {
            out.push('&');
        } else {
            match best_decoding(run) {
                Some(s) => out.push_str(&s),
                None => out.push_str(&rest[start..start + end + 2]),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Most plausible decoding of one modified-base64 run (see [`decode_keyword`]).
fn best_decoding(run: &str) -> Option<String> {
    let decode = |s: &str| {
        let d = imap_utf7::decode(&format!("&{s}-"));
        // A failed decode comes back unchanged.
        (!d.starts_with('&') && d.chars().all(char::is_alphanumeric)).then_some(d)
    };
    let letters: Vec<usize> = run
        .char_indices()
        .filter(|(_, c)| c.is_ascii_alphabetic())
        .map(|(i, _)| i)
        .collect();
    // Mixed case was not lowercased by anyone: trust it as it is.
    if run.chars().any(|c| c.is_ascii_uppercase()) || letters.len() > 16 {
        return decode(run);
    }
    let mut best: Option<((u32, usize), String)> = None;
    let mut bytes = run.as_bytes().to_vec();
    for mask in 0u32..(1 << letters.len()) {
        for (bit, &i) in letters.iter().enumerate() {
            bytes[i] = if mask & (1 << bit) != 0 {
                bytes[i].to_ascii_uppercase()
            } else {
                bytes[i].to_ascii_lowercase()
            };
        }
        let candidate = std::str::from_utf8(&bytes).ok()?;
        if let Some(d) = decode(candidate) {
            let highest = d.chars().flat_map(char::to_lowercase).map(u32::from).max().unwrap_or(0);
            let score = (highest, d.chars().filter(|c| !c.is_lowercase()).count());
            if best.as_ref().is_none_or(|(s, _)| score < *s) {
                best = Some((score, d));
            }
        }
    }
    best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn keyword_lowercases_and_replaces_spaces() {
        assert_eq!(derive_keyword("Project X", none), "project_x");
        assert_eq!(derive_keyword("  a (b) {c}  ", none), "a__b___c}");
        assert_eq!(derive_keyword("50%*\"x\"\\y]z,w", none), "50___x__y_z_w");
        assert_eq!(derive_keyword("a/b<c>", none), "a_b_c_");
    }

    #[test]
    fn builtin_names_use_thunderbird_labels() {
        assert_eq!(derive_keyword("Important", none), "$label1");
        assert_eq!(derive_keyword("work", none), "$label2");
        assert_eq!(derive_keyword("To Do", none), "$label4");
        // Taken by another tag: derived normally.
        assert_eq!(derive_keyword("Work", |k| k == "$label2"), "work");
    }

    #[test]
    fn non_ascii_is_modified_utf7_like_thunderbird() {
        // Thunderbird: "Möte" -> "M&APY-te" -> lowercased.
        assert_eq!(derive_keyword("Möte", none), "m&apy-te");
        assert_eq!(derive_keyword("R&D", none), "r&-d");
        let kw = derive_keyword("Ärende åäö", none);
        assert!(kw.bytes().all(is_keyword_byte), "{kw}");
    }

    #[test]
    fn collisions_get_a_suffix() {
        let taken = |k: &str| k == "urgent" || k == "urgenta";
        assert_eq!(derive_keyword("Urgent", taken), "urgentAA");
        // Never a keyword with another meaning.
        assert_eq!(derive_keyword("Junk", none), "junkA");
        assert_eq!(derive_keyword("$label3", none), "$label3A");
    }

    #[test]
    fn long_names_are_cut_to_dovecot_limit() {
        let kw = derive_keyword(&"x".repeat(80), none);
        assert_eq!(kw.len(), MAX_KEYWORD_LEN);
        let kw = derive_keyword(&format!("{}ö", "x".repeat(48)), none);
        assert_eq!(kw, "x".repeat(48));
        // Long keywords that collide again and again still end.
        let kw = derive_keyword(&"x".repeat(80), |k| k.len() == 50 && !k.ends_with("aaa"));
        assert_eq!(kw, format!("{}AAA", "x".repeat(47)));
        let kw = derive_keyword("urgent", |_| true);
        assert!(kw.len() <= MAX_KEYWORD_LEN);
    }

    #[test]
    fn names_from_foreign_keywords() {
        assert_eq!(keyword_to_name("$label2"), "Work");
        assert_eq!(keyword_to_name("$Label4"), "To Do");
        assert_eq!(keyword_to_name("project_x"), "project x");
        // Thunderbird lowercased the base64: case is guessed back.
        assert_eq!(keyword_to_name("m&apy-te"), "möte");
        // Only the base64 was lowercased: "Ä" keeps its case.
        assert_eq!(keyword_to_name("&amq-rende"), "Ärende");
        assert_eq!(keyword_to_name("caf&aok-"), "café");
        // Unchanged case decodes as is.
        assert_eq!(keyword_to_name("M&APY-te"), "Möte");
        assert_eq!(keyword_to_name("r&-d"), "r&d");
        // Broken sequences stay readable.
        assert_eq!(keyword_to_name("a&zzz"), "a&zzz");
    }

    #[test]
    fn derived_keywords_decode_back() {
        for name in ["Möte", "Ärende", "Kök och bad", "Café"] {
            let kw = derive_keyword(name, none);
            assert_eq!(keyword_to_name(&kw), name.to_ascii_lowercase(), "{kw}");
        }
    }

    #[test]
    fn tag_keyword_detection() {
        assert!(is_tag_keyword("$label2"));
        assert!(is_tag_keyword("project_x"));
        assert!(is_tag_keyword("m&apy-te"));
        assert!(!is_tag_keyword("\\Seen"));
        assert!(!is_tag_keyword("$Forwarded"));
        assert!(!is_tag_keyword("$forwarded"));
        assert!(!is_tag_keyword("NonJunk"));
        assert!(!is_tag_keyword("$MDNSent"));
        assert!(!is_tag_keyword("$Important"));
        assert!(!is_tag_keyword(""));
    }

    #[test]
    fn flag_lists_split_into_whole_flags() {
        let flags: Vec<&str> = split_flags("\\Seen,$label2,,network $label22").collect();
        assert_eq!(flags, ["\\Seen", "$label2", "network", "$label22"]);
        assert_eq!(split_flags("").count(), 0);
    }
}
