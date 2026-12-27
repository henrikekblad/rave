//! Search terms highlighted in search results, as Gmail does: which parts of
//! a subject, sender, preview or attachment text the query matched.
//!
//! The result is the plain text plus `[start, end)` ranges over it, never
//! HTML: the text comes from untrusted mail. Ranges count UTF-16 code units
//! (JavaScript string indices), so the client can slice the string directly.
//!
//! Matching follows the index: text is split and lowercased by Tantivy's
//! `default` tokenizer (no stemming, no accent folding), so a highlighted
//! word is a word the index matched. Header fields (subject, sender) are
//! also searched with SQL `LIKE '%…%'`, which finds a word inside a longer
//! one: there a term is highlighted inside a word too.
//!
//! Query syntax: quoted phrases, `word*` prefixes, `OR`/`AND`, `+word` and
//! `word^2` as in the index's query parser; `-word`, `!word` and `NOT word`
//! are left out (they did not match); `from:`, `subject:` and `filename:`
//! apply to the sender, the subject and attachment names only; filters such
//! as `has:attachment`, `in:`, `tag:` or `after:` highlight nothing.

use std::ops::Range;
use std::sync::LazyLock;

use tantivy::tokenizer::{TextAnalyzer, TokenizerManager};

/// The tokenizer the index uses for its text fields (`default`).
static ANALYZER: LazyLock<TextAnalyzer> = LazyLock::new(|| {
    TokenizerManager::default()
        .get("default")
        .expect("tantivy registers a default tokenizer")
});

/// Body text looked at for a preview around the match.
const MAX_BODY_SCAN_BYTES: usize = 200 * 1024;

/// Operators that filter without naming words in the text.
const FILTER_OPERATORS: &[&str] = &[
    "to", "cc", "bcc", "in", "folder", "tag", "label", "date", "after", "before", "older", "newer", "has", "is",
    "larger", "smaller", "size", "list", "deliveredto",
];

/// Where a text is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Subject,
    /// The sender's name or address.
    From,
    /// The message text (the preview line).
    Body,
    AttachmentText,
    AttachmentName,
}

impl Target {
    /// Also searched with `LIKE '%term%'`: a term matches inside a word.
    fn substring(self) -> bool {
        matches!(self, Target::Subject | Target::From)
    }
}

/// Words that must follow each other; the last may be a prefix.
#[derive(Debug, Clone, PartialEq)]
struct Pattern {
    tokens: Vec<String>,
    prefix: bool,
}

/// The positive terms of a search query, by where they apply.
#[derive(Debug, Clone, Default)]
pub struct Highlighter {
    text: Vec<Pattern>,
    subject: Vec<Pattern>,
    from: Vec<Pattern>,
    filename: Vec<Pattern>,
}

struct Tok {
    start: usize,
    end: usize,
    position: usize,
    text: String,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let mut analyzer = ANALYZER.clone();
    let mut stream = analyzer.token_stream(text);
    let mut out = Vec::new();
    stream.process(&mut |t| {
        out.push(Tok { start: t.offset_from, end: t.offset_to, position: t.position, text: t.text.clone() })
    });
    out
}

/// One word of the query as typed: quotes removed, `quoted` remembered.
struct Word {
    raw: String,
    quoted: bool,
}

fn split_words(input: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut chars = input.chars().peekable();
    let mut current = String::new();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                words.push(Word { raw: std::mem::take(&mut current), quoted });
            }
            quoted = false;
        } else if ch == '"' {
            quoted = true;
            for q in chars.by_ref() {
                if q == '"' {
                    break;
                }
                current.push(q);
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        words.push(Word { raw: current, quoted });
    }
    words
}

