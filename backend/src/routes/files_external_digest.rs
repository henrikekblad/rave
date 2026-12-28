//! The daily mail to people outside Rave about new files
//! (`crate::files::external_digest`, docs/files.md "People outside Rave"):
//! the nightly pass that sends it, their switch in their Settings
//! (`GET/PUT /api/external/digest`) and the link in the mail that turns it
//! off without signing in (`/api/auth/external/digest-off?u=&t=`: a page
//! that asks, then a POST that does it, so a mail scanner opening the link
//! changes nothing).

use axum::extract::Query;
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::AppServices;
use super::files_external::{external_user, live_inviters, log_to, public_base};
use super::oidc::background_sender;
use crate::auth::session::SessionState;
use crate::error::{AppError, codes};
use crate::files::db as fdb;
use crate::files::external as ext;
use crate::files::external_digest::{self as digest, Candidate, ShareNews};
use crate::files::now;
use crate::files::ops::status;
use crate::files::share_views::{on_owner, server, share_root};

/// How often the pass looks whether a mail is due (it goes in the hour
/// `FILES_EXTERNAL_DIGEST_HOUR`, once a day).
const TICK: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// The most new files looked at per share (the mail names 20 of them).
const MAX_FILES: u32 = 500;

/// Run the pass every quarter of an hour while sharing with people outside
/// Rave is on.
pub(crate) fn spawn(services: AppServices) {
    if !services.config.files_external_on() || services.config.demo.mode {
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let sent = run(&services, Utc::now()).await;
            if sent > 0 {
                tracing::info!(sent, "Files: daily mail about new files sent to people outside Rave");
            }
        }
    });
}

fn key(services: &AppServices) -> Result<Vec<u8>, String> {
    crate::link_proxy::load_or_create_key_file(&services.config.data_dir, digest::KEY_FILE)
}

/// The link in a mail that turns the person's mail off.
fn off_link(base: &str, key: &[u8], id: &str) -> String {
    format!("{base}/api/auth/external/digest-off?u={id}&t={}", digest::off_token(key, id))
}

/// One pass at `now`: every person and sharer whose mail is due and who
/// have something new get it. How many mails went.
pub(crate) async fn run(services: &AppServices, now: DateTime<Utc>) -> usize {
    let Some(base) = public_base(services) else {
        tracing::debug!("Files: no public address for links (FILES_EXTERNAL_URL or WEBAUTHN_RP_ORIGIN); no daily mail");
        return 0;
    };
    let key = match key(services) {
        Ok(k) => k,
        Err(e) => {
            tracing::warn!(error = %e, "Files: the key for the daily mail's links could not be read");
            return 0;
        }
    };
    let candidates = match server(&services.base(), digest::candidates).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "Files: could not read who gets the daily mail");
            return 0;
        }
    };
    let hour = services.config.files_external_digest_hour;
    let mut sent = 0;
    for c in candidates {
        let owner = c.inviter_hash.clone();
        let tz = crate::db::pool::with_user_db(&services.db_pool_manager, &owner, |conn| Ok::<_, String>(crate::db::calendar::saved_time_zone(conn)))
            .await
            .ok()
            .flatten()
            .and_then(|z| z.parse::<chrono_tz::Tz>().ok());
        if !digest::due(now, tz, hour, c.sent_at) {
            continue;
        }
        if send_one(services, &base, &key, &c, now).await {
            sent += 1;
        }
    }
    sent
}

/// What is new for the person in the sharer's shares.
async fn news(services: &AppServices, c: &Candidate) -> Vec<ShareNews> {
    let (uid, owner) = (c.user.id.clone(), c.inviter_hash.clone());
    let seen = server(&services.base(), move |conn| ext::seen_of(conn, &uid, &owner)).await.unwrap_or_default();
    let mut out = Vec::new();
    for share in &c.shares {
        let Some(root) = share_root(&services.base(), share).await else { continue };
        let since = digest::since(share.created_at, c.sent_at, c.user.last_login_at);
        let rows = on_owner(&services.base(), &share.owner_hash, move |conn| fdb::files_created_since(conn, root.id, since, MAX_FILES)).await.unwrap_or_default();
        let files: Vec<String> = rows.into_iter().filter(|r| !seen.contains(&r.id)).map(|r| r.name).collect();
        if !files.is_empty() {
            out.push(ShareNews { share_id: share.id.clone(), name: root.name, files });
        }
    }
    out
}

/// The mail from one sharer to one person, when there is something new and
/// a way to send it. Whether it went.
async fn send_one(services: &AppServices, base: &str, key: &[u8], c: &Candidate, now: DateTime<Utc>) -> bool {
    let news = news(services, c).await;
    if news.is_empty() {
        return false;
    }
    // As the sharer's own mail; without a way to send it now, the next night
    // tries again (nothing is marked sent).
    let sender = match background_sender(services, &c.inviter_hash, &c.inviter_login).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(user = %c.inviter_hash, error = %e, "Files: daily mail to a person outside Rave not sent: no way to send it as the sharer");
            return false;
        }
    };
    let (subject, text) = digest::compose(&c.user.name, &c.user.email, &sender.address, base, &news, &off_link(base, key, &c.user.id));
    if let Err(e) = sender.send(services, &c.user.email, subject, text).await {
        tracing::warn!(user = %c.inviter_hash, error = %e, "Files: daily mail to a person outside Rave not sent");
        return false;
    }
    let (uid, owner, at) = (c.user.id.clone(), c.inviter_hash.clone(), now.timestamp());
    if let Err(e) = server(&services.base(), move |conn| digest::mark_sent(conn, &uid, &owner, at)).await {
        tracing::warn!(error = %e, "Files: could not note the daily mail as sent");
    }
    let total: usize = news.iter().map(|n| n.files.len()).sum();
    log_to(services, vec![c.inviter_hash.clone()], None, "external_digest", format!("{} {total}", c.user.email)).await;
    true
}

