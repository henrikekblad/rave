//! Google calendar accounts (see `crate::calendar::google`).
//!
//! - `GET  /api/calendar/google`                 accounts and their calendars
//! - `GET  /api/calendar/google/connect?hint=&tasks=&contacts=&drive=&calendar=&return=` Google's login URL (`hint`:
//!   the address to sign in as; `tasks`, `contacts`, `drive`: also ask for those scopes, `drive` alone without the
//!   calendar's; `calendar=0`: not the calendar's either, `calendar=1`: the calendar's by name, needed to turn on the
//!   calendar of a hinted account that has it off when asking for another part; `return`: where the browser goes
//!   afterwards, `settings` (default) or `files-import`). Calendar, Tasks and Contacts asked for and granted are turned
//!   on. What the hinted address already holds (its other parts' scopes, and the mail's when its mail
//!   signs in with Google) is asked for again without being turned on, and a grant that holds the mail
//!   scope replaces the mail account's copy too (one sign-in, both copies, #173).
//! - `GET  /api/calendar/google/callback`        where Google returns the browser (no session header)
//! - `PUT  /api/calendar/google/calendars`       show or hide a calendar
//! - `POST /api/calendar/google/sync`            sync now
//! - `PUT  /api/calendar/google/accounts/{id}/calendar` turn an account's calendar on or off (`{enabled, keep}`)
//!   without disconnecting it; off keeps its events in a calendar of the user's own (`keep`) or removes them
//! - `DELETE /api/calendar/google/accounts/{id}?tasks=keep|remove&contacts=keep|remove` disconnect an account (its task
//!   lists and contacts kept in Rave by default)

use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::calendar::google;
use crate::db;
use crate::error::AppError;

fn service() -> Result<&'static Arc<google::GoogleCalendar>, AppError> {
    google::global().ok_or_else(|| AppError::ServiceUnavailable("Google calendars are not set up on this server".to_string()))
}

pub async fn list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let configured = google::global().is_some();
    let accounts = db::pool::with_user_db(&pool, &session.user_hash, google::list_accounts)
        .await
        .map_err(AppError::InternalError)?;
    Ok(Json(serde_json::json!({ "configured": configured, "accounts": accounts })).into_response())
}

const NONCE_COOKIE: &str = "rav_google_oauth";

#[derive(Deserialize)]
pub struct ConnectQuery {
    hint: Option<String>,
    /// `1`: started in the Android app (see `super::oauth_bounce`).
    app: Option<String>,
    /// `1`: also ask for Google Tasks (`crate::tasks::google`).
    tasks: Option<String>,
    /// `1`: also ask for Google Contacts (`crate::contacts::google`).
    contacts: Option<String>,
    /// `1`: also ask for Google Drive, read only (`crate::files_import::drive`).
    drive: Option<String>,
    /// `0`: do not ask for the calendar (the user left Calendars unticked);
    /// `1`: ask for it by name (see [`leaves_out_calendar`]).
    calendar: Option<String>,
    /// Where to return to (`google::ReturnTo`, allow-listed): `settings`
    /// (default) or `files-import`. Anything else is refused.
    #[serde(rename = "return")]
    return_to: Option<String>,
}

/// The allow-listed return target of a connect (none: Settings).
pub(crate) fn return_target(v: Option<&str>) -> Result<google::ReturnTo, AppError> {
    match v {
        None | Some("") => Ok(google::ReturnTo::Settings),
        Some(t) => google::ReturnTo::parse(t).ok_or_else(|| AppError::BadRequest("Invalid return".to_string())),
    }
}

