//! Inline (cid:) images of cached mail.
//!
//! The cached HTML keeps the mail's own `cid:` references and the image bytes
//! are stored once in `inline_parts` (V056). The message response turns the
//! references into `/api/inline/{key}/{part}/{filename}` URLs, so the JSON stays
//! small and "Save image as" gets the attachment's name. Before V056 the images
//! were base64 data: URIs inside the cached HTML; such a body is converted the
//! first time it is opened ([`convert_legacy`]).
//!
//! A reply or forward quotes the HTML with those URLs in it; the send path turns
//! them back into `cid:` parts ([`resolve_for_send`]), so the recipient gets the
//! images as real inline parts.

use std::collections::HashMap;
use std::sync::LazyLock;

use base64::Engine;
use regex::Regex;
use sha2::{Digest, Sha256};

use crate::db::inline_parts::InlinePart;
use crate::messages::types::AttachmentMeta;

/// The cid: references in an HTML body, as `(start, end, cid)` byte ranges of
/// the whole `cid:...` token. One linear pass; the value ends at a quote,
/// whitespace, `)`, `>` or `<`.
fn cid_refs(html: &str) -> Vec<(usize, usize, &str)> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = find_ascii_ci(&bytes[from..], b"cid:") {
        let start = from + i;
        let value_start = start + 4;
        let len = bytes[value_start..]
            .iter()
            .position(|b| matches!(b, b'"' | b'\'' | b')' | b'>' | b'<' | b'&') || b.is_ascii_whitespace())
            .unwrap_or(bytes.len() - value_start);
        let end = value_start + len;
        if len > 0 {
            out.push((start, end, &html[value_start..end]));
        }
        from = end.max(start + 4);
    }
    out
}

fn find_ascii_ci(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}

/// The cids an HTML body refers to.
pub fn referenced_cids(html: &str) -> std::collections::HashSet<&str> {
    cid_refs(html).into_iter().map(|(_, _, cid)| cid).collect()
}

/// Key for a message's inline parts: a hash of their index, type, name and
/// bytes (`""` when there are none). The same mail in another folder gets the
/// same key; another mail cannot claim it the way it could a Message-ID.
pub fn key_for(parts: &[InlinePart]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.part.to_le_bytes());
        for field in [p.content_id.as_bytes(), p.content_type.as_bytes(), p.filename.as_deref().unwrap_or("").as_bytes()] {
            h.update((field.len() as u64).to_le_bytes());
            h.update(field);
        }
        h.update((p.data.len() as u64).to_le_bytes());
        h.update(&p.data);
    }
    let digest = h.finalize();
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// A valid inline key (32 lowercase hex digits).
pub fn is_key(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The base media type, lowercased and without parameters.
fn base_type(t: &str) -> String {
    t.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// Turn the cid: references of a cached body into inline image URLs. Only the
/// message's inline attachments are linked; anything else is left alone.
pub fn link_html(html: &str, attachments: &[AttachmentMeta], key: &str, base_path: &str, account_id: &str) -> String {
    if !is_key(key) {
        return html.to_string();
    }
    let urls: HashMap<&str, String> = attachments
        .iter()
        .filter_map(|a| {
            let cid = a.content_id.as_deref()?;
            let part: u32 = a.id.parse().ok()?;
            let name = display_name(a.filename.as_deref(), &base_type(&a.content_type), part);
            Some((cid, url(base_path, key, part, &name, account_id)))
        })
        .collect();
    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    for (start, end, cid) in cid_refs(html) {
        if let Some(u) = urls.get(cid) {
            out.push_str(&html[last..start]);
            out.push_str(u);
            last = end;
        }
    }
    out.push_str(&html[last..]);
    out
}

fn url(base_path: &str, key: &str, part: u32, name: &str, account_id: &str) -> String {
    let mut u = format!("{base_path}/api/inline/{key}/{part}/{}", percent(name));
    if !account_id.is_empty() {
        u.push_str("?account_id=");
        u.push_str(&percent(account_id));
    }
    u
}

fn percent(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The attachment's filename (without control characters), else `image-N.ext`.
pub fn display_name(filename: Option<&str>, content_type: &str, part: u32) -> String {
    filename
        .map(|f| f.chars().filter(|c| !c.is_control() && *c != '/' && *c != '\\').collect::<String>())
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| {
            format!("image-{}.{}", part + 1, crate::inline_parts::extension_for(&base_type(content_type)))
        })
}

/// A pre-V056 data: image: `data:image/...;base64,...`.
static DATA_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"data:(image/[\w.+-]+);base64,([A-Za-z0-9+/=]+)").expect("valid regex"));