// ---------------------------------------------------------------------------
// Their switch
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestBody {
    pub on: bool,
}

/// `GET /api/external/digest`: whether they get the daily mail.
pub async fn get_digest(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(not_found()) };
    let on = server(&services.base(), move |c| digest::is_on(c, &u.id)).await?.unwrap_or(false);
    Ok(Json(serde_json::json!({ "on": on })).into_response())
}

/// `PUT /api/external/digest`: turn it on or off (noted in their sharers' logs).
pub async fn put_digest(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<DigestBody>) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(not_found()) };
    let (id, on) = (u.id.clone(), body.on);
    if server(&services.base(), move |c| digest::set_on(c, &id, on, now())).await? {
        let owners = live_inviters(&services, &u.id).await;
        log_to(&services, owners, None, if on { "external_digest_on" } else { "external_digest_off" }, u.email.clone()).await;
    }
    Ok(Json(serde_json::json!({ "on": on })).into_response())
}

fn not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::EXTERNAL_NOT_FOUND, "No such person")
}

// ---------------------------------------------------------------------------
// The link in the mail
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct OffQuery {
    #[serde(default)]
    pub u: String,
    #[serde(default)]
    pub t: String,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn page(code: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex\"><title>{t}</title>\
         <style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem;line-height:1.5;color:#222}}\
         button{{font:inherit;padding:.5rem 1rem;border-radius:.375rem;border:1px solid #888;background:#222;color:#fff;cursor:pointer}}\
         @media (prefers-color-scheme: dark){{body{{background:#111;color:#eee}}button{{background:#eee;color:#111}}}}</style></head>\
         <body><h1>{t}</h1>{body}</body></html>",
        t = escape(title)
    );
    let mut res = (code, Html(html)).into_response();
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("no-referrer"));
    h.insert("x-robots-tag", header::HeaderValue::from_static("noindex"));
    res
}

fn invalid() -> Response {
    page(StatusCode::BAD_REQUEST, "Link not valid", "<p>This link is not valid. Sign in to the page where you see the files shared with you, and turn the daily mail off in Settings there.</p>")
}

/// The account a link is for, when its token is right.
async fn off_account(services: &AppServices, q: &OffQuery) -> Option<ext::ExternalUser> {
    if q.u.is_empty() || q.u.len() > 64 {
        return None;
    }
    let key = key(services).ok()?;
    if !digest::off_token_ok(&key, &q.u, &q.t) {
        return None;
    }
    let id = q.u.clone();
    server(&services.base(), move |c| ext::by_id(c, &id)).await.ok().flatten()
}

/// `GET /api/auth/external/digest-off?u=&t=`: asks; changes nothing.
pub async fn off_page(services: AppServices, Query(q): Query<OffQuery>) -> Response {
    let Some(u) = off_account(&services, &q).await else { return invalid() };
    let id = u.id.clone();
    if server(&services.base(), move |c| digest::is_on(c, &id)).await.ok().flatten() == Some(false) {
        return page(StatusCode::OK, "Daily mail is off", &format!("<p>{} does not get the daily mail about new files.</p>", escape(&u.email)));
    }
    page(
        StatusCode::OK,
        "Stop the daily mail?",
        &format!(
            "<p>Stop the daily mail about new files shared with {}? You can turn it on again in Settings on the page where you see them.</p>\
             <form method=\"post\"><button type=\"submit\">Stop the daily mail</button></form>",
            escape(&u.email)
        ),
    )
}

/// `POST /api/auth/external/digest-off?u=&t=`: turns it off. The token is
/// the authority (it can do nothing else), so no session or CSRF header: a
/// plain form posts it.
pub async fn off_post(services: AppServices, Query(q): Query<OffQuery>) -> Response {
    let Some(u) = off_account(&services, &q).await else { return invalid() };
    let id = u.id.clone();
    match server(&services.base(), move |c| digest::set_on(c, &id, false, now())).await {
        Ok(changed) => {
            if changed {
                let owners = live_inviters(&services, &u.id).await;
                log_to(&services, owners, None, "external_digest_off", u.email.clone()).await;
            }
            page(StatusCode::OK, "Daily mail is off", &format!("<p>{} will not get the daily mail about new files any more.</p>", escape(&u.email)))
        }
        Err(_) => page(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong", "<p>Please try again later.</p>"),
    }
}

/// Their switch (session; `auth::external_scope` lists it for them).
pub(crate) fn routes() -> crate::routes::Routes {
    use axum::routing::get;
    crate::routes::Routes::new().route("/external/digest", get(get_digest).put(put_digest)).authed()
}

/// The link in the mail, without a session: rate-limited like sign-in.
pub(crate) fn public_routes(limits: &crate::routes::RateLimits) -> crate::routes::Routes {
    use axum::routing::get;
    use std::time::Duration;
    use tower_governor::GovernorLayer;
    crate::routes::Routes::new()
        .route("/auth/external/digest-off", get(off_page).post(off_post))
        .layer(GovernorLayer::new(limits.config(Duration::from_secs(12), 5)))
}