/// Whether a connect leaves the calendar out: when it was left unticked
/// (`calendar=0`), and, unless it is asked for by name (`calendar=1`), when
/// the connect is for another part (Tasks, Contacts, Drive) of a hinted
/// account whose calendar is off or was never granted. The callback turns on
/// what was asked for (`turn_on_asked`): a calendar the user turned off must
/// not come back on, and resync, because Tasks or Contacts needed a scope.
pub(crate) fn leaves_out_calendar(conn: &rusqlite::Connection, calendar: Option<&str>, hint: Option<&str>, others: bool) -> Result<bool, String> {
    use rusqlite::OptionalExtension;
    match calendar {
        Some("0" | "false") => return Ok(true),
        Some("1" | "true") => return Ok(false),
        _ => {}
    }
    let Some(hint) = hint.map(str::trim).filter(|h| others && !h.is_empty()) else { return Ok(false) };
    let account: Option<(bool, Option<String>)> = conn
        .query_row("SELECT calendar, scopes FROM google_accounts WHERE lower(email) = lower(?1)", [hint], |r| Ok((r.get::<_, i64>(0)? != 0, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(account.is_some_and(|(on, scopes)| !on || !google::has_calendar_scope(scopes.as_deref())))
}

/// What a hinted address already holds, asked for again when it signs in
/// again (nothing is turned on): the scopes of its Google parts, and whether
/// its mail is signed in with Google too (one grant serves both).
pub(crate) fn held_by(conn: &rusqlite::Connection, hint: Option<&str>) -> Result<(google::Features, bool), String> {
    use rusqlite::OptionalExtension;
    let Some(hint) = hint.map(str::trim).filter(|h| h.contains('@')) else { return Ok((google::Features::default(), false)) };
    let scopes: Option<Option<String>> = conn
        .query_row("SELECT scopes FROM google_accounts WHERE lower(email) = lower(?1)", [hint], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let mail: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM fetch_accounts WHERE auth = 'google' AND lower(username) = lower(?1))", [hint], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok((scopes.map(|s| google::Features::held(s.as_deref())).unwrap_or_default(), mail))
}

pub async fn connect(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(config): Extension<Arc<crate::config::AppConfig>>,
    crate::routes::SecureCookies(secure): crate::routes::SecureCookies,
    Query(q): Query<ConnectQuery>,
) -> Result<Response, AppError> {
    let nonce = crate::auth::session::SessionStore::generate_token();
    // PKCE (S256): the verifier stays in the HttpOnly cookie, next to the nonce.
    let (verifier, challenge) = crate::fetch::oauth::pkce_pair();
    let yes = |v: &Option<String>| matches!(v.as_deref(), Some("1" | "true"));
    let (app, tasks, contacts, drive) = (yes(&q.app), yes(&q.tasks), yes(&q.contacts), yes(&q.drive));
    let (calendar, hint) = (q.calendar.clone(), q.hint.clone());
    let others = tasks || contacts || drive;
    let (no_calendar, (held, mail)) = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        Ok((leaves_out_calendar(c, calendar.as_deref(), hint.as_deref(), others)?, held_by(c, hint.as_deref())?))
    })
    .await
    .map_err(AppError::InternalError)?;
    if no_calendar && !tasks && !contacts && !drive {
        return Err(AppError::BadRequest("Nothing to connect".to_string()));
    }
    let to = return_target(q.return_to.as_deref())?;
    let svc = service()?;
    let flow = google::Flow { app, to };
    let url = svc.auth_url_with(&session.user_hash, &nonce, &challenge, q.hint.as_deref(), flow, google::Extra { tasks, contacts, drive, no_calendar, held, mail });
    // Lax, so it comes back with Google's top-level redirect to the callback.
    let secure = if secure { " Secure;" } else { "" };
    let base = config.base_path.clone().unwrap_or_default();
    let cookie = format!(
        "{NONCE_COOKIE}={}; HttpOnly;{secure} SameSite=Lax; Path={base}/api/calendar/google; Max-Age={}",
        crate::fetch::oauth::cookie_value(&nonce, &verifier),
        crate::calendar::google::STATE_TTL_SECS
    );
    let mut res = Json(serde_json::json!({ "url": url })).into_response();
    if let Ok(v) = axum::http::HeaderValue::from_str(&cookie) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(res)
}

fn nonce_cookie(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| kv.trim().strip_prefix(&format!("{NONCE_COOKIE}=")).map(str::to_string))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    /// `1`: the app reloaded this callback in its WebView after a bounce;
    /// never bounced again (see `super::oauth_bounce`).
    from_app: Option<String>,
}

