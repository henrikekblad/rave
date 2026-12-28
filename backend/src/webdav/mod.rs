//! Files over WebDAV (issue #119): `/dav/files/` is the top of the user's
//! *My files*, for Finder, Explorer, GNOME Files, Dolphin, davfs2, rclone and
//! the file apps of phones. Class 1 and 2 (`DAV: 1, 2`).
//!
//! - **Off** (404) unless `FILES_ENABLED`, and always in `DEMO_MODE`.
//!   `/dav/principals/` and `/dav/calendars/` are the CalDAV server's
//!   (`crate::caldav_server`, `CALDAV_SERVER_ENABLED`), `/dav/addressbooks/`
//!   the CardDAV server's (`crate::carddav_server`,
//!   `CARDDAV_SERVER_ENABLED`; the principal too for a contacts-only app
//!   password); this module checks the app password for all and hands
//!   those on.
//! - **Auth:** HTTP Basic, the user name is the Rave login and the password an
//!   app password (an app token with [`SCOPE_FILES_WEBDAV`], made in
//!   Settings → Apps & access (*Files on a computer*); a `calendar:dav`-only
//!   one gets 403 here), never the account
//!   password, so two-step verification holds. Failures count in the app
//!   tokens' per-address limiter (429 once over). No cookies, so no CSRF.
//! - **Files' rules hold:** names (`files::names`), the quota (507), the
//!   largest upload (413), the user's upload slots (503), `FILES_DIR`. A save
//!   is a new version; `If-Match` with an older etag keeps the save as a
//!   conflict version and answers 412, as the web app's save does. DELETE
//!   puts in the trash. A move or copy over an existing file is a new version
//!   of it (desktop apps save by moving a temporary file over the original).
//!   Clients' scratch files ([`scratch`]: `.DS_Store`, `._x`, `~$x`, fresh
//!   `*.tmp`) keep no versions and skip the trash.
//! - **ETags** are the files' version etags; folders have none.
//! - **Locks** ([`locks`]) are in memory, per user; the `If` header is
//!   evaluated (412) and a write to a locked resource without its token is 423.
//! - **Modification times** a client sends are kept ([`oc`]): `X-OC-Mtime`
//!   on a PUT, COPY or MOVE (answered `X-OC-MTime: accepted`), and a
//!   PROPPATCH of `DAV:lastmodified` (rclone), `DAV:getlastmodified` or
//!   Windows' `Win32LastModifiedTime`. They are the files' `modified_at`, so
//!   `getlastmodified`, `Last-Modified` and the web app's *Modified* show
//!   them; versions keep when they were saved.
//! - **Checksums:** the SHA-256 of a file's content as `oc:checksums` and in
//!   `OC-Checksum` on GET and PUT; a PUT's own `OC-Checksum` (SHA-256, SHA-1
//!   or MD5) is checked against what arrived (400 when it differs).
//! - Other dead properties are not stored: PROPPATCH answers 200 for
//!   properties outside `DAV:` (Windows' other file times) and 403 for
//!   `DAV:` ones.
//!
//! [`SCOPE_FILES_WEBDAV`]: crate::auth::app_tokens::SCOPE_FILES_WEBDAV

// Paths, XML, locks, ownCloud properties and scratch files are in the
// rave-files crate (`rave_files::webdav`), the handlers of `/dav/files/`
// in rave-files-app (`rave_files_app::webdav`); the dispatcher is here.
pub use rave_files::webdav::{path, xml};

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use base64::Engine;

use crate::auth::app_tokens::{self, AppTokenState, BearerRefusal, VerifiedToken};
use crate::auth::session::SessionState;
use crate::app::AppServices;
use crate::client_ip::ClientIp;

/// The realm in the Basic challenge.
const REALM: &str = "Basic realm=\"Rave Files\", charset=\"UTF-8\"";
/// What sandboxes anything served here, should a browser render it.
const SANDBOX: &str = "default-src 'none'; sandbox";