impl Highlighter {
    /// The terms of a search as typed in the search box.
    pub fn parse(query: &str) -> Self {
        let mut h = Highlighter::default();
        let mut negate_next = false;
        for word in split_words(query) {
            let mut s = word.raw.as_str();
            if !word.quoted {
                match s {
                    "OR" | "AND" | "||" | "&&" => continue,
                    "NOT" => {
                        negate_next = true;
                        continue;
                    }
                    _ => {}
                }
            }
            s = s.trim_start_matches('(').trim_end_matches(')');
            s = s.strip_prefix('+').unwrap_or(s);
            let negated = std::mem::take(&mut negate_next) || s.starts_with(['-', '!']);
            if negated {
                continue;
            }
            // Boost (`word^2`).
            if let Some((head, boost)) = s.rsplit_once('^')
                && !boost.is_empty()
                && boost.chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                s = head;
            }
            match s.split_once(':') {
                Some((op, value)) if !op.is_empty() && !value.is_empty() && op.chars().all(|c| c.is_ascii_alphabetic()) => {
                    let op = op.to_ascii_lowercase();
                    match op.as_str() {
                        "from" => push_pattern(&mut h.from, value),
                        "subject" => push_pattern(&mut h.subject, value),
                        "filename" => push_pattern(&mut h.filename, value),
                        _ if FILTER_OPERATORS.contains(&op.as_str()) => {}
                        // Unknown operators are searched as plain text.
                        _ => push_pattern(&mut h.text, s),
                    }
                }
                _ => push_pattern(&mut h.text, s),
            }
        }
        h
    }

    /// Words in attachment names (`filename:`), given apart from the query.
    pub fn add_filename(&mut self, value: &str) {
        push_pattern(&mut self.filename, value);
    }

    /// Nothing to highlight.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.subject.is_empty() && self.from.is_empty() && self.filename.is_empty()
    }

    /// Whether free-text terms (not field filters) were given.
    pub fn has_text_terms(&self) -> bool {
        !self.text.is_empty()
    }

    /// The free-text terms only, without `from:`, `subject:`, `filename:`.
    pub fn text_terms(&self) -> Highlighter {
        Highlighter { text: self.text.clone(), ..Default::default() }
    }

    fn patterns(&self, target: Target) -> impl Iterator<Item = &Pattern> {
        let extra: &[Pattern] = match target {
            Target::Subject => &self.subject,
            Target::From => &self.from,
            Target::AttachmentName => &self.filename,
            Target::Body | Target::AttachmentText => &[],
        };
        self.text.iter().chain(extra)
    }

    /// The matched parts of `text`, as byte ranges: sorted, overlaps merged.
    pub fn byte_ranges(&self, target: Target, text: &str) -> Vec<Range<usize>> {
        let mut patterns = self.patterns(target).peekable();
        if patterns.peek().is_none() || text.is_empty() {
            return Vec::new();
        }
        let toks = tokenize(text);
        let mut out = Vec::new();
        for p in patterns {
            match_pattern(p, &toks, text, target.substring(), &mut out);
        }
        merge(out)
    }

    /// The matched parts of `text`, as `[start, end)` in UTF-16 code units.
    pub fn ranges(&self, target: Target, text: &str) -> Vec<[u32; 2]> {
        to_utf16(text, &self.byte_ranges(target, text))
    }

    /// A one-line excerpt of `text` around its first match, at most about
    /// `max_chars` characters (whitespace collapsed, `…` where cut), or
    /// `None` when nothing in it matches.
    pub fn fragment(&self, target: Target, text: &str, max_chars: usize) -> Option<String> {
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let first = self.byte_ranges(target, &collapsed).into_iter().next()?;
        let lead = max_chars / 4;
        let before = collapsed[..first.start].chars().count();
        let mut start = if before <= lead {
            0
        } else {
            collapsed.char_indices().nth(before - lead).map_or(first.start, |(i, _)| i)
        };
        if start > 0 {
            // Start at a word.
            if let Some(space) = collapsed[start..first.start].find(' ') {
                start += space + 1;
            }
        }
        let rest = &collapsed[start..];
        let mut end = rest.char_indices().nth(max_chars).map_or(rest.len(), |(i, _)| i);
        if end < rest.len() {
            // End at a word, after the match.
            if let Some(space) = rest[..end].rfind(' ').filter(|&s| s >= first.end - start) {
                end = space;
            }
        }
        let mut s = String::with_capacity(end + 8);
        if start > 0 {
            s.push_str("… ");
        }
        s.push_str(&rest[..end]);
        if end < rest.len() {
            s.push_str(" …");
        }
        Some(s)
    }

    /// [`Self::fragment`] for a message body (plain text or HTML), only its
    /// first part looked at.
    pub fn body_fragment(&self, text_plain: Option<&str>, html: Option<&str>, max_chars: usize) -> Option<String> {
        let cap = |s: &str| -> String {
            let mut end = s.len().min(MAX_BODY_SCAN_BYTES);
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            s[..end].to_string()
        };
        let text = crate::snippet::body_text(text_plain.map(cap).as_deref(), html.map(cap).as_deref());
        self.fragment(Target::Body, &text, max_chars)
    }
}

