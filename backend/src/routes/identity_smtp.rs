//! Settings → Identities → Send through (see `crate::smtp::identity`).
//!
//! - `PUT  /api/identities/{id}/smtp`: save how the identity sends (`mode`
//!   "default" removes the setting); the login is tried first
//! - `POST /api/identities/smtp/test`: log in (SMTP AUTH) with a form's
//!   settings, optionally sending a test message to the user's own address
//!
//! `GET /api/identities` lists each identity's `smtp` (never a password).

use std::sync::Arc;

use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;
use crate::smtp::client::SmtpClient;
use crate::smtp::identity::{self, codes, Input, Settings, View};

type Fetch = Extension<Option<Arc<crate::fetch::FetchService>>>;

fn enabled(config: &AppConfig) -> Result<(), AppError> {
    if config.identity_smtp_enabled {
        Ok(())
    } else {
        Err(AppError::NotFound("Sending through other servers is turned off".into()).with_code(codes::DISABLED))
    }
}

/// The identity's stored settings, and its address.
async fn load(
    dbm: &db::pool::DbPoolManager,
    user: &str,
    id: i64,
) -> Result<(String, Option<Settings>), AppError> {
    let found = db::pool::with_user_db(dbm, user, move |c| {
        let identity = db::identities::get_identity(c, id)?;
        Ok(identity.map(|i| (i.email, i.shared_mailbox_id, identity::get(c, id))))
    })
    .await
    .map_err(AppError::InternalError)?
    .ok_or_else(|| AppError::NotFound("Identity not found".into()))?;
    let (email, shared, settings) = found;
    // A shared mailbox's address is only sent through its own account
    // (`shared_mailbox::send_credentials`): no route of the member's own,
    // and no test message as it.
    if shared.is_some() {
        return Err(AppError::BadRequest("A shared mailbox's address goes with the membership".into())
            .with_code(crate::error::codes::IDENTITY_SHARED_MAILBOX));
    }
    settings.map(|s| (email, s)).map_err(|e| AppError::InternalError(e.to_string()))
}

/// The connected account a form sends through (account mode), if the user has it.
async fn account_for(
    fetch: Option<&crate::fetch::FetchService>,
    user: &str,
    input: &Input,
) -> Result<Option<crate::db::fetch_accounts::FetchAccount>, AppError> {
    if input.mode != "account" {
        return Ok(None);
    }
    let missing = || AppError::BadRequest("no such account".into()).with_code(codes::ACCOUNT_MISSING);
    let (fetch, id) = (fetch.ok_or_else(missing)?, input.account_id.ok_or_else(missing)?);
    fetch.load(user, id).await.map(Some).map_err(|_| missing())
}

/// Log in with the settings; with `send_to`, also send a short test message.
async fn try_settings(
    s: &Settings,
    from: &str,
    send_to: Option<&str>,
    session: &SessionState,
    config: &AppConfig,
    fetch: Option<&crate::fetch::FetchService>,
    smtp: &Arc<dyn SmtpClient>,
) -> Result<(), AppError> {
    let mut creds = identity::credentials_from(s, &session.user_hash, fetch).await?;
    // A JMAP account's server: its client checks the URLs it is given.
    if !s.is_jmap() {
        let addrs = identity::check_server(&s.host, s.port, config.fetch_allow_private_hosts).await?;
        identity::pin(&mut creds, addrs.as_deref())?;
    }
    let through = if s.is_jmap() { format!("{} (JMAP)", s.host) } else { format!("{}:{}", s.host, s.port) };
    match send_to {
        None => smtp.test_login(&creds).await.map_err(crate::send::send_error),
        Some(to) => {
            let message = crate::smtp::types::SendableMessage {
                from: from.to_string(),
                to: vec![to.to_string()],
                cc: vec![],
                bcc: vec![],
                subject: "Rave: test message".into(),
                text_body: format!("This message was sent as {from} through {through}."),
                html_body: None,
                in_reply_to: None,
                reply_to: None,
                references: None,
                attachments: vec![],
                auto_submitted: true,
                filter_forward: false,
                pgp: None,
                calendar: None,
            };
            smtp.send_message(&creds, &message).await.map(|_| ()).map_err(crate::send::send_error)
        }
    }
}