/// Whether `path` (below `BASE_PATH`) is WebDAV's.
pub fn is_dav_path(path: &str) -> bool {
    path == "/dav" || path.starts_with("/dav/")
}

/// Every request below `/dav`.
pub async fn handle(
    services: AppServices,
    Extension(tokens): Extension<Arc<AppTokenState>>,
    ClientIp(ip): ClientIp,
    req: Request,
) -> Response {
    let mut res = dispatch(services, tokens, ip, req).await;
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(SANDBOX));
    if !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    }
    res
}

async fn dispatch(services: AppServices, tokens: Arc<AppTokenState>, ip: IpAddr, req: Request) -> Response {
    let config = services.config.clone();
    if config.demo.mode {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Four parts: `/dav/files/` (Files), `/dav/calendars/`
    // (crate::caldav_server), `/dav/addressbooks/` (crate::carddav_server),
    // and what clients of both start from: `/dav/` itself and
    // `/dav/principals/`. Each answers only when it is switched on.
    let path = req.uri().path().to_string();
    let (files_on, calendars_on, contacts_on) = (config.files_enabled, config.caldav_server_on(), config.carddav_server_on());
    let principals = crate::carddav_server::is_principal_path(&path);
    let caldav = !principals && crate::caldav_server::is_caldav_path(&path);
    let carddav = crate::carddav_server::is_carddav_path(&path);
    let root = path == "/dav" || path == "/dav/";
    let on = if principals {
        calendars_on || contacts_on
    } else if caldav {
        calendars_on
    } else if carddav {
        contacts_on
    } else if root {
        files_on || calendars_on || contacts_on
    } else {
        files_on
    };
    if !on {
        return StatusCode::NOT_FOUND.into_response();
    }
    if req.method() == Method::OPTIONS {
        return if carddav || ((principals || root) && contacts_on) {
            crate::carddav_server::options(calendars_on)
        } else if caldav || principals || (root && calendars_on) {
            crate::caldav_server::options()
        } else {
            rave_files_app::webdav::options()
        };
    }
    let token = match authenticate(&services, &tokens, ip, req.headers()).await {
        Ok(t) => t,
        Err(res) => return res,
    };
    // An app password reaches the parts its scope names: Files, calendars, contacts or several.
    let may_files = files_on && app_tokens::is_webdav(&token.scope);
    let may_calendars = calendars_on && app_tokens::is_caldav(&token.scope);
    let may_contacts = contacts_on && app_tokens::is_carddav(&token.scope);
    // The principal is the CalDAV server's (with the address-book home when
    // the password reaches contacts too), else the CardDAV server's.
    if caldav || (principals && may_calendars) {
        if !may_calendars {
            return StatusCode::FORBIDDEN.into_response();
        }
        return crate::caldav_server::handle(services.base(), token, req).await;
    }
    if carddav || principals {
        if !may_contacts {
            return StatusCode::FORBIDDEN.into_response();
        }
        return crate::carddav_server::handle(services, token, req).await;
    }
    let base = config.base_path.as_deref().unwrap_or_default().trim_end_matches('/').to_string();
    if root {
        if req.method().as_str() == "PROPFIND" {
            let principal = (may_calendars || may_contacts).then(|| crate::caldav_server::principal_href(&base, &token.login));
            return dav_root(&base, req.headers(), may_files, principal);
        }
        return StatusCode::NOT_FOUND.into_response();
    }
    if !may_files {
        return StatusCode::FORBIDDEN.into_response();
    }
    let session = session_for(&token, &services.config);
    let Some(names) = path::segments(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    rave_files_app::webdav::files(services.base(), session, base, names, req).await
}

fn challenge() -> Response {
    let mut res = StatusCode::UNAUTHORIZED.into_response();
    res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(REALM));
    res
}

/// `(user, password)` of a Basic `Authorization` header.
fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, rest) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") || rest.len() > 1024 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(rest.trim()).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let (user, pass) = text.split_once(':')?;
    Some((user.to_string(), pass.to_string()))
}

