//! The hosts a message's links go to that the reading pane should not show
//! as they read (#268): international names, shown decoded unless they mix
//! alphabets, and names written to look like a brand's (`pаypal.com` with a
//! Cyrillic `а`, `paypa1.com`). The look-alike rules are the sender check's
//! (`crate::sender_trust::lookalike`); only the brands are compared, and only
//! the same skeleton counts (one letter off is too often a real domain
//! of a link, `apple.co`). Plain-ASCII hosts that look like nothing are
//! left out: the reading pane shows those as they are; but one under a
//! suffix of several labels is listed with its site (`site`), so that a
//! link showing `alice.github.io` and going to `mallory.github.io` is not
//! taken for the same site. Links are read as the browser reads them:
//! `href`s through an HTML tokenizer (entities decoded) and the WHATWG URL
//! parser.

use serde::Serialize;

use crate::sender_trust::LookalikeReason;
use crate::sender_trust::lookalike;

/// Hosts looked at in one message: enough for any real mail.
const MAX_HOSTS: usize = 300;

/// A link host the reading pane shows with care.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct LinkHost {
    /// The host in ASCII (international names as punycode), lower case: as
    /// the browser's `URL.hostname` gives it.
    pub host: String,
    /// The host decoded (the same as `host` for an ASCII one).
    pub unicode: String,
    /// Why it is shown as `host` (punycode) with a warning: it mixes
    /// alphabets or is written to look like `like`. Without one an
    /// international name is shown decoded.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub warning: Option<LookalikeReason>,
    /// The brand it looks like.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub like: Option<String>,
    /// Its site by the public suffix list (`example.co.uk`,
    /// `alice.github.io`): sent for every host listed, and the reason a
    /// plain host is listed when it is not the last two labels, which is all
    /// the reading pane can tell on its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub site: Option<String>,
}

/// The hosts of the `http(s)://` links in a message's HTML and text that are
/// international, look like a brand, or sit under a shared suffix, each
/// once, in the order found.
pub fn scan(html: Option<&str>, text: Option<&str>) -> Vec<LinkHost> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let text = text.map(|t| cut(t, MAX_HTML));
    for host in html.into_iter().flat_map(html_hosts).chain(text.into_iter().flat_map(text_hosts)) {
        if seen.len() >= MAX_HOSTS {
            break;
        }
        if !seen.insert(host.clone()) {
            continue;
        }
        if let Some(found) = check(&host) {
            out.push(found);
        }
    }
    out
}

/// What the reading pane needs to know about one host (ASCII, lower case);
/// `None` for a plain one.
fn check(host: &str) -> Option<LinkHost> {
    let international = host.split('.').any(|l| l.starts_with("xn--"));
    let registrable = crate::smtp::identity::registrable_domain(host);
    let domain = registrable.clone().unwrap_or_else(|| host.to_string());
    let lookalike = if lookalike::well_known(&domain) { None } else { lookalike::find(&domain, lookalike::BRANDS.iter().copied(), true) }
        .filter(|(_, reason)| *reason == LookalikeReason::Homoglyph);
    let (warning, like) = match lookalike {
        Some((like, reason)) => (Some(reason), Some(like)),
        None if lookalike::mixed_script(host) => (Some(LookalikeReason::MixedScript), None),
        None => (None, None),
    };
    // Under a suffix of more than one label (`co.uk`, and the shared
    // hosting ones: `github.io`, `duckdns.org`), the site is not the last two
    // labels, which is all the browser can tell without the list.
    let shared = registrable.as_deref().is_some_and(|d| d.split('.').count() > 2);
    if !international && warning.is_none() && !shared {
        return None;
    }
    let (unicode, _) = idna::domain_to_unicode(host);
    Some(LinkHost { host: host.to_string(), unicode, warning, like, site: registrable })
}