/// Where the callback sends the browser: Settings → Accounts, or Files with
/// its import dialog (`to`), the outcome in the query (`google=<status>`,
/// and when connected `account=<address>&connected=<features>`; Files also
/// gets `google_for=files-import`). Never a URL from the request.
pub(crate) fn return_location(base: &str, to: google::ReturnTo, status: &str, connected: Option<&google::Connected>) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("google", status);
    if let Some(c) = connected {
        q.append_pair("account", &c.email).append_pair("connected", &c.features.names());
    }
    let hash = match to {
        google::ReturnTo::Settings => "#/settings/accounts",
        google::ReturnTo::FilesImport => {
            q.append_pair("google_for", to.as_str());
            "#/files"
        }
    };
    format!("{base}/mail?{}{hash}", q.finish())
}

/// The callback's outcome: `connected`, or `no_drive` when a connect for
/// Drive (from Files) came back without the Drive scope (the user unticked
/// it on Google's page).
pub(crate) fn connected_status(to: google::ReturnTo, asked: google::Features, c: &google::Connected) -> &'static str {
    if to == google::ReturnTo::FilesImport && asked.drive && !c.granted.drive { "no_drive" } else { "connected" }
}

/// Google sends the browser here after login. The user comes from the signed
/// `state` (this request carries no session header); the page then returns
/// to where the connect was started (`google::ReturnTo`: Settings → Accounts
/// → Connected accounts, or Files → Import) with the outcome in the query.
pub async fn callback(
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(config): Extension<Arc<crate::config::AppConfig>>,
    Extension(fetch): Extension<Option<Arc<crate::fetch::FetchService>>>,
    crate::routes::SecureCookies(secure): crate::routes::SecureCookies,
    Query(q): Query<CallbackQuery>,
    headers: axum::http::HeaderMap,
) -> Response {
    // The same redirect URI serves "Sign in with Google" in Other accounts.
    if q.state.as_deref().is_some_and(|s| s.starts_with(crate::fetch::oauth::STATE_PREFIX)) {
        let q = crate::routes::fetch_accounts::OAuthCallback { code: q.code, state: q.state, error: q.error, from_app: q.from_app };
        return crate::routes::fetch_accounts::oauth_finish(fetch, &config, q, &headers, secure).await;
    }
    let base = config.base_path.clone().unwrap_or_default();
    let secure = if secure { " Secure;" } else { "" };
    // The nonce and PKCE verifier are single-use: the cookie goes on the way back.
    let clear = format!("{NONCE_COOKIE}=; HttpOnly;{secure} SameSite=Lax; Path={base}/api/calendar/google; Max-Age=0");
    let back = |to: google::ReturnTo, status: &str, connected: Option<&google::Connected>| {
        (
            axum::http::StatusCode::SEE_OTHER,
            [(header::LOCATION, return_location(&base, to, status, connected)), (header::SET_COOKIE, clear.clone())],
        )
            .into_response()
    };
    let Ok(svc) = service() else { return back(google::ReturnTo::Settings, "unavailable", None) };
    let cookie = nonce_cookie(&headers);
    // Where it was started (a state that does not open: Settings).
    let opened = q.state.as_deref().and_then(|s| svc.open_state(s));
    let to = opened.as_ref().map(|st| st.to).unwrap_or_default();
    // Started in the app and back in its Custom Tab (no cookie of this
    // sign-in here): hand it to the app, which loads it in its WebView.
    // Never when the app already reloaded it (`from_app=1`): no loop.
    if let Some(state) = q.state.as_deref()
        && !super::oauth_bounce::is_from_app(q.from_app.as_deref())
        && svc.verify_state(state, cookie.as_deref()).is_none()
        && opened.as_ref().is_some_and(|st| st.app)
    {
        return crate::routes::oauth_bounce::bounce(svc.redirect_uri(), q.code.as_deref(), q.error.as_deref(), state);
    }
    if q.error.is_some() {
        return back(to, "cancelled", None);
    }
    let (Some(code), Some(state)) = (q.code, q.state) else { return back(to, "failed", None) };
    let Some((st, verifier)) = svc.verify_state(&state, cookie.as_deref()) else { return back(to, "expired", None) };
    match svc.connect(&pool, &st.user_hash, &code, &verifier, st.asked).await {
        Ok(c) => {
            tracing::info!(account = %c.email, connected = %c.features.names(), "Google account connected");
            // The grant serves the address's mail too: its copy takes the new token.
            if let (Some(grant), Some(fetch)) = (&c.grant, &fetch)
                && let Err(e) = fetch.google_signed_in(&st.user_hash, &c.email, grant).await
            {
                tracing::warn!(error = %e, "Accounts: keeping a new Google sign-in for the mail failed");
            }
            let svc = Arc::clone(svc);
            let user_hash = st.user_hash.clone();
            let (email, asked, granted) = (c.email.clone(), st.asked, c.granted);
            tokio::spawn(async move {
                turn_on_asked(&svc, &pool, &user_hash, &email, asked, granted).await;
                if let Err(e) = svc.sync_user(&pool, &user_hash).await {
                    tracing::warn!(error = %e, "First Google calendar sync failed");
                }
            });
            back(st.to, connected_status(st.to, st.asked, &c), Some(&c))
        }
        Err(e) => {
            tracing::warn!(error = %e, "Connecting Google account failed");
            back(st.to, "failed", None)
        }
    }
}