/// The app password of a request: genuine, a WebDAV one, for the user named.
/// A request without credentials is a client asking for the challenge (not
/// counted as a failure); a wrong or unparsable one counts.
async fn authenticate(services: &AppServices, state: &AppTokenState, ip: IpAddr, headers: &HeaderMap) -> Result<VerifiedToken, Response> {
    if !headers.contains_key(header::AUTHORIZATION) {
        return Err(challenge());
    }
    let creds = basic(headers);
    let password = creds.as_ref().map(|(_, p)| p.trim()).filter(|p| !p.is_empty());
    let token = match app_tokens::verify_token(password, ip, state, &services.server_db, &services.db_pool_manager).await {
        Ok(t) => t,
        Err(BearerRefusal::RateLimited) => {
            let mut res = StatusCode::TOO_MANY_REQUESTS.into_response();
            res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("600"));
            return Err(res);
        }
        Err(_) => return Err(challenge()),
    };
    // Genuine, but not an app password (a badge or agent token): refused, not counted.
    if !app_tokens::is_app_password(&token.scope) {
        return Err(challenge());
    }
    // The user name must be the token's login: a password typed for another
    // account is a mistake to tell, not to let through.
    let user = creds.map(|(u, _)| u).unwrap_or_default();
    if !user.trim().eq_ignore_ascii_case(token.login.trim()) {
        state.limiter.fail(ip);
        return Err(challenge());
    }
    // Never create a database for a user directory that is not there.
    if !services.db_pool_manager.has_user_db(&token.user_hash) {
        return Err(StatusCode::FORBIDDEN.into_response());
    }
    crate::auth::app_tokens::touch(&services.server_db, &token.id).await;
    Ok(token)
}

/// The account id of the session a WebDAV request runs as.
pub const ACCOUNT_PREFIX: &str = "dav:";

fn session_for(token: &VerifiedToken, config: &crate::config::AppConfig) -> SessionState {
    SessionState {
        account_id: format!("{ACCOUNT_PREFIX}{}", token.id),
        email: token.login.clone(),
        password: String::new(),
        user_hash: token.user_hash.clone(),
        imap_host: config.imap_host.clone().unwrap_or_default(),
        imap_port: config.imap_port,
        imap_tls: config.tls_enabled,
        smtp_host: config.smtp_host.clone().unwrap_or_default(),
        smtp_port: config.smtp_port,
        smtp_tls: config.tls_enabled,
        created_at: chrono::Utc::now().timestamp_millis(),
        last_accessed: Instant::now(),
        timeout_override: None,
        // Folder names of mail are never shown here.
        folder_key: [0u8; 32],
        // An app password is not a sign-in: never counts as two-step verified.
        auth_method: crate::auth::session::AuthMethod::Password,
        local_step_up: None,
        agent: None,
    }
}

/// `/dav/` itself: the user's principal (calendar and contacts clients start
/// here, after `/.well-known/caldav` or `carddav`) when the app password
/// reaches calendars or contacts, and one
/// collection, `files/`, when it reaches Files.
fn dav_root(base: &str, headers: &HeaderMap, files: bool, principal: Option<String>) -> Response {
    let depth = headers.get("depth").and_then(|v| v.to_str().ok()).unwrap_or("1").trim().to_string();
    let collection = "<D:resourcetype><D:collection/></D:resourcetype>".to_string();
    let mut found = vec![collection.clone()];
    if let Some(p) = &principal {
        let href = format!("<D:href>{}</D:href>", crate::dav::escape(p));
        found.push(format!("<D:current-user-principal>{href}</D:current-user-principal>"));
        found.push(format!("<D:principal-URL>{href}</D:principal-URL>"));
    }
    let mut responses = vec![xml::Response { href: format!("{base}/dav/"), found, missing: vec![], other: vec![] }];
    if depth != "0" && files {
        responses.push(xml::Response {
            href: format!("{base}{}/", path::FILES),
            found: vec![collection, "<D:displayname>files</D:displayname>".into()],
            missing: vec![],
            other: vec![],
        });
    }
    rave_files_app::webdav::multistatus(xml::multistatus(&responses))
}

