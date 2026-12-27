//! The listener of people outside Rave (`FILES_EXTERNAL_BIND`): the same
//! application as the main listener, behind a gate that answers 404 for
//! every route `auth::external_scope` does not list for it (before any of
//! the route's own middleware runs), and for every page and file but their
//! page (`/guest`) and the web app's build files. So only that port need be
//! reachable from outside while the rest of Rave stays internal.
//!
//! Its cookies have names of their own (`ext_` in front, and `__Host-` in
//! front of that when the cookie is Secure, host-only and for `/`, so no
//! other site of the same domain can plant one), and it reads no others, so
//! a browser that reaches both listeners on one host name keeps the two
//! sets apart. Its sessions
//! are [`AuthMethod::ExternalListener`](crate::auth::session::AuthMethod)
//! and the session check takes them only here (and the main listener's only
//! there). Rate limits are its own (the routes' limiters are built again).

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::auth::external_scope;

/// What the listener's cookie names start with (after a `__Host-` or
/// `__Secure-` prefix).
pub const COOKIE_PREFIX: &str = "ext_";

const NAME_PREFIXES: [&str; 2] = ["__Host-", "__Secure-"];

/// The page of people outside Rave, below BASE_PATH.
const PAGE: &str = "/guest";

/// The gate: the listed API routes, their page, and build files.
pub async fn gate(base: String, req: Request, next: Next) -> Response {
    let matched = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_string()).filter(|m| !m.contains("__private__axum"));
    let path = req.uri().path().to_string();
    let below = path.strip_prefix(base.as_str()).unwrap_or(&path).to_string();
    let read = matches!(*req.method(), Method::GET | Method::HEAD);
    let ok = match matched.as_deref() {
        Some(m) if m.contains("/api/") => external_scope::on_listener(req.method(), m),
        Some(m) => read && matches!(m.strip_prefix(base.as_str()).unwrap_or(m), "/guest" | "/guest/"),
        None if read && (below.is_empty() || below == "/") => {
            return (StatusCode::SEE_OTHER, [(header::LOCATION, format!("{base}{PAGE}"))]).into_response();
        }
        // No route: a file of the web app (never sw.js, whose cache is the
        // main app's), nothing under /api.
        None => read && !below.contains("/api/") && !below.starts_with("/api") && super::is_asset_path(&below) && !below.ends_with("/sw.js"),
    };
    if !ok {
        return StatusCode::NOT_FOUND.into_response();
    }
    // The route table's probes see which requests the gate let through
    // (`routes/tests/route_table.rs`); it checks them all the same.
    #[cfg(test)]
    let _ = crate::routes::probe::passes(&req, "external_gate");
    next.run(req).await
}

/// The listener's own cookie names in and out: only its cookies are read
/// (by the names the routes know, those with `__Host-` first), and each one
/// set gets the listener's name.
pub async fn cookies(mut req: Request, next: Next) -> Response {
    let mut host = Vec::new();
    let mut plain = Vec::new();
    for v in req.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()) {
        for c in v.split(';') {
            let Some((name, value)) = c.trim().split_once('=') else { continue };
            let (secure, names) = inner_names(name);
            for n in names {
                (if secure { &mut host } else { &mut plain }).push(format!("{n}={value}"));
            }
        }
    }
    req.headers_mut().remove(header::COOKIE);
    host.append(&mut plain);
    if !host.is_empty()
        && let Ok(v) = HeaderValue::from_str(&host.join("; "))
    {
        req.headers_mut().insert(header::COOKIE, v);
    }
    let mut resp = next.run(req).await;
    let set: Vec<HeaderValue> = resp.headers().get_all(header::SET_COOKIE).iter().cloned().collect();
    resp.headers_mut().remove(header::SET_COOKIE);
    for v in set {
        if let Some(out) = v.to_str().ok().map(outer_cookie).and_then(|c| HeaderValue::from_str(&c).ok()) {
            resp.headers_mut().append(header::SET_COOKIE, out);
        }
    }
    resp
}

