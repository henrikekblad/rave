//! What ownCloud added to WebDAV and sync clients use (rclone's `owncloud`
//! vendor, the ownCloud and Nextcloud desktop clients): the file's own
//! modification time sent with a save (`X-OC-Mtime`, answered
//! `X-OC-MTime: accepted`), and checksums (`OC-Checksum` on a save, checked;
//! Rave's in `OC-Checksum` answers and the `oc:checksums` property).
//!
//! Rave keeps one checksum per stored content, its SHA-256. rclone reads only
//! `SHA1:` and `MD5:` from these and skips the rest, so it sees no checksum
//! here and compares sizes and times.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use futures::{Stream, TryStreamExt};
use md5::Md5;
// sha1 and md-5 share digest 0.10 (sha2 is on 0.11).
use sha1::{Digest, Sha1};

/// The header with the file's modification time, in a PUT, COPY or MOVE.
pub const MTIME: &str = "x-oc-mtime";
/// The answer's header when that time was kept (ownCloud's spelling).
pub const MTIME_ACCEPTED: &str = "X-OC-MTime";
/// A save's checksums (`SHA1:ab… MD5:cd…`), and Rave's in an answer.
pub const CHECKSUM: &str = "oc-checksum";
/// The latest time taken: 9999-12-31T23:59:59Z (a date the web app can show).
const MAX_TIME: i64 = 253_402_300_799;

/// A modification time in Unix seconds (`1700000000`, or with a fraction,
/// which is cut off). `None`: not one, or before 1970-01-01T00:00:01 or
/// after the year 9999.
pub fn parse_mtime(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let t: f64 = raw.parse().ok()?;
    let t = t.floor();
    (t >= 1.0 && t <= MAX_TIME as f64).then_some(t as i64)
}

/// A time a PROPPATCH sets: Unix seconds (rclone's `lastmodified`) or an
/// HTTP date (`getlastmodified`, Windows' `Win32LastModifiedTime`).
pub fn parse_time(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if let Some(t) = parse_mtime(raw) {
        return Some(t);
    }
    let at = chrono::DateTime::parse_from_rfc2822(raw).or_else(|_| chrono::DateTime::parse_from_rfc3339(raw)).ok()?.timestamp();
    (1..=MAX_TIME).contains(&at).then_some(at)
}

/// The value of an answer's `OC-Checksum` and of `oc:checksum`.
pub fn checksum_value(sha256: &str) -> String {
    format!("SHA256:{sha256}")
}