fn push_pattern(into: &mut Vec<Pattern>, value: &str) {
    let trimmed = value.trim_end_matches('*');
    let prefix = trimmed.len() != value.len();
    let tokens: Vec<String> = tokenize(trimmed).into_iter().map(|t| t.text).collect();
    if tokens.is_empty() {
        return;
    }
    let p = Pattern { tokens, prefix };
    if !into.contains(&p) {
        into.push(p);
    }
}

fn match_pattern(p: &Pattern, toks: &[Tok], text: &str, substring: bool, out: &mut Vec<Range<usize>>) {
    let n = p.tokens.len();
    if n == 1 && substring && !p.prefix {
        let needle = p.tokens[0].as_str();
        for t in toks {
            for (i, _) in t.text.match_indices(needle) {
                out.push(within_token(text, t, i, needle));
            }
        }
        return;
    }
    if toks.len() < n {
        return;
    }
    for i in 0..=toks.len() - n {
        let all = (0..n).all(|k| {
            let t = &toks[i + k];
            let follows = k == 0 || t.position == toks[i + k - 1].position + 1;
            let last = k == n - 1;
            let want = p.tokens[k].as_str();
            follows && (t.text == want || (last && (p.prefix || substring) && t.text.starts_with(want)))
        });
        if all {
            out.push(toks[i].start..toks[i + n - 1].end);
        }
    }
}

/// The original text of `needle` found at byte `at` of the lowercased token;
/// the whole token when lowercasing changed its length in characters.
fn within_token(text: &str, t: &Tok, at: usize, needle: &str) -> Range<usize> {
    let original = &text[t.start..t.end];
    if original.chars().count() != t.text.chars().count() {
        return t.start..t.end;
    }
    let first = t.text[..at].chars().count();
    let len = needle.chars().count();
    let mut idx = original.char_indices().map(|(i, _)| i).chain(std::iter::once(original.len()));
    let start = idx.nth(first).unwrap_or(0);
    let end = if len == 0 { start } else { idx.nth(len - 1).unwrap_or(original.len()) };
    t.start + start..t.start + end
}

fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| r.start < r.end);
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Byte ranges (sorted) as UTF-16 offsets.
fn to_utf16(text: &str, ranges: &[Range<usize>]) -> Vec<[u32; 2]> {
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(ranges.len());
    let mut units = 0u32;
    let mut byte = 0usize;
    let advance = |to: usize, units: &mut u32, byte: &mut usize| {
        *units += text[*byte..to].encode_utf16().count() as u32;
        *byte = to;
    };
    for r in ranges {
        advance(r.start, &mut units, &mut byte);
        let start = units;
        advance(r.end, &mut units, &mut byte);
        out.push([start, units]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The highlighted parts of `text`, for reading the tests.
    fn marked(h: &Highlighter, target: Target, text: &str) -> Vec<String> {
        h.byte_ranges(target, text).into_iter().map(|r| text[r].to_string()).collect()
    }

    #[test]
    fn simple_terms_are_found_case_insensitively() {
        let h = Highlighter::parse("invoice march");
        assert_eq!(marked(&h, Target::Body, "Your Invoice for March, and the invoices"), ["Invoice", "March"]);
        assert_eq!(h.ranges(Target::Body, "An invoice"), [[3, 10]]);
    }

    #[test]
    fn headers_match_inside_words_like_the_sql_search() {
        let h = Highlighter::parse("port");
        assert_eq!(marked(&h, Target::Subject, "Quarterly Report"), ["port"]);
        // The index matches whole words only.
        assert!(marked(&h, Target::Body, "Quarterly Report").is_empty());
    }

    #[test]
    fn phrases_match_consecutive_words_only() {
        let h = Highlighter::parse("\"quarterly report\" -draft");
        assert_eq!(
            marked(&h, Target::Body, "The quarterly report, not the report quarterly. Quarterly  Report!"),
            ["quarterly report", "Quarterly  Report"]
        );
    }

    #[test]
    fn prefixes_highlight_whole_words() {
        let h = Highlighter::parse("budg*");
        assert_eq!(marked(&h, Target::Body, "Budget and budgeting, not a nudge"), ["Budget", "budgeting"]);
        let h = Highlighter::parse("\"annual budg\"*");
        assert_eq!(marked(&h, Target::Body, "the annual budget"), ["annual budget"]);
    }

    #[test]
    fn negated_terms_are_not_highlighted() {
        let h = Highlighter::parse("lunch -pizza !salad NOT soup");
        assert_eq!(marked(&h, Target::Body, "lunch: pizza, salad or soup"), ["lunch"]);
        let h = Highlighter::parse("-\"team lunch\"");
        assert!(h.is_empty());
    }

    #[test]
    fn query_syntax_is_skipped() {
        let h = Highlighter::parse("(alpha OR beta) AND +gamma delta^2");
        assert_eq!(marked(&h, Target::Body, "alpha beta gamma delta OR AND"), ["alpha", "beta", "gamma", "delta"]);
    }

    #[test]
    fn field_filters_apply_to_their_field() {
        let h = Highlighter::parse("from:alice subject:\"weekly sync\" filename:offert has:attachment in:Archive tag:work notes");
        assert_eq!(marked(&h, Target::From, "Alice Example"), ["Alice"]);
        assert!(marked(&h, Target::Body, "alice wrote the weekly sync").is_empty());
        assert_eq!(marked(&h, Target::Subject, "Re: Weekly sync notes"), ["Weekly sync", "notes"]);
        assert_eq!(marked(&h, Target::AttachmentName, "offert.pdf"), ["offert"]);
        assert!(marked(&h, Target::AttachmentText, "offert attachment Archive work").is_empty());
        // An address: its parts in a row.
        let h = Highlighter::parse("from:alice@example.com");
        assert_eq!(marked(&h, Target::From, "alice@example.com"), ["alice@example.com"]);
        // Unknown operators are text.
        let h = Highlighter::parse("ticket:42");
        assert_eq!(marked(&h, Target::Body, "see ticket:42 now"), ["ticket:42"]);
    }

    #[test]
    fn non_ascii_words() {
        let h = Highlighter::parse("SMÖRGÅS straße");
        assert_eq!(marked(&h, Target::Body, "En smörgås på STRASSE och Straße"), ["smörgås", "Straße"]);
        // UTF-16 offsets, as JavaScript counts.
        assert_eq!(h.ranges(Target::Body, "Åh, smörgås"), [[4, 11]]);
        let h = Highlighter::parse("kaffe");
        assert_eq!(h.ranges(Target::Body, "😀 kaffe"), [[3, 8]]);
        // Inside a word in a header: the lowercased match maps back.
        let h = Highlighter::parse("gås");
        assert_eq!(marked(&h, Target::Subject, "SMÖRGÅS"), ["GÅS"]);
    }

    #[test]
    fn overlapping_matches_are_merged() {
        let h = Highlighter::parse("\"new york\" york");
        assert_eq!(h.ranges(Target::Body, "in New York"), [[3, 11]]);
        let h = Highlighter::parse("re rep");
        assert_eq!(marked(&h, Target::Subject, "Report"), ["Rep"]);
    }

    #[test]
    fn fragment_is_cut_around_the_first_match() {
        let h = Highlighter::parse("xylophone");
        let long = format!("{} the xylophone is tuned {}", "word ".repeat(60), "more ".repeat(60));
        let f = h.fragment(Target::AttachmentText, &long, 80).unwrap();
        assert!(f.starts_with("… word") && f.ends_with(" …"), "{f}");
        assert!(f.contains("the xylophone is tuned"), "{f}");
        assert!(f.chars().count() <= 80 + 4, "{f}");
        assert_eq!(h.fragment(Target::AttachmentText, "short\n\n xylophone  text", 80).unwrap(), "short xylophone text");
        assert!(h.fragment(Target::AttachmentText, "nothing here", 80).is_none());
        // Markup in the text stays text.
        assert_eq!(h.fragment(Target::AttachmentText, "<b>xylophone</b>", 80).unwrap(), "<b>xylophone</b>");
    }

    #[test]
    fn body_fragment_reads_html_when_there_is_no_plain_text() {
        let h = Highlighter::parse("meeting");
        let f = h.body_fragment(None, Some("<p>Hello</p><p>The <b>meeting</b> moved.</p>"), 100).unwrap();
        assert!(f.contains("The meeting moved."), "{f}");
    }
}