/// Convert a body cached before V056: the data: images that came from the
/// message's inline attachments (same media type and size) become `cid:`
/// references again, and their bytes parts. Data: images the sender wrote
/// into the HTML stay as they are. Run once per message, off the async runtime.
/// `None` when there is nothing to convert.
pub fn convert_legacy(html: &str, attachments: &[AttachmentMeta]) -> Option<(String, Vec<InlinePart>)> {
    let candidates: Vec<&AttachmentMeta> = attachments.iter().filter(|a| a.content_id.is_some() && a.inline).collect();
    if candidates.is_empty() || !html.contains("data:image/") {
        return None;
    }
    let mut parts: Vec<InlinePart> = Vec::new();
    let mut out = String::with_capacity(html.len() / 4);
    let mut last = 0;
    for caps in DATA_IMAGE.captures_iter(html) {
        let whole = caps.get(0).expect("match");
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&caps[2]) else { continue };
        let ct = caps[1].to_ascii_lowercase();
        let fits = |a: &&&AttachmentMeta| a.size == bytes.len();
        // The same image can be referenced twice; reuse its part.
        let found = candidates
            .iter()
            .filter(fits)
            .find(|a| base_type(&a.content_type) == ct)
            .or_else(|| candidates.iter().find(fits));
        let Some(att) = found else { continue };
        let Ok(part) = att.id.parse::<u32>() else { continue };
        let cid = att.content_id.clone().unwrap_or_default();
        if !parts.iter().any(|p| p.part == part) {
            parts.push(InlinePart {
                part,
                content_id: cid.clone(),
                content_type: base_type(&att.content_type),
                filename: att.filename.clone(),
                data: bytes,
            });
        }
        out.push_str(&html[last..whole.start()]);
        out.push_str("cid:");
        out.push_str(&cid);
        last = whole.end();
    }
    if parts.is_empty() {
        return None;
    }
    out.push_str(&html[last..]);
    parts.sort_by_key(|p| p.part);
    Some((out, parts))
}

/// An inline image URL in outgoing HTML (from a quoted reply or a forward), with
/// any origin, base path, filename and query.
static INLINE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:https?://[^/"'\s<>]+)?[^"'\s<>()=]*?/api/inline/([0-9a-f]{32})/(\d+)(?:/[^"'\s<>?)]*)?(?:\?[^"'\s<>)]*)?"#)
        .expect("valid regex")
});

/// Replace the inline image URLs in outgoing HTML with `cid:` references, and
/// return the parts to attach (looked up with `lookup(key, part)`). URLs whose
/// part is gone are left as they are.
pub fn resolve_for_send(
    html: &str,
    mut lookup: impl FnMut(&str, u32) -> Option<InlinePart>,
) -> (String, Vec<InlinePart>) {
    if !html.contains("/api/inline/") {
        return (html.to_string(), Vec::new());
    }
    let mut found: HashMap<(String, u32), Option<String>> = HashMap::new();
    let mut parts = Vec::new();
    let out = INLINE_URL.replace_all(html, |c: &regex::Captures| {
        let key = c[1].to_string();
        let Ok(part) = c[2].parse::<u32>() else { return c[0].to_string() };
        let cid = found
            .entry((key.clone(), part))
            .or_insert_with(|| {
                lookup(&key, part).map(|mut p| {
                    let cid = format!("{part}.{key}@rav");
                    p.content_id = cid.clone();
                    // The type the bytes are, not the label they came with
                    // (Outlook labels a JPEG signature image/png).
                    if let Some(ct) = sniff_image_type(&p.data) {
                        p.content_type = ct.to_string();
                    }
                    parts.push(p);
                    cid
                })
            })
            .clone();
        match cid {
            Some(cid) => format!("cid:{cid}"),
            None => c[0].to_string(),
        }
    });
    (out.into_owned(), parts)
}

/// An image's media type from its first bytes (JPEG, PNG, GIF, WebP), when
/// it is one of those.
fn sniff_image_type(data: &[u8]) -> Option<&'static str> {
    match data {
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// The file extension of an inline image's media type (`png` when unknown).
pub(crate) fn extension_for(content_type: &str) -> &'static str {
    match content_type {
        "image/jpeg" | "image/jpg" | "image/pjpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "image/avif" => "avif",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        "image/tiff" => "tif",
        _ => "png",
    }
}

/// `inline; filename="ascii fallback"; filename*=UTF-8''percent-encoded` so
/// names with å/ä/ö survive.
pub(crate) fn content_disposition(name: &str) -> String {
    disposition("inline", name)
}