/// The `oc:checksums` property of a file.
pub fn checksums_prop(sha256: &str) -> String {
    format!("<oc:checksums xmlns:oc=\"{}\"><oc:checksum>{}</oc:checksum></oc:checksums>", super::xml::OC_NS, checksum_value(sha256))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Algo {
    Sha256,
    Sha1,
    Md5,
}

#[derive(Default)]
struct Hashers {
    sha1: Option<Sha1>,
    md5: Option<Md5>,
}

/// The checksums a save came with, checked against its bytes as they are
/// staged. Types Rave does not know (`ADLER32`, `SHA3-256`) are skipped.
pub struct Check {
    expected: Vec<(Algo, String)>,
    hashers: Arc<Mutex<Hashers>>,
}

impl Check {
    /// `None`: the header names nothing Rave can check.
    pub fn new(raw: Option<&str>) -> Option<Self> {
        let mut expected = Vec::new();
        for part in raw?.split_whitespace() {
            let Some((kind, hex)) = part.split_once(':') else { continue };
            let algo = match kind.to_ascii_uppercase().as_str() {
                "SHA256" | "SHA-256" => Algo::Sha256,
                "SHA1" | "SHA-1" => Algo::Sha1,
                "MD5" => Algo::Md5,
                _ => continue,
            };
            expected.push((algo, hex.to_ascii_lowercase()));
        }
        if expected.is_empty() {
            return None;
        }
        let hashers = Hashers {
            sha1: expected.iter().any(|(a, _)| *a == Algo::Sha1).then(Sha1::new),
            md5: expected.iter().any(|(a, _)| *a == Algo::Md5).then(Md5::new),
        };
        Some(Check { expected, hashers: Arc::new(Mutex::new(hashers)) })
    }

    /// Whether every checksum sent is the one of the bytes staged (whose
    /// SHA-256 the staging made). Call once, after the body has been read.
    pub fn holds(&self, sha256: &str) -> bool {
        let mut h = self.hashers.lock().unwrap_or_else(|e| e.into_inner());
        let sha1 = h.sha1.take().map(|d| hex(&d.finalize()));
        let md5 = h.md5.take().map(|d| hex(&d.finalize()));
        self.expected.iter().all(|(algo, want)| {
            let got = match algo {
                Algo::Sha256 => Some(sha256),
                Algo::Sha1 => sha1.as_deref(),
                Algo::Md5 => md5.as_deref(),
            };
            got == Some(want.as_str())
        })
    }
}

/// `body`, also hashed for `check` as it is read (SHA-1 and MD5 only when
/// the client sent them; the staging makes the SHA-256).
pub fn hashing<S, E>(body: S, check: Option<&Check>) -> impl Stream<Item = Result<Bytes, E>> + Unpin + use<S, E>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    let hashers = check.map(|c| c.hashers.clone());
    body.inspect_ok(move |chunk| {
        if let Some(h) = &hashers {
            let mut h = h.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(d) = h.sha1.as_mut() {
                d.update(chunk);
            }
            if let Some(d) = h.md5.as_mut() {
                d.update(chunk);
            }
        }
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use sha2::Digest as _;

    #[test]
    fn mtimes() {
        assert_eq!(parse_mtime("1700000000"), Some(1_700_000_000));
        assert_eq!(parse_mtime(" 1700000000.987 "), Some(1_700_000_000));
        assert_eq!(parse_mtime("0"), None);
        assert_eq!(parse_mtime("-5"), None);
        assert_eq!(parse_mtime("1e9"), None);
        assert_eq!(parse_mtime("NaN"), None);
        assert_eq!(parse_mtime(""), None);
        assert_eq!(parse_mtime("99999999999999"), None);
        assert_eq!(parse_time("Tue, 14 Nov 2023 22:13:20 GMT"), Some(1_700_000_000));
        assert_eq!(parse_time("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(parse_time("1700000000"), Some(1_700_000_000));
        assert_eq!(parse_time("yesterday"), None);
    }

    #[tokio::test]
    async fn checksums_are_checked_as_the_body_is_read() {
        let body = b"hello\n";
        let sha256 = hex(&sha2::Sha256::digest(body));
        let sha1 = hex(&Sha1::digest(body));
        let md5 = hex(&Md5::digest(body));
        assert!(Check::new(None).is_none());
        assert!(Check::new(Some("ADLER32:084b021f")).is_none(), "nothing Rave knows");
        let read = |check: Check| async move {
            let stream = futures::stream::iter(vec![Ok::<_, std::io::Error>(Bytes::from_static(b"hel")), Ok(Bytes::from_static(b"lo\n"))]);
            let mut s = hashing(stream, Some(&check));
            while s.next().await.is_some() {}
            check
        };
        let c = read(Check::new(Some(&format!("SHA1:{} MD5:{} ADLER32:084b021f", sha1.to_uppercase(), md5))).unwrap()).await;
        assert!(c.holds(&sha256));
        let c = read(Check::new(Some(&format!("sha256:{sha256}"))).unwrap()).await;
        assert!(c.holds(&sha256));
        let c = read(Check::new(Some(&format!("SHA1:{} MD5:{}", sha1, "0".repeat(32)))).unwrap()).await;
        assert!(!c.holds(&sha256), "one wrong is a mismatch");
        assert_eq!(checksums_prop("ab"), "<oc:checksums xmlns:oc=\"http://owncloud.org/ns\"><oc:checksum>SHA256:ab</oc:checksum></oc:checksums>");
    }
}