/// A cookie name as the browser has it → the names the routes may know it
/// by (whether it came with `__Host-`); none for a cookie that is not the
/// listener's. `__Host-ext_n` is `n` (a Secure cookie the listener named
/// so) or `__Host-n` (a route's own `__Host-` cookie); `__Secure-ext_n` is
/// `__Secure-n`; `ext_n` is `n`.
fn inner_names(name: &str) -> (bool, Vec<String>) {
    if let Some(n) = name.strip_prefix("__Host-").and_then(|r| r.strip_prefix(COOKIE_PREFIX)) {
        return (true, vec![n.to_string(), format!("__Host-{n}")]);
    }
    if let Some(n) = name.strip_prefix("__Secure-").and_then(|r| r.strip_prefix(COOKIE_PREFIX)) {
        return (true, vec![format!("__Secure-{n}")]);
    }
    if NAME_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return (false, vec![]);
    }
    (false, name.strip_prefix(COOKIE_PREFIX).map(str::to_string).into_iter().collect())
}

/// Whether a `Set-Cookie` value may carry `__Host-`: Secure, `Path=/`, no
/// `Domain`.
fn host_only(c: &str) -> bool {
    let attrs: Vec<String> = c.split(';').skip(1).map(|a| a.trim().to_ascii_lowercase()).collect();
    attrs.iter().any(|a| a == "secure") && attrs.iter().any(|a| a == "path=/") && !attrs.iter().any(|a| a.starts_with("domain="))
}

/// A `Set-Cookie` value with the listener's name: `ext_` in front of the
/// name, and `__Host-` in front of that when the cookie may have it (a
/// route's own `__Host-` or `__Secure-` prefix stays in front).
fn outer_cookie(c: &str) -> String {
    let c = c.trim_start();
    for p in NAME_PREFIXES {
        if let Some(rest) = c.strip_prefix(p) {
            return format!("{p}{COOKIE_PREFIX}{rest}");
        }
    }
    if host_only(c) {
        format!("__Host-{COOKIE_PREFIX}{c}")
    } else {
        format!("{COOKIE_PREFIX}{c}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_names_go_in_and_out_with_the_prefix() {
        // Not Secure (plain http): `ext_` only.
        assert_eq!(outer_cookie("rav_browser=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=60"), "ext_rav_browser=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=60");
        // Secure, host-only, for `/`: `__Host-` too.
        assert_eq!(
            outer_cookie("rav_browser=abc; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=60"),
            "__Host-ext_rav_browser=abc; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=60"
        );
        assert_eq!(outer_cookie("rav_x=1; Secure; Path=/api"), "ext_rav_x=1; Secure; Path=/api", "__Host- needs Path=/");
        assert_eq!(outer_cookie("rav_x=1; Secure; Path=/; Domain=example.com"), "ext_rav_x=1; Secure; Path=/; Domain=example.com");
        assert_eq!(outer_cookie("__Host-rav_x=1; Secure; Path=/"), "__Host-ext_rav_x=1; Secure; Path=/");
        // In: both spellings back to the routes' names, `__Host-` ones first.
        assert_eq!(inner_names("ext_rav_browser"), (false, vec!["rav_browser".to_string()]));
        assert_eq!(inner_names("__Host-ext_rav_browser"), (true, vec!["rav_browser".to_string(), "__Host-rav_browser".to_string()]));
        assert_eq!(inner_names("__Secure-ext_rav_x"), (true, vec!["__Secure-rav_x".to_string()]));
        assert_eq!(inner_names("rav_browser"), (false, vec![]), "the main listener's cookies are not read");
        assert_eq!(inner_names("__Host-rav_x"), (false, vec![]));
    }

    #[test]
    fn the_listener_lists_their_routes_only() {
        assert!(external_scope::on_listener(&Method::POST, "/api/auth/external/login"));
        assert!(external_scope::on_listener(&Method::GET, "/rave/api/files/shared-with-me"));
        assert!(!external_scope::on_listener(&Method::POST, "/api/auth/login"));
        assert!(!external_scope::on_listener(&Method::GET, "/api/files"));
        assert!(!external_scope::on_listener(&Method::GET, "/guest"));
    }
}