/// `<kind>; filename="ascii fallback"; filename*=UTF-8''percent-encoded`
/// (`kind` is `inline` or `attachment`).
pub(crate) fn disposition(kind: &str, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii() && c != '"' && c != '\\' && !c.is_ascii_control() { c } else { '_' })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(id: &str, cid: &str, name: Option<&str>, ct: &str, size: usize) -> AttachmentMeta {
        AttachmentMeta { id: id.into(), filename: name.map(Into::into), content_type: ct.into(), size, content_id: Some(cid.into()), inline: true, risk: None }
    }

    fn part(n: u32, data: &[u8]) -> InlinePart {
        InlinePart { part: n, content_id: format!("c{n}"), content_type: "image/png".into(), filename: None, data: data.to_vec() }
    }

    #[test]
    fn sent_inline_images_carry_the_type_of_their_bytes() {
        let key = key_for(&[part(0, b"x")]);
        let html = format!(r#"<img src="/api/inline/{key}/1/sig.png"><img src="/api/inline/{key}/2/a.png"><img src="/api/inline/{key}/3/b.bin">"#);
        let (_, parts) = resolve_for_send(&html, |_, n| {
            let data: &[u8] = match n {
                1 => &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0],
                2 => b"\x89PNG\r\n",
                _ => b"not an image",
            };
            Some(InlinePart { part: n, content_id: String::new(), content_type: "image/png".into(), filename: None, data: data.to_vec() })
        });
        let types: Vec<&str> = parts.iter().map(|p| p.content_type.as_str()).collect();
        assert_eq!(types, ["image/jpeg", "image/png", "image/png"]);
        assert_eq!(sniff_image_type(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    }

    #[test]
    fn key_is_stable_and_content_bound() {
        let a = key_for(&[part(0, b"abc")]);
        assert!(is_key(&a));
        assert_eq!(a, key_for(&[part(0, b"abc")]));
        assert_ne!(a, key_for(&[part(0, b"abd")]));
        assert_ne!(a, key_for(&[part(1, b"abc")]));
        assert_eq!(key_for(&[]), "");
        assert!(!is_key("../etc"));
    }

    #[test]
    fn finds_cid_references() {
        let html = r#"<img src="cid:a@x"><img src='CID:b'> url(cid:c) cid:"#;
        let cids: Vec<_> = cid_refs(html).into_iter().map(|r| r.2).collect();
        assert_eq!(cids, ["a@x", "b", "c"]);
    }

    #[test]
    fn links_only_inline_attachments_with_names() {
        let key = key_for(&[part(0, b"x")]);
        let atts = [att("1", "img1", Some("skärm bild.png"), "image/png", 3), att("2", "img10", None, "image/jpeg; name=x", 3)];
        let html = r#"<img src="cid:img1"><img src="cid:img10"><img src="cid:other">"#;
        let out = link_html(html, &atts, &key, "/rav", "a@b");
        assert_eq!(
            out,
            format!(
                r#"<img src="/rav/api/inline/{key}/1/sk%C3%A4rm%20bild.png?account_id=a%40b"><img src="/rav/api/inline/{key}/2/image-3.jpg?account_id=a%40b"><img src="cid:other">"#
            )
        );
        // No key (no parts, or not converted): untouched.
        assert_eq!(link_html(html, &atts, "", "", ""), html);
    }

    #[test]
    fn converts_legacy_data_images() {
        let atts = [att("0", "pic", Some("pic.png"), "image/png", 3), att("1", "doc", Some("a.pdf"), "application/pdf", 9)];
        let html = r#"<img src="data:image/png;base64,AQID"> <img src="data:image/png;base64,AQID"> <img src="data:image/gif;base64,AQIDBA==">"#;
        let (out, parts) = convert_legacy(html, &atts).unwrap();
        // The sender's own data: image (no matching attachment) stays.
        assert_eq!(out, r#"<img src="cid:pic"> <img src="cid:pic"> <img src="data:image/gif;base64,AQIDBA==">"#);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].data, vec![1, 2, 3]);
        assert_eq!(parts[0].content_id, "pic");
        assert_eq!(parts[0].filename.as_deref(), Some("pic.png"));
        // Nothing to do.
        assert!(convert_legacy("<p>hi</p>", &atts).is_none());
        assert!(convert_legacy(r#"<img src="data:image/gif;base64,AQIDBA==">"#, &atts).is_none());
    }

    #[test]
    fn resolves_urls_back_to_cid_parts() {
        let key = "0123456789abcdef0123456789abcdef";
        let html = format!(
            r#"<p>Hi</p><blockquote><img src="https://mail.example.com/rav/api/inline/{key}/1/bild.png?account_id=a%40b&amp;x=1"><img src="/api/inline/{key}/1/bild.png"><img src="/api/inline/{key}/7/gone.png"></blockquote>"#
        );
        let (out, parts) = resolve_for_send(&html, |k, p| (k == key && p == 1).then(|| part(1, b"img")));
        assert_eq!(
            out,
            format!(
                r#"<p>Hi</p><blockquote><img src="cid:1.{key}@rav"><img src="cid:1.{key}@rav"><img src="/api/inline/{key}/7/gone.png"></blockquote>"#
            )
        );
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].content_id, format!("1.{key}@rav"));
        assert_eq!(resolve_for_send("<p>x</p>", |_, _| None).0, "<p>x</p>");
    }

    #[test]
    fn disposition_has_utf8_name() {
        assert_eq!(
            content_disposition("bild å.png"),
            "inline; filename=\"bild _.png\"; filename*=UTF-8''bild%20%C3%A5.png"
        );
    }
}