/// `PUT /api/identities/{id}/smtp`
pub async fn save(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(dbm): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(smtp): Extension<Arc<dyn SmtpClient>>,
    Extension(fetch): Fetch,
    Path(id): Path<i64>,
    Json(input): Json<Input>,
) -> Result<Response, AppError> {
    enabled(&config)?;
    let (email, old) = load(&dbm, &session.user_hash, id).await?;
    let account = account_for(fetch.as_deref(), &session.user_hash, &input).await?;
    let settings = identity::settings_from(&input, old.as_ref(), account.as_ref(), &session.user_hash, id)?;
    if let Some(s) = &settings {
        // A changed login is tried before it is saved.
        let same = old.as_ref().is_some_and(|o| o.host == s.host && o.port == s.port && o.security == s.security
            && o.username == s.username && o.password_enc == s.password_enc && o.account_id == s.account_id);
        if !same {
            try_settings(s, &email, None, &session, &config, fetch.as_deref(), &smtp).await?;
        }
    }
    let saved = settings.clone();
    db::pool::with_user_db(&dbm, &session.user_hash, move |c| identity::set(c, id, saved.as_ref()))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(serde_json::json!({ "smtp": settings.as_ref().map(View::from) })).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TestInput {
    #[serde(flatten)]
    pub settings: Input,
    /// The identity (for its address and its stored password).
    pub identity_id: i64,
    /// Also send a test message to the user's own address.
    #[serde(default)]
    pub send: bool,
}

/// `POST /api/identities/smtp/test`
pub async fn test(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(dbm): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(smtp): Extension<Arc<dyn SmtpClient>>,
    Extension(fetch): Fetch,
    Json(input): Json<TestInput>,
) -> Result<Response, AppError> {
    enabled(&config)?;
    let (email, old) = load(&dbm, &session.user_hash, input.identity_id).await?;
    let account = account_for(fetch.as_deref(), &session.user_hash, &input.settings).await?;
    let Some(s) = identity::settings_from(&input.settings, old.as_ref(), account.as_ref(), &session.user_hash, input.identity_id)? else {
        return Err(AppError::BadRequest("Nothing to test".into()).with_code(codes::INVALID).with_detail("mode"));
    };
    // To the address being tested: the sign-in name is not always a mailbox
    // address (a bare login is shown as "anna@imap-host").
    let to = input.send.then_some(email.as_str());
    try_settings(&s, &email, to, &session, &config, fetch.as_deref(), &smtp).await?;
    Ok(Json(serde_json::json!({ "ok": true, "sent_to": to })).into_response())
}

/// The identities as JSON with each one's `smtp` (null: the default server).
pub fn with_smtp(identities: Vec<db::identities::Identity>, smtp: &std::collections::HashMap<i64, Settings>) -> Vec<serde_json::Value> {
    identities
        .into_iter()
        .map(|i| {
            let view = smtp.get(&i.id).map(View::from);
            let mut v = serde_json::to_value(&i).unwrap_or_default();
            v["smtp"] = serde_json::to_value(view).unwrap_or_default();
            v
        })
        .collect()
}

/// The identities' routes' side of the server (rave-identities, installed
/// by `hosts::install_all`): the outgoing servers here, the inbox's
/// classification by account (`fetch::source`) and its backfill.
pub(crate) struct IdentitiesHost;

impl rave_identities::host::IdentitiesHost for IdentitiesHost {
    fn with_smtp(&self, conn: &rusqlite::Connection, identities: Vec<db::identities::Identity>) -> db::DbResult<Vec<serde_json::Value>> {
        Ok(with_smtp(identities, &crate::smtp::identity::all(conn)?))
    }

    fn has_route(&self, conn: &rusqlite::Connection, identity_id: i64) -> db::DbResult<bool> {
        Ok(crate::smtp::identity::get(conn, identity_id)?.is_some())
    }

    fn copy_route(&self, conn: &rusqlite::Connection, from: i64, to: i64) -> db::DbResult<()> {
        let Some(settings) = crate::smtp::identity::get(conn, from)? else { return Ok(()) };
        crate::smtp::identity::set(conn, to, Some(&crate::smtp::identity::Settings { identity_id: to, ..settings }))
    }

    fn identity_account(&self, conn: &rusqlite::Connection, identity_id: i64) -> db::DbResult<Option<String>> {
        crate::fetch::source::identity_account(conn, identity_id)
    }

    fn reclassify(&self, conn: &rusqlite::Connection, accounts: &[&str]) -> db::DbResult<usize> {
        crate::fetch::source::reclassify(conn, accounts)
    }

    fn restart_source_backfill(&self, user_hash: &str) {
        crate::realtime::sync::restart_source_backfill(user_hash);
    }
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{post, put};

    Routes::new()
        .route(
            "/identities/smtp/test",
            post(test),
        )
        .demo_hidden()
        .route("/identities/{id}/smtp", put(save))
        .authed()
}
