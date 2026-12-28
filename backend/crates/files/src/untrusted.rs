//! Responses that carry files someone else made (mail attachments, files
//! added to a draft): their bytes and content type come from the sender, and
//! the API is served without the app's CSP (the server's `csp`). An SVG or HTML
//! file opened in its own tab must not run script with this origin, so every
//! such response gets `nosniff` and a sandboxing CSP, and only a few plain
//! types are shown inline; everything else is a download.

use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};

/// No script, no plugins, no requests; a unique origin.
pub const SANDBOX_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// Types a browser may show in a tab of its own. Not SVG, HTML, XML or
/// anything else that can carry script.
const INLINE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp", "application/pdf", "text/plain"];

fn base_type(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// Whether a file of this type may be served `inline`.
pub fn may_show_inline(content_type: &str) -> bool {
    INLINE_TYPES.contains(&base_type(content_type).as_str())
}

/// `nosniff` and the sandboxing CSP.
pub fn harden(headers: &mut HeaderMap) {
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(SANDBOX_CSP));
}

/// `data` as a file named `filename` of the sender's `content_type`:
/// `inline` only for the types in [`INLINE_TYPES`], `attachment` otherwise.
/// Previews (`<img>`, `<video>`, `fetch`, pdf.js) do not depend on the
/// disposition.
pub fn file_response(data: Vec<u8>, content_type: &str, filename: &str) -> Response {
    let mut res = axum::body::Body::from(data).into_response();
    let h = res.headers_mut();
    let (ct, kind) = match HeaderValue::from_str(content_type) {
        Ok(v) => (v, if may_show_inline(content_type) { "inline" } else { "attachment" }),
        Err(_) => (HeaderValue::from_static("application/octet-stream"), "attachment"),
    };
    h.insert(header::CONTENT_TYPE, ct);
    if let Ok(v) = HeaderValue::from_str(&crate::disposition(kind, filename)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    harden(h);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_types_are_inline() {
        for ct in ["image/png", "IMAGE/JPEG", "image/gif", "image/webp", "application/pdf", "text/plain; charset=utf-8"] {
            assert!(may_show_inline(ct), "{ct}");
        }
        for ct in ["image/svg+xml", "text/html", "application/xhtml+xml", "text/xml", "application/xml", "text/calendar", "video/mp4", "audio/mpeg", "application/octet-stream", ""] {
            assert!(!may_show_inline(ct), "{ct}");
        }
    }

    #[test]
    fn every_file_is_sandboxed() {
        let res = file_response(b"<svg onload=alert(1)/>".to_vec(), "image/svg+xml", "x.svg");
        let h = res.headers();
        assert_eq!(h[header::CONTENT_TYPE], "image/svg+xml");
        assert!(h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment; filename=\"x.svg\""));
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(h[header::CONTENT_SECURITY_POLICY], SANDBOX_CSP);

        let res = file_response(b"hi".to_vec(), "text/plain", "a.txt");
        assert!(res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline;"));
        assert_eq!(res.headers()[header::CONTENT_SECURITY_POLICY], SANDBOX_CSP);

        // A content type no header can carry becomes octet-stream.
        let res = file_response(Vec::new(), "text/plain\nx: y", "a");
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/octet-stream");
        assert!(res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment;"));
    }
}