/// The host a link goes to, as the browser reads the address: the WHATWG
/// URL parser (`url`), so `https:/\host`, white space and tabs inside, a
/// user part and percent-encoding in the host come out as they do there.
/// International names in punycode, lower case; `None` for other schemes
/// and IP addresses.
fn host_of(href: &str) -> Option<String> {
    let url = url::Url::parse(href.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    match url.host()? {
        url::Host::Domain(d) => Some(d.trim_end_matches('.').to_string()).filter(|d| !d.is_empty()),
        _ => None,
    }
}

/// Longest address read (bytes): past any real link, and what keeps a run
/// of `http://ahttp://a…` without a space from being parsed whole from
/// every start in it.
const MAX_URL: usize = 2048;

/// Addresses read from inside one run of text without a space (after its
/// first): `https://a.example/?u=https://b.example` has two, a hostile
/// `http://ahttp://a…` has as many as it likes.
const MAX_NESTED: usize = 8;

/// `s` cut to at most `max` bytes, on a character boundary.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The host of each `http://` and `https://` address written out in `s`
/// (plain text: what the reading pane turns into links).
fn text_hosts(s: &str) -> impl Iterator<Item = String> + '_ {
    let lower = s.to_ascii_lowercase();
    let starts: Vec<usize> = lower
        .match_indices("://")
        .filter_map(|(i, _)| ["https", "http"].iter().find(|p| lower[..i].ends_with(*p)).map(|p| i - p.len()))
        .collect();
    // The end of the run the last start was in, and how many starts were
    // read inside it: each run is searched for its end once, and each
    // address parsed is at most `MAX_URL` long, so a body costs time in
    // step with its length.
    let mut run_end = 0;
    let mut nested = 0;
    starts.into_iter().filter_map(move |start| {
        if start < run_end {
            nested += 1;
            if nested > MAX_NESTED {
                return None;
            }
        } else {
            let rest = &s[start..];
            run_end = start + rest.find(|c: char| matches!(c, '"' | '\'' | '<' | '>') || c.is_whitespace()).unwrap_or(rest.len());
            nested = 0;
        }
        let href = cut(&s[start..run_end], MAX_URL);
        host_of(href.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']))
    })
}

/// Most HTML read (bytes): the links of any real mail are well inside.
const MAX_HTML: usize = 4 * 1024 * 1024;

/// The hosts of an HTML body's links (`<a href>`, `<area href>`, the
/// attribute as the browser decodes it: `&#49;` is `1`) and of the
/// addresses written in its text.
fn html_hosts(html: &str) -> Vec<String> {
    use std::cell::RefCell;

    use html5ever::tokenizer::states::RawKind;
    use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};

    #[derive(Default)]
    struct Found {
        hosts: Vec<String>,
        /// Inside a `<script>` or `<style>`: its text is no address.
        raw: bool,
        /// The text since the last tag (the tokenizer gives it in pieces:
        /// an entity is a piece of its own).
        text: String,
    }
    impl Found {
        fn flush(&mut self) {
            let text = std::mem::take(&mut self.text);
            self.hosts.extend(text_hosts(&text));
        }
    }
    struct Sink(RefCell<Found>);
    impl TokenSink for Sink {
        type Handle = ();

        fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
            let mut found = self.0.borrow_mut();
            if matches!(token, Token::TagToken(_)) {
                found.flush();
            }
            match token {
                Token::TagToken(tag) if tag.kind == TagKind::StartTag => {
                    if matches!(&*tag.name, "a" | "area")
                        && let Some(href) = tag.attrs.iter().find(|a| &*a.name.local == "href")
                        && let Some(host) = host_of(&href.value)
                    {
                        found.hosts.push(host);
                    }
                    match &*tag.name {
                        "script" => {
                            found.raw = true;
                            return TokenSinkResult::RawData(RawKind::ScriptData);
                        }
                        "style" => {
                            found.raw = true;
                            return TokenSinkResult::RawData(RawKind::Rawtext);
                        }
                        "xmp" | "iframe" | "noembed" | "noframes" => return TokenSinkResult::RawData(RawKind::Rawtext),
                        "title" | "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
                        _ => {}
                    }
                }
                Token::TagToken(tag) if matches!(&*tag.name, "script" | "style") => found.raw = false,
                Token::CharacterTokens(text) if !found.raw && found.text.len() < MAX_HTML => found.text.push_str(&text),
                _ => {}
            }
            TokenSinkResult::Continue
        }
    }

    let tokenizer = Tokenizer::new(Sink(RefCell::new(Found::default())), TokenizerOpts::default());
    let queue = BufferQueue::default();
    queue.push_back(cut(html, MAX_HTML).into());
    let _ = tokenizer.feed(&queue);
    tokenizer.end();
    let mut found = tokenizer.sink.0.into_inner();
    found.flush();
    found.hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(host: &str, unicode: &str) -> LinkHost {
        LinkHost { host: host.into(), unicode: unicode.into(), warning: None, like: None, site: None }
    }

    #[test]
    fn international_hosts_decoded_unless_they_mix_alphabets() {
        let html = r#"<a href="https://www.bücher.example/">Bücher</a> <a href='http://xn--bcher-kva.example/x'>again</a>"#;
        let hosts = scan(Some(html), None);
        assert_eq!(hosts, vec![plain("www.xn--bcher-kva.example", "www.bücher.example"), plain("xn--bcher-kva.example", "bücher.example")]);
        // Cyrillic "а" in a Latin name: shown as punycode, with the brand it copies.
        let hosts = scan(None, Some("Log in at https://pаypal.com/login now"));
        assert_eq!(hosts.len(), 1);
        assert!(hosts[0].host.starts_with("xn--"), "{:?}", hosts[0]);
        assert_eq!((hosts[0].warning, hosts[0].like.as_deref()), (Some(LookalikeReason::Homoglyph), Some("paypal.com")));
        // Mixed alphabets that copy no brand.
        let hosts = scan(Some(r#"<a href="https://shор.example.org">"#), None);
        assert_eq!(hosts[0].warning, Some(LookalikeReason::MixedScript));
        // All one other alphabet is a real name.
        let hosts = scan(Some(r#"<a href="https://пример.рф/">"#), None);
        assert_eq!((hosts[0].unicode.as_str(), hosts[0].warning), ("пример.рф", None));
    }

    #[test]
    fn ascii_look_alikes_and_plain_hosts() {
        let hosts = scan(Some(r#"<a href="https://secure.paypa1.com/">PayPal</a>"#), None);
        assert_eq!(hosts[0].host, "secure.paypa1.com");
        assert_eq!(hosts[0].like.as_deref(), Some("paypal.com"));
        // Plain hosts, a brand itself, one letter off (a real short-link
        // domain), user and port, other schemes: nothing.
        let html = r#"<a href="https://example.com/a">x</a> https://www.paypal.com https://apple.co/x
            https://user@example.org:8443/ mailto:bob@example.com ftp://example.net"#;
        assert!(scan(Some(html), Some("see http://example.net.")).is_empty());
    }

    #[test]
    fn hrefs_are_read_as_the_browser_reads_them() {
        // Entities in the attribute, percent-encoding in the host, a
        // backslash for a slash, white space around and inside.
        for html in [
            r#"<a href="https://paypa&#49;.com/">PayPal</a>"#,
            r#"<a href="https://paypa&#x31;.com/">PayPal</a>"#,
            r#"<a href="https://paypa%31.com/">PayPal</a>"#,
            r#"<a href="https:/\paypa1.com/">PayPal</a>"#,
            "<a href=\"  https://pay\tpa1.com/ \">PayPal</a>",
            r#"<A HREF=https://PAYPA1.COM>PayPal</A>"#,
        ] {
            let hosts = scan(Some(html), None);
            assert_eq!(hosts.iter().map(|h| h.host.as_str()).collect::<Vec<_>>(), ["paypa1.com"], "{html}");
            assert_eq!(hosts[0].like.as_deref(), Some("paypal.com"), "{html}");
        }
        // An entity spelling out a Cyrillic letter.
        let hosts = scan(Some(r#"<a href="https://p&#1072;ypal.com/">x</a>"#), None);
        assert_eq!(hosts[0].warning, Some(LookalikeReason::Homoglyph));
        // A script's or style sheet's text is no link; a comment neither.
        assert!(scan(Some("<script>var u = 'https://paypa1.com/';</script><style>a{background:url(https://paypa1.com/x)}</style><!-- https://paypa1.com -->"), None).is_empty());
        // Addresses written in the HTML's text count, entities decoded.
        assert_eq!(scan(Some("<p>Go to https://paypa&#49;.com now</p>"), None)[0].host, "paypa1.com");
    }

    #[test]
    fn shared_suffixes_are_listed_with_their_site() {
        let hosts = scan(Some(r#"<a href="https://mallory.github.io/login">x</a> <a href="https://www.example.co.uk/">y</a> <a href="https://example.com">z</a>"#), None);
        let sites: Vec<(&str, Option<&str>)> = hosts.iter().map(|h| (h.host.as_str(), h.site.as_deref())).collect();
        assert_eq!(sites, [("mallory.github.io", Some("mallory.github.io")), ("www.example.co.uk", Some("example.co.uk"))]);
        assert!(hosts.iter().all(|h| h.warning.is_none()));
    }

    #[test]
    fn hosts_after_a_user_part_and_each_once() {
        // "https://paypal.com@evil" goes to the host after the @.
        let hosts: Vec<String> = text_hosts("https://paypal.com@pаypal.com/ HTTPS://Example.COM:80/x (see https://example.net).").collect();
        assert_eq!(hosts, ["xn--pypal-4ve.com", "example.com", "example.net"]);
        let many = "https://xn--bcher-kva.example ".repeat(5);
        assert_eq!(scan(Some(&many), Some(&many)).len(), 1);
    }

    #[test]
    fn a_hostile_run_without_spaces_is_read_fast() {
        // One run of `http://a` a megabyte long: every start in it is an
        // address. Parsed whole from each, this took minutes.
        let body = "http://a".repeat(128 * 1024);
        let started = std::time::Instant::now();
        let _ = scan(Some(&body), Some(&body));
        let html = format!("<p>{body}</p><a href=\"https://xn--pypal-4ve.com/\">x</a>");
        let hosts = scan(Some(&html), None);
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "took {:?}", started.elapsed());
        assert!(hosts.iter().any(|h| h.host == "xn--pypal-4ve.com"));
        // A link inside another's address is still read.
        let hosts: Vec<String> = text_hosts("https://a.example/?u=https://b.example/x").collect();
        assert_eq!(hosts, ["a.example", "b.example"]);
    }
}
