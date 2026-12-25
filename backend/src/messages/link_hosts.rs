//! The hosts a message's links go to that the reading pane should not show
//! as they read (#268): international names, shown decoded unless they mix
//! alphabets, and names written to look like a brand's (`pаypal.com` with a
//! Cyrillic `а`, `paypa1.com`). The look-alike rules are the sender check's
//! (`crate::sender_trust::lookalike`); only the brands are compared, and only
//! the same skeleton counts (one letter off is too often a real domain
//! of a link, `apple.co`). Plain-ASCII hosts that look like nothing are
//! left out: the reading pane shows those as they are.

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
}

/// The hosts of the `http(s)://` links in a message's HTML and text that are
/// international or look like a brand, each once, in the order found.
pub fn scan(html: Option<&str>, text: Option<&str>) -> Vec<LinkHost> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in html.into_iter().chain(text).flat_map(raw_hosts) {
        if seen.len() >= MAX_HOSTS {
            break;
        }
        let Ok(host) = idna::domain_to_ascii(&raw) else { continue };
        if host.is_empty() || !seen.insert(host.clone()) {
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
    let domain = crate::smtp::identity::registrable_domain(host).unwrap_or_else(|| host.to_string());
    let lookalike = if lookalike::well_known(&domain) { None } else { lookalike::find(&domain, lookalike::BRANDS.iter().copied(), true) }
        .filter(|(_, reason)| *reason == LookalikeReason::Homoglyph);
    let (warning, like) = match lookalike {
        Some((like, reason)) => (Some(reason), Some(like)),
        None if lookalike::mixed_script(host) => (Some(LookalikeReason::MixedScript), None),
        None => (None, None),
    };
    if !international && warning.is_none() {
        return None;
    }
    let (unicode, _) = idna::domain_to_unicode(host);
    Some(LinkHost { host: host.to_string(), unicode, warning, like })
}

/// The host part of each `http://` and `https://` address in `s` (as
/// written: maybe Unicode, any case, without user and port).
fn raw_hosts(s: &str) -> impl Iterator<Item = String> + '_ {
    let lower = s.to_ascii_lowercase();
    let starts: Vec<usize> = lower
        .match_indices("://")
        .filter(|(i, _)| lower[..*i].ends_with("http") || lower[..*i].ends_with("https"))
        .map(|(i, _)| i + 3)
        .collect();
    starts.into_iter().filter_map(move |start| {
        let rest = &s[start..];
        let end = rest
            .find(|c: char| matches!(c, '/' | '?' | '#' | '\\' | '"' | '\'' | '<' | '>' | '&' | ')' | ']') || c.is_whitespace())
            .unwrap_or(rest.len());
        let authority = &rest[..end];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let host = host.split(':').next().unwrap_or(host).trim_end_matches('.');
        (!host.is_empty() && !host.starts_with('[')).then(|| host.to_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn international_hosts_decoded_unless_they_mix_alphabets() {
        let html = r#"<a href="https://www.bücher.example/">Bücher</a> <a href='http://xn--bcher-kva.example/x'>again</a>"#;
        let hosts = scan(Some(html), None);
        assert_eq!(hosts, vec![LinkHost { host: "www.xn--bcher-kva.example".into(), unicode: "www.bücher.example".into(), warning: None, like: None }, LinkHost { host: "xn--bcher-kva.example".into(), unicode: "bücher.example".into(), warning: None, like: None }]);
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
    fn hosts_after_a_user_part_and_each_once() {
        // "https://paypal.com@evil" goes to the host after the @.
        let hosts: Vec<String> = raw_hosts("https://paypal.com@pаypal.com/ HTTPS://Example.COM:80/x").collect();
        assert_eq!(hosts, ["pаypal.com", "example.com"]);
        let many = "https://xn--bcher-kva.example ".repeat(5);
        assert_eq!(scan(Some(&many), Some(&many)).len(), 1);
    }
}