/// The parts a connect asked for and Google granted, of those with a switch
/// (Calendar, Tasks, Contacts): turned on, as when the user switches them on,
/// so choosing them on the connect screen is enough. One already on stays on.
/// A failure is logged; the switch on the account's card is still there.
pub(crate) async fn turn_on_asked(
    svc: &google::GoogleCalendar,
    pool: &db::pool::DbPoolManager,
    user_hash: &str,
    email: &str,
    asked: google::Features,
    granted: google::Features,
) {
    let (calendar, tasks, contacts) = (asked.calendar && granted.calendar, asked.tasks && granted.tasks, asked.contacts && granted.contacts);
    if !calendar && !tasks && !contacts {
        return;
    }
    let email = email.to_string();
    let id = db::pool::with_user_db(pool, user_hash, move |c| {
        use rusqlite::OptionalExtension;
        c.query_row("SELECT id FROM google_accounts WHERE email = ?1", [&email], |r| r.get::<_, i64>(0)).optional().map_err(|e| e.to_string())
    })
    .await;
    let Ok(Some(id)) = id else { return };
    // Turned off earlier (V157): on again; the caller's sync follows.
    if calendar && let Err(e) = db::pool::with_user_db(pool, user_hash, move |c| google::keep::turn_on(c, id)).await {
        tracing::warn!(error = %e, "Turning on the Google calendar chosen when connecting failed");
    }
    if contacts && let Err(e) = crate::contacts::google::GoogleContacts::new(svc).set_enabled(pool, user_hash, id, true, true).await {
        tracing::warn!(error = ?e, "Turning on Google Contacts chosen when connecting failed");
    }
    if tasks && let Err(e) = crate::tasks::google::GoogleTasks::new(svc).set_enabled(pool, user_hash, id, true, true).await {
        tracing::warn!(error = ?e, "Turning on Google Tasks chosen when connecting failed");
    }
}

#[derive(Deserialize)]
pub struct SelectBody {
    account_id: i64,
    calendar_id: String,
    selected: bool,
}

