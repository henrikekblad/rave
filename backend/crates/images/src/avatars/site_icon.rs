//! A site's icon as its home page declares it (`<link rel="icon">`,
//! `<link rel="apple-touch-icon">`), for domains without
//! `/apple-touch-icon.png` or `/favicon.ico` (loopia.se, collector.se,
//! fedex.com, ...).
//!
//! - The home page (`https://<host>/`) is fetched like images are (public
//!   addresses only, no cookies or Referer): HTML only, its first
//!   [`MAX_PAGE_BYTES`], at most [`MAX_PAGE_REDIRECTS`] redirects, each
//!   to https on the host itself, its registrable domain or their `www.`
//!   forms.
//! - The `<head>` is scanned by hand (no HTML parser): comments and the
//!   contents of `<script>`, `<style>`, `<template>`, `<noscript>`, `<title>`
//!   and `<textarea>` are skipped, `<link>` and `<base>` read, and the scan
//!   stops at `</head>` or `<body>`.
//! - Icons are ranked: `apple-touch-icon` first, then `icon` with the largest
//!   `sizes` from 32 to 256, then undeclared sizes, then larger ones; PNG
//!   before other types before ICO. SVG icons are skipped (they would need
//!   the SVG sanitiser, which is made for BIMI logos), as are icons smaller
//!   than 32 pixels and anything but https. At most [`MAX_ICON_TRIES`] are
//!   fetched, each with the raster checks of every sender image.

use std::cmp::Reverse;

use url::Url;

use super::{accept_raster, fetch_failed, no_image, not_an_image, Miss, Net, Source};
pub use crate::image_proxy::PageAnswer;

/// The start of a home page read for its icons.
pub const MAX_PAGE_BYTES: usize = 256 * 1024;
/// Redirects followed to a home page.
pub const MAX_PAGE_REDIRECTS: usize = 3;
/// Icons a home page declares that are fetched at most.
pub const MAX_ICON_TRIES: usize = 3;
/// `<link>` tags read from a page at most.
const MAX_LINKS: usize = 200;
/// Longest attribute value read (longer ones are dropped).
const MAX_VALUE: usize = 2048;
/// Elements whose contents are text, not tags.
const RAW_TEXT: [&str; 6] = ["script", "style", "template", "noscript", "title", "textarea"];

/// Hosts a home page may redirect to: the host, its registrable domain,
/// and their `www.` forms.
fn allowed_hosts(host: &str) -> Vec<String> {
    let host = host.to_ascii_lowercase();
    let bare = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let mut out = vec![host.clone(), bare.clone(), format!("www.{bare}")];
    if let Some(org) = rave_mail::domain::registrable_domain(&bare) {
        out.push(format!("www.{org}"));
        out.push(org);
    }
    out.sort();
    out.dedup();
    out
}

/// Host and path of a URL, for the debug log (no query: it never holds an
/// address, but keep the log plain).
fn at_of(u: &Url) -> String {
    format!("{}{}", u.host_str().unwrap_or(""), u.path())
}

