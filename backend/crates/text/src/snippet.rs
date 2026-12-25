//! Plain text from mail bodies: the preview line in the message list, and the
//! text of HTML-only mail for the search index.

use std::sync::LazyLock;

use regex::Regex;

/// Longest preview kept, in characters.
const SNIPPET_CHARS: usize = 200;

static HIDDEN_BLOCKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    ["head", "style", "script", "title"]
        .iter()
        .map(|t| Regex::new(&format!(r"(?is)<{t}\b.*?</{t}\s*>")).expect("valid regex"))
        .collect()
});
static COMMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("valid regex"));
static LINE_BREAKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<br\s*/?>|</(p|div|tr|li|h[1-6]|table|blockquote)\s*>").expect("valid regex")
});
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").expect("valid regex"));
static ENTITIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[a-zA-Z]{2,8});").expect("valid regex"));
/// Where the quoted earlier message of a reply starts.
static QUOTE_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(on .{4,200} wrote:|den .{4,200} skrev:|-{2,}\s*original message\s*-{2,}|-{2,}\s*ursprungligt meddelande\s*-{2,})$")
        .expect("valid regex")
});

/// Text of an HTML body: hidden parts and tags removed, line breaks kept,
/// common entities decoded.
pub fn html_to_text(html: &str) -> String {
    let mut s = COMMENTS.replace_all(html, "").into_owned();
    for re in HIDDEN_BLOCKS.iter() {
        s = re.replace_all(&s, "").into_owned();
    }
    let s = LINE_BREAKS.replace_all(&s, "\n");
    let s = TAGS.replace_all(&s, "");
    decode_entities(&s)
}

/// `text` with HTML/XML character references decoded: numeric (`&#32;`,
/// `&#xE4;`) and the common named ones. Unknown names stay as written; a
/// numeric reference to a control character becomes a space.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    ENTITIES
        .replace_all(text, |c: &regex::Captures<'_>| decode_entity(&c[1]).unwrap_or_else(|| c[0].to_string()))
        .into_owned()
}

fn decode_entity(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        let c = char::from_u32(code)?;
        let c = if c.is_control() && !matches!(c, '\t' | '\n' | '\r') { ' ' } else { c };
        return Some(c.to_string());
    }
    let c = match name {
        "nbsp" => ' ',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "zwnj" | "zwj" | "shy" => '\u{200B}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "rsquo" | "lsquo" => '\'',
        "rdquo" | "ldquo" => '"',
        "copy" => '©',
        "auml" => 'ä',
        "Auml" => 'Ä',
        "ouml" => 'ö',
        "Ouml" => 'Ö',
        "aring" => 'å',
        "Aring" => 'Å',
        "eacute" => 'é',
        _ => return None,
    };
    Some(c.to_string())
}

/// Invisible characters newsletters pad their preview text with.
fn is_filler(c: char) -> bool {
    matches!(c, '\u{034F}' | '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}' | '\u{3164}')
}

/// The text of a message: the plain-text part, or the HTML part made plain.
pub fn body_text(text_plain: Option<&str>, html: Option<&str>) -> String {
    match text_plain.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None => html.map(html_to_text).unwrap_or_default(),
    }
}

/// A one-line preview of what the sender wrote: quoted text of earlier
/// messages and the signature left out, whitespace collapsed, at most
/// [`SNIPPET_CHARS`] characters.
/// A bare link (`https://…`, `<https://…>`, `(www.…)`, `mailto:…`): plain-text
/// parts of newsletters often start with one, which then filled the preview.
fn is_link(word: &str) -> bool {
    let w = word
        .trim_start_matches(['<', '(', '[', '"', '\''])
        .to_ascii_lowercase();
    w.starts_with("http://") || w.starts_with("https://") || w.starts_with("www.") || w.starts_with("mailto:")
}

pub fn make_snippet(text_plain: Option<&str>, html: Option<&str>) -> String {
    let text = body_text(text_plain, html);
    let mut words: Vec<&str> = Vec::new();
    let mut len = 0;
    for line in text.lines() {
        let line = line.trim();
        if line == "--" || QUOTE_HEADER.is_match(line) {
            break;
        }
        if line.starts_with('>') {
            continue;
        }
        for word in line.split_whitespace() {
            let word = word.trim_matches(is_filler);
            if word.is_empty() || word.chars().all(is_filler) || is_link(word) {
                continue;
            }
            len += word.chars().count() + 1;
            words.push(word);
        }
        if len > SNIPPET_CHARS {
            break;
        }
    }
    let joined = words.join(" ");
    let cleaned: String = joined.chars().filter(|c| !is_filler(*c)).collect();
    if cleaned.chars().count() <= SNIPPET_CHARS {
        return cleaned;
    }
    cleaned.chars().take(SNIPPET_CHARS).collect::<String>().trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_references_are_decoded() {
        assert_eq!(decode_entities("a&#32;b&#x20;c &amp; &lt;d&gt; &quot;e&quot; &auml;"), "a b c & <d> \"e\" ä");
        // Unknown names, bare ampersands and controls.
        assert_eq!(decode_entities("&bogus; AT&T &#0;x &#99999999;"), "&bogus; AT&T  x &#99999999;");
        assert_eq!(decode_entities("no entities"), "no entities");
    }

    #[test]
    fn html_is_made_plain() {
        let html = r#"<html><head><title>T</title><style>p{color:red}</style></head>
            <body><!-- x --><p>Hej&nbsp;Anna,</p><div>pris &lt; 100 &amp; fri frakt&#33;</div></body></html>"#;
        let text = html_to_text(html);
        assert!(!text.contains("color"));
        assert!(!text.contains('T'));
        assert!(text.contains("Hej Anna,"));
        assert!(text.contains("pris < 100 & fri frakt!"));
    }

    #[test]
    fn snippet_skips_quotes_signature_and_filler() {
        let text = "Topping up is fine,\nnever had this before\n\nOn Tue, 1 Dec 2026 Anna wrote:\n> old text\n";
        assert_eq!(make_snippet(Some(text), None), "Topping up is fine, never had this before");
        let text = "Kort svar\n> citat\n-- \nMagnus";
        assert_eq!(make_snippet(Some(text), None), "Kort svar");
        let html = "<div>\u{034F} \u{200C} \u{00AD}</div><p>Julens bästa erbjudanden</p>";
        assert_eq!(make_snippet(None, Some(html)), "Julens bästa erbjudanden");
    }

    #[test]
    fn snippet_prefers_plain_text_and_is_capped() {
        assert_eq!(make_snippet(Some("plain"), Some("<p>html</p>")), "plain");
        assert_eq!(make_snippet(Some("  "), Some("<p>html</p>")), "html");
        let long = "ord ".repeat(200);
        assert!(make_snippet(Some(&long), None).chars().count() <= SNIPPET_CHARS);
    }

    #[test]
    fn links_are_left_out() {
        assert_eq!(
            make_snippet(Some("<https://c.example/AbC> Correction: Play Points (https://x.example/y) update www.example.com now"), None),
            "Correction: Play Points update now"
        );
    }
}