pub async fn select(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(b): Json<SelectBody>,
) -> Result<Response, AppError> {
    db::pool::with_user_db(&pool, &session.user_hash, move |conn| google::set_selected(conn, b.account_id, &b.calendar_id, b.selected))
        .await
        .map_err(AppError::InternalError)?;
    if b.selected {
        let svc = service()?;
        svc.sync_user(&pool, &session.user_hash).await.map_err(AppError::ServiceUnavailable)?;
    }
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

pub async fn sync_now(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    service()?.sync_user(&pool, &session.user_hash).await.map_err(AppError::ServiceUnavailable)?;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

#[derive(Deserialize)]
pub struct DisconnectQuery {
    /// "keep" (default): its task lists stay in Rave as lists of its own;
    /// "remove": forgotten in Rave (they stay at Google).
    tasks: Option<String>,
    /// The same for its contacts.
    contacts: Option<String>,
}

/// `keep` (or nothing): true; `remove`: false.
pub(crate) fn keep_choice(v: Option<&str>, what: &str) -> Result<bool, AppError> {
    match v {
        None | Some("keep") => Ok(true),
        Some("remove") => Ok(false),
        Some(_) => Err(AppError::BadRequest(format!("Invalid {what}"))),
    }
}

pub async fn disconnect(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    Query(q): Query<DisconnectQuery>,
) -> Result<Response, AppError> {
    let keep = google::Keep { tasks: keep_choice(q.tasks.as_deref(), "tasks")?, contacts: keep_choice(q.contacts.as_deref(), "contacts")? };
    service()?.disconnect_keeping(&pool, &session.user_hash, id, 0, keep).await.map_err(AppError::InternalError)?;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

#[derive(Deserialize)]
pub struct CalendarSwitchBody {
    enabled: bool,
    /// Turning off: keep its events in a calendar of the user's own (default)
    /// or remove them from Rave.
    #[serde(default = "keep_default")]
    keep: bool,
}

fn keep_default() -> bool {
    true
}

/// Turn an account's calendar on or off (`google::GoogleCalendar::set_calendar`).
/// `needs_scope`: on, but Google has not granted the calendar yet; `kept_in`:
/// the calendar its events were kept in.
pub async fn set_calendar(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    Json(b): Json<CalendarSwitchBody>,
) -> Result<Response, AppError> {
    // Keeping the events at the calendar limit: refused with the limit's code.
    let done = service()?.set_calendar(&pool, &session.user_hash, id, b.enabled, b.keep).await.map_err(crate::calendar::errors::calendars_error)?;
    let done = done.ok_or_else(|| AppError::NotFound("No such Google account".to_string()))?;
    Ok(Json(done).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF; Google's
/// redirect back without either.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post, put, delete};

    // Google returns the browser here after login; the user comes from the signed state.
    let google_return = Routes::new().route("/calendar/google/callback", get(callback)).demo_hidden();

    Routes::new()
        .route("/calendar/google", get(list))
        .demo_hidden()
        .route("/calendar/google/connect", get(connect))
        .demo_hidden()
        .route("/calendar/google/calendars", put(select))
        .demo_hidden()
        .route("/calendar/google/sync", post(sync_now))
        .demo_hidden()
        .route("/calendar/google/accounts/{id}", delete(disconnect))
        .demo_hidden()
        .route("/calendar/google/accounts/{id}/calendar", put(set_calendar))
        .demo_hidden()
        .authed()
        .merge(google_return)
}

#[cfg(test)]
mod tests {
    use super::*;
    use google::{Connected, Features, ReturnTo};

    #[test]
    fn a_connect_for_another_part_leaves_out_a_calendar_that_is_off() {
        let conn = db::pool::open_test_db();
        conn.execute_batch(&format!(
            "INSERT INTO google_accounts (id, email, refresh_token_enc, calendar) VALUES (1, 'off@example.com', x'00', 0), (2, 'on@example.com', x'00', 1);
             INSERT INTO google_accounts (id, email, refresh_token_enc, calendar, scopes) VALUES (3, 'never@example.com', x'00', 1, 'openid email {}');",
            google::TASKS_SCOPE
        ))
        .unwrap();
        let out = |calendar: Option<&str>, hint: Option<&str>, others: bool| leaves_out_calendar(&conn, calendar, hint, others).unwrap();
        // Tasks or Contacts for an account with its calendar off, or never granted: left out.
        assert!(out(None, Some("off@example.com"), true));
        assert!(out(None, Some("OFF@Example.com"), true), "the address in any case");
        assert!(out(None, Some("never@example.com"), true));
        // Asked for by name (the calendar's own switch): asked for.
        assert!(!out(Some("1"), Some("off@example.com"), true));
        assert!(!out(Some("true"), Some("never@example.com"), true));
        // On: asked for, as before; unticked: left out, as before.
        assert!(!out(None, Some("on@example.com"), true));
        assert!(out(Some("0"), Some("on@example.com"), true));
        // A plain connect is the calendar's own: asked for.
        assert!(!out(None, Some("off@example.com"), false));
        // A new account, or none hinted: asked for.
        assert!(!out(None, Some("new@example.com"), true));
        assert!(!out(None, None, true));
    }

    #[test]
    fn signing_in_again_asks_for_what_the_address_holds_and_its_mail() {
        let conn = db::pool::open_test_db();
        conn.execute_batch(&format!(
            "INSERT INTO google_accounts (email, refresh_token_enc, scopes) VALUES ('alice@example.com', x'00', 'openid {} {}');
             INSERT INTO fetch_accounts (name, host, username, auth, password_enc, created_at, updated_at) VALUES ('Gmail', 'imap.gmail.com', 'alice@example.com', 'google', x'00', 1, 1);
             INSERT INTO fetch_accounts (name, host, username, auth, password_enc, created_at, updated_at) VALUES ('Work', 'imap.example.com', 'bob@example.com', 'password', x'00', 1, 1);",
            google::TASKS_SCOPE,
            google::DRIVE_SCOPE
        ))
        .unwrap();
        let (held, mail) = held_by(&conn, Some("ALICE@example.com")).unwrap();
        assert_eq!(held, Features { tasks: true, drive: true, ..Default::default() });
        assert!(mail, "its mail signs in with Google: the mail scope too");
        assert_eq!(held_by(&conn, Some("bob@example.com")).unwrap(), (Features::default(), false), "a password account");
        assert_eq!(held_by(&conn, None).unwrap(), (Features::default(), false));
    }

    #[test]
    fn a_connect_returns_only_to_an_allow_listed_target() {
        assert_eq!(return_target(None).unwrap(), ReturnTo::Settings);
        assert_eq!(return_target(Some("")).unwrap(), ReturnTo::Settings);
        assert_eq!(return_target(Some("settings")).unwrap(), ReturnTo::Settings);
        assert_eq!(return_target(Some("files-import")).unwrap(), ReturnTo::FilesImport);
        for bad in ["https://evil.example/", "//evil.example", "/mail#/files", "files", "Files-Import", "files-import "] {
            assert!(matches!(return_target(Some(bad)), Err(AppError::BadRequest(_))), "{bad}");
        }
    }

    #[test]
    fn the_callback_goes_back_where_the_connect_started_with_what_it_turned_on() {
        let c = Connected {
            email: "anna+x@example.com".into(),
            features: Features { drive: true, ..Default::default() },
            granted: Features { calendar: true, drive: true, ..Default::default() },
            grant: None,
        };
        assert_eq!(
            return_location("/rave", ReturnTo::FilesImport, "connected", Some(&c)),
            "/rave/mail?google=connected&account=anna%2Bx%40example.com&connected=drive&google_for=files-import#/files"
        );
        assert_eq!(return_location("", ReturnTo::FilesImport, "cancelled", None), "/mail?google=cancelled&google_for=files-import#/files");
        // Settings as before, with what was connected.
        let c = Connected { features: Features { calendar: true, contacts: true, ..Default::default() }, ..c };
        assert_eq!(
            return_location("", ReturnTo::Settings, "connected", Some(&c)),
            "/mail?google=connected&account=anna%2Bx%40example.com&connected=calendar%2Ccontacts#/settings/accounts"
        );
        assert_eq!(return_location("", ReturnTo::Settings, "expired", None), "/mail?google=expired#/settings/accounts");
    }

    #[test]
    fn a_drive_connect_without_the_drive_grant_says_so() {
        let asked = Features { drive: true, ..Default::default() };
        let granted = Features { calendar: true, ..Default::default() };
        let c = Connected { email: "a@example.com".into(), features: Features::connected(asked, granted, Some(granted)), granted, grant: None };
        assert_eq!(connected_status(ReturnTo::FilesImport, asked, &c), "no_drive");
        let c = Connected { granted: Features { drive: true, ..granted }, ..c };
        assert_eq!(connected_status(ReturnTo::FilesImport, asked, &c), "connected");
        // From Settings (no Drive asked): connected.
        let cal = Features { calendar: true, ..Default::default() };
        let c = Connected { granted: cal, features: cal, ..c };
        assert_eq!(connected_status(ReturnTo::Settings, cal, &c), "connected");
    }
}