/// The icon `host`'s home page declares, fetched; `tried`: icon URLs already
/// asked for (skipped). Sets `retry_soon` when a fetch failed rather than
/// found nothing. Each outcome is logged at debug level.
pub(super) async fn from_home_page(net: &dyn Net, domain: &str, host: &str, tried: &[String], retry_soon: &mut bool) -> Option<(Vec<u8>, &'static str)> {
    let mut url = Url::parse(&format!("https://{host}/")).ok()?;
    let allowed = allowed_hosts(host);
    let mut redirects = 0;
    let html = loop {
        let at = at_of(&url);
        match net.page(&url).await {
            Ok(PageAnswer::Html(bytes)) => break bytes,
            Ok(PageAnswer::Redirect(next)) => {
                redirects += 1;
                let same_site = next.scheme() == "https"
                    && next.username().is_empty()
                    && next.password().is_none()
                    && next.port().is_none()
                    && next.host_str().is_some_and(|h| allowed.iter().any(|a| a.eq_ignore_ascii_case(h)));
                let reason = if !same_site {
                    "home page redirects to another site"
                } else if redirects > MAX_PAGE_REDIRECTS {
                    "home page: too many redirects"
                } else {
                    url = next;
                    continue;
                };
                tracing::debug!(domain, source = Source::Favicon.as_str(), at, to = %at_of(&next), reason, "sender image: home page not used");
                return None;
            }
            Err(f) => {
                fetch_failed(domain, Source::Favicon, &at, &f);
                if f.miss == Miss::Transient {
                    *retry_soon = true;
                }
                return None;
            }
        }
    };
    let icons: Vec<Url> = icon_links(&html, &url).into_iter().filter(|u| !tried.iter().any(|t| t == u.as_str())).take(MAX_ICON_TRIES).collect();
    if icons.is_empty() {
        no_image(domain, Source::Favicon, "the home page declares no usable icon");
        return None;
    }
    for icon in icons {
        let at = at_of(&icon);
        match net.get(icon.as_str()).await {
            Ok((bytes, ct)) => {
                let len = bytes.len();
                if let Some(found) = accept_raster(bytes) {
                    tracing::debug!(domain, source = Source::Favicon.as_str(), at, from = "home page", "sender image: found");
                    return Some(found);
                }
                not_an_image(domain, Source::Favicon, &at, len, &ct);
            }
            Err(f) => {
                fetch_failed(domain, Source::Favicon, &at, &f);
                if f.miss == Miss::Transient {
                    *retry_soon = true;
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// The <head> scan
// ---------------------------------------------------------------------------

/// The icons a page declares, best first (see the module notes). `page`:
/// where it was read (relative URLs resolve against it, or its `<base>`).
pub fn icon_links(html: &[u8], page: &Url) -> Vec<Url> {
    let mut base = page.clone();
    let mut found: Vec<(Rank, usize, Url)> = Vec::new();
    for (n, tag) in head_tags(html).into_iter().enumerate() {
        match tag {
            Tag::Base(href) => {
                if let Ok(b) = page.join(&href)
                    && b.scheme() == "https"
                {
                    base = b;
                }
            }
            Tag::Link(attrs) => {
                if let Some((rank, url)) = candidate(&attrs, &base)
                    && !found.iter().any(|(_, _, u)| *u == url)
                {
                    found.push((rank, n, url));
                }
            }
        }
    }
    found.sort_by_key(|(rank, n, _)| (*rank, *n));
    found.into_iter().map(|(_, _, u)| u).collect()
}

/// Order of a candidate: kind (apple-touch-icon, then icon), size, format.
type Rank = (u8, (u8, Reverse<u32>), u8);

fn candidate(attrs: &[(String, String)], base: &Url) -> Option<(Rank, Url)> {
    let get = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let rel = get("rel")?.to_ascii_lowercase();
    let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
    let kind = if tokens.iter().any(|t| *t == "apple-touch-icon" || *t == "apple-touch-icon-precomposed") {
        0
    } else if tokens.contains(&"icon") {
        1
    } else {
        return None;
    };
    let href = get("href")?.trim();
    if href.is_empty() || href.len() > MAX_VALUE {
        return None;
    }
    let url = base.join(href).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.host_str().is_none() {
        return None;
    }
    let ty = get("type").unwrap_or("").trim().to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    if ty.contains("svg") || path.ends_with(".svg") || path.ends_with(".svgz") {
        return None;
    }
    // The largest declared size from 32 to 256; else unknown, else larger.
    let sizes: Vec<u32> = get("sizes")
        .unwrap_or("")
        .split_ascii_whitespace()
        .filter_map(|s| {
            let (w, h) = s.to_ascii_lowercase().split_once('x').map(|(w, h)| (w.parse::<u32>().ok(), h.parse::<u32>().ok()))?;
            Some(w?.max(h?))
        })
        .collect();
    let size = match sizes.iter().copied().filter(|s| (32..=256).contains(s)).max() {
        Some(s) => (0, Reverse(s)),
        None if sizes.is_empty() => (1, Reverse(0)),
        // Only sizes below 32: none.
        None => (2, Reverse(u32::MAX - sizes.iter().copied().filter(|s| *s > 256).min()?)),
    };
    let format = if ty == "image/png" || path.ends_with(".png") {
        0
    } else if matches!(ty.as_str(), "image/x-icon" | "image/vnd.microsoft.icon") || path.ends_with(".ico") {
        2
    } else {
        1
    };
    Some(((kind, size, format), url))
}

#[derive(Debug, PartialEq)]
enum Tag {
    Link(Vec<(String, String)>),
    Base(String),
}

fn starts_with_ci(s: &[u8], prefix: &str) -> bool {
    s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// `rest` (from a `<`) opens a tag named `name` (`<name`, then a space, `/`
/// or `>`).
fn opens(rest: &[u8], name: &str) -> bool {
    starts_with_ci(&rest[1..], name) && rest.get(1 + name.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'/' || *c == b'>')
}

fn find(hay: &[u8], needle: &str) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The `<link>` and `<base>` tags of the page's head, in order.
fn head_tags(html: &[u8]) -> Vec<Tag> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = html[i..].iter().position(|&c| c == b'<') {
        let at = i + off;
        let rest = &html[at..];
        if rest.starts_with(b"<!--") {
            match find(&rest[4..], "-->") {
                Some(end) => i = at + 4 + end + 3,
                None => break,
            }
            continue;
        }
        if starts_with_ci(rest, "</head") || opens(rest, "body") {
            break;
        }
        if let Some(raw) = RAW_TEXT.iter().find(|t| opens(rest, t)) {
            match find(&rest[1..], &format!("</{raw}")) {
                Some(end) => i = at + 1 + end + 2 + raw.len(),
                None => break,
            }
            continue;
        }
        let name = if opens(rest, "link") {
            "link"
        } else if opens(rest, "base") {
            "base"
        } else {
            i = at + 1;
            continue;
        };
        let (attrs, end) = attributes(&rest[1 + name.len()..]);
        i = at + 1 + name.len() + end;
        if name == "base" {
            if let Some((_, href)) = attrs.into_iter().find(|(n, _)| n == "href") {
                out.push(Tag::Base(href));
            }
        } else {
            out.push(Tag::Link(attrs));
            if out.len() >= MAX_LINKS {
                break;
            }
        }
    }
    out
}

/// A tag's attributes (names in lower case, values with entities decoded),
/// and where the tag ends in `s`.
fn attributes(s: &[u8]) -> (Vec<(String, String)>, usize) {
    let mut attrs = Vec::new();
    let mut i = 0;
    loop {
        while i < s.len() && (s[i].is_ascii_whitespace() || s[i] == b'/') {
            i += 1;
        }
        if i >= s.len() {
            return (attrs, i);
        }
        if s[i] == b'>' {
            return (attrs, i + 1);
        }
        let start = i;
        while i < s.len() && !s[i].is_ascii_whitespace() && !matches!(s[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = String::from_utf8_lossy(&s[start..i]).to_ascii_lowercase();
        while i < s.len() && s[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if s.get(i) == Some(&b'=') {
            i += 1;
            while i < s.len() && s[i].is_ascii_whitespace() {
                i += 1;
            }
            let (v, next) = match s.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    let end = s[i + 1..].iter().position(|&c| c == q).map_or(s.len(), |e| i + 1 + e);
                    (&s[(i + 1).min(end)..end], (end + 1).min(s.len()))
                }
                _ => {
                    let end = s[i..].iter().position(|&c| c.is_ascii_whitespace() || c == b'>').map_or(s.len(), |e| i + e);
                    (&s[i..end], end)
                }
            };
            value = decode_entities(&String::from_utf8_lossy(v));
            i = next;
        }
        if !name.is_empty() && name.len() <= 64 && value.len() <= MAX_VALUE && attrs.len() < 32 {
            attrs.push((name, value));
        }
    }
}

/// The character references a URL or rel in an attribute may hold.
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let c = match entity {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|h| u32::from_str_radix(h, 16).ok())
                .unwrap_or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(html: &str) -> Vec<String> {
        icon_links(html.as_bytes(), &Url::parse("https://www.shop.example/sv/").unwrap()).into_iter().map(String::from).collect()
    }

    #[test]
    fn apple_touch_icon_first_then_the_best_sized_png() {
        let html = r##"<!doctype html><html><head>
            <link rel="icon" href="/favicon-16.png" sizes="16x16" type="image/png">
            <link rel="shortcut icon" href="/favicon.ico">
            <link rel="icon" type="image/png" sizes="32x32" href="/favicon-32.png">
            <link rel="icon" type="image/png" sizes="192x192" href="https://cdn.shop.example/icon-192.png">
            <link rel="icon" sizes="512x512" href="/icon-512.png">
            <link rel="icon" type="image/svg+xml" href="/icon.svg">
            <link rel="mask-icon" href="/mask.svg" color="#000">
            <LINK REL="Apple-Touch-Icon" HREF="apple.png">
            <link rel="stylesheet" href="/site.css">
        </head><body><link rel="icon" href="/late.png"></body></html>"##;
        assert_eq!(
            links(html),
            vec![
                "https://www.shop.example/sv/apple.png",
                "https://cdn.shop.example/icon-192.png",
                "https://www.shop.example/favicon-32.png",
                "https://www.shop.example/favicon.ico",
                "https://www.shop.example/icon-512.png",
            ]
        );
    }

    #[test]
    fn png_before_ico_at_the_same_size_and_base_href_counts() {
        let html = r#"<head><base href="https://static.shop.example/assets/">
            <link rel=icon href=fav.ico sizes=48x48>
            <link rel='icon' href='fav-48.png' sizes='48x48'>"#;
        assert_eq!(links(html), vec!["https://static.shop.example/assets/fav-48.png", "https://static.shop.example/assets/fav.ico"]);
    }

    #[test]
    fn only_https_and_nothing_from_comments_scripts_or_the_body() {
        let html = r#"<head>
            <!-- <link rel="icon" href="/commented.png"> -->
            <script>document.write('<link rel="icon" href="/scripted.png">')</script>
            <style>/* <link rel="icon" href="/styled.png"> */</style>
            <title>Icons &amp; <link rel="icon" href="/titled.png"></title>
            <link rel="icon" href="http://www.shop.example/plain.png">
            <link rel="icon" href="data:image/png;base64,iVBORw0KGgo=">
            <link rel="icon" href="javascript:alert(1)">
            <link rel="icon" href="https://user:pw@www.shop.example/x.png">
            <link rel="icon" href="//cdn.shop.example/p.png?v=1&amp;w=2">
            <link rel="icon" href="">
            </head><link rel="icon" href="/after-head.png">"#;
        assert_eq!(links(html), vec!["https://cdn.shop.example/p.png?v=1&w=2"]);
        assert_eq!(links("<head><link rel=icon href=/a.png"), vec!["https://www.shop.example/a.png"], "a tag cut off at the end of what was read");
        assert!(links("<head><script><link rel=icon href=/a.png>").is_empty(), "an unclosed script hides the rest");
        assert!(links("").is_empty());
        assert!(links("<<<<link<link rel=\"icon\" href=\"").is_empty());
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(decode_entities("a&amp;b&#47;c&#x2F;d&unknown;e&"), "a&b/c/d&unknown;e&");
    }

    #[test]
    fn redirects_stay_on_the_site() {
        let hosts = allowed_hosts("collector.se");
        assert!(hosts.contains(&"www.collector.se".to_string()) && hosts.contains(&"collector.se".to_string()));
        let hosts = allowed_hosts("news.fedex.com");
        assert!(hosts.contains(&"www.fedex.com".to_string()) && hosts.contains(&"www.news.fedex.com".to_string()));
        assert!(!hosts.contains(&"evil.com".to_string()));
    }
}
