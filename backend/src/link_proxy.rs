/// Link proxy: sign, verify, and rewrite email href links so they pass through
/// /api/link/{user} before reaching the destination.
///
/// Each proxy URL is HMAC-SHA256 signed over (url, user_hash, exp) so:
///   - Only the server can produce valid links (no open redirect)
///   - A link signed for user A is rejected under user B's session
///   - Links expire after 30 days
///
/// Excluded from proxying: mailto:, cid:, tel:, sms:, #anchors,
/// javascript:, data:, vbscript:, and empty hrefs.
use std::fmt::Write as FmtWrite;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use hmac::{KeyInit, Mac, SimpleHmac};
use sha2::Sha256;

// The key files (rave-core), at their old paths here.
pub use rave_core::key_file::load_or_create_key_file;
pub(crate) use rave_core::key_file::{tighten_secret_file, write_new_secret_file};
use rave_core::key_file::{decode_hex, encode_hex};

/// Wraps the link proxy secret so it can be passed as an Axum Extension.
/// Only present when LINK_PROXY_ENABLED=true.
#[derive(Clone)]
pub struct LinkProxySecret(pub Vec<u8>);

type HmacSha256 = SimpleHmac<Sha256>;

const EXPIRY_SECS: u64 = 30 * 24 * 3600;
const TAG_BYTES: usize = 16;

/// Generate or load the 32-byte proxy secret from `{data_dir}/link_proxy.key`.
/// Creates and persists the file on first run.
pub fn load_or_create_secret(data_dir: &str) -> Result<Vec<u8>, String> {
    load_or_create_key_file(data_dir, "link_proxy.key")
}

/// Rewrite all `http(s)://` hrefs in the given HTML to proxy URLs.
/// `base` is the scheme+host to prepend, e.g. `"https://mail.example.com"`.
pub fn rewrite_html_links(html: &str, secret: &[u8], user_hash: &str, base: &str) -> String {
    let exp = proxy_url_expiry();

    // Match href="..." and href='...' (both quote styles)
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html;

    while let Some(pos) = find_href(rest) {
        out.push_str(&rest[..pos.start]);

        let raw = &rest[pos.href_start..pos.href_end];
        let quote = pos.quote;

        if should_proxy(raw) {
            let signed = sign_url(secret, raw, user_hash, exp);
            let _ = write!(out, "href={quote}{base}/api/link/{user_hash}?{signed}{quote}");
        } else {
            let _ = write!(out, "href={quote}{raw}{quote}");
        }

        rest = &rest[pos.href_end + 1..]; // +1 to skip closing quote
    }

    out.push_str(rest);
    out
}

/// Build the HMAC-signed query string for a single URL.
/// Returns `u=<b64url>&exp=<exp>&s=<hex_tag>`.
pub fn sign_url(secret: &[u8], url: &str, user_hash: &str, exp: i64) -> String {
    let (u, s) = sign_parts(secret, url, user_hash, exp);
    format!("u={u}&exp={exp}&s={s}")
}

/// The signed parts for one URL: `(base64url(url), hex_tag)`, for callers that put
/// them in a path instead of a query string. Verify with [`verify`].
pub fn sign_parts(secret: &[u8], url: &str, user_hash: &str, exp: i64) -> (String, String) {
    let tag = compute_mac(secret, url, user_hash, exp);
    let u = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_bytes());
    (u, encode_hex(&tag))
}

/// Verify the query params from /api/link/{user}. Returns the destination URL on success.
pub fn verify(
    secret: &[u8],
    u: &str,
    exp: i64,
    s: &str,
    user_hash: &str,
) -> Result<String, &'static str> {
    let now = now_secs() as i64;
    if exp < now {
        return Err("link expired");
    }

    let url_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(u)
        .map_err(|_| "invalid url encoding")?;
    let url = String::from_utf8(url_bytes).map_err(|_| "url is not utf-8")?;

    let expected = compute_mac(secret, &url, user_hash, exp);
    let provided = decode_hex(s).map_err(|_| "invalid signature encoding")?;

    if provided.len() != TAG_BYTES || !constant_eq(&expected, &provided) {
        return Err("invalid signature");
    }

    // Final sanity: only redirect to http(s) destinations
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("non-http destination");
    }

    Ok(url)
}

fn compute_mac(secret: &[u8], url: &str, user_hash: &str, exp: i64) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(url.as_bytes());
    mac.update(b"\n");
    mac.update(user_hash.as_bytes());
    mac.update(b"\n");
    mac.update(exp.to_be_bytes().as_ref());
    mac.finalize().into_bytes()[..TAG_BYTES].to_vec()
}

fn should_proxy(href: &str) -> bool {
    let v = href.trim();
    if v.is_empty() || v.starts_with('#') {
        return false;
    }
    let scheme = match v.find(':') {
        Some(i) => v[..i].to_lowercase(),
        None => return false,
    };
    scheme == "http" || scheme == "https"
}

struct HrefPos {
    start: usize,
    quote: char,
    href_start: usize,
    href_end: usize,
}

/// Find the next `href=` attribute in `s`, return byte offsets.
fn find_href(s: &str) -> Option<HrefPos> {
    let bytes = s.as_bytes();
    let mut i = 0;

    while i + 5 < bytes.len() {
        // Case-insensitive search for "href="
        if bytes[i..].len() >= 5
            && bytes[i].eq_ignore_ascii_case(&b'h')
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'e')
            && bytes[i + 3].eq_ignore_ascii_case(&b'f')
            && bytes[i + 4] == b'='
        {
            let after_eq = i + 5;
            if after_eq >= bytes.len() {
                break;
            }
            let q = bytes[after_eq];
            if q == b'"' || q == b'\'' {
                let href_start = after_eq + 1;
                if let Some(end_off) = bytes[href_start..].iter().position(|&b| b == q) {
                    return Some(HrefPos {
                        start: i,
                        quote: q as char,
                        href_start,
                        href_end: href_start + end_off,
                    });
                }
            }
        }
        i += 1;
    }
    None
}

const DAY_SECS: u64 = 24 * 3600;

/// Expiry for a signed URL valid for at least `ttl_secs` from `now`, rounded up
/// to the end of a UTC day. Every rewrite of the same message on the same day
/// then yields the same URL, so browsers' caches (images are served immutable
/// for 30 days) hit and the reading pane's HTML does not change on a refetch.
pub fn day_bucket_expiry(now: u64, ttl_secs: u64) -> u64 {
    (now + ttl_secs).div_ceil(DAY_SECS) * DAY_SECS
}

/// [`day_bucket_expiry`] for the 30-day validity of proxy URLs, from now.
pub fn proxy_url_expiry() -> i64 {
    day_bucket_expiry(now_secs(), EXPIRY_SECS) as i64
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Constant-time equality for equal-length slices.
fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_stable_within_a_day_and_at_least_the_ttl() {
        let day = DAY_SECS;
        let start = 20_000 * day; // midnight UTC
        let first = day_bucket_expiry(start + 1, EXPIRY_SECS);
        for t in [start + 1, start + 3600, start + day - 1, start + day] {
            assert_eq!(day_bucket_expiry(t, EXPIRY_SECS), first, "t = {t}");
            assert!(day_bucket_expiry(t, EXPIRY_SECS) >= t + EXPIRY_SECS);
        }
        assert_eq!(day_bucket_expiry(start + day + 1, EXPIRY_SECS), first + day);
        assert!(first - (start + day) >= 29 * day);
    }
}
