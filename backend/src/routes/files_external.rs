//! People outside Rave (`crate::files::external`, docs/files.md "People
//! outside Rave"): the routes.
//!
//! - The inviter's side, under `/api/files` (session, CSRF, Files guard):
//!   share an item with someone by name and address
//!   (`POST /files/{id}/external-shares`), list the people one invited with
//!   what they can see and what they did (`GET /files/external-people`),
//!   turn one off or on, send the link again (also for a forgotten
//!   password), remove them; and pick which of one's tags the recipient of a
//!   share may set (`PUT /files/shares/{share}/tags`).
//! - The recipient's side of a share (any recipient; only these and *Shared
//!   with me* for a person outside Rave, `auth::external_scope`): the
//!   share's tags and marks (`GET .../marks`), setting an allowed tag
//!   (`PUT/DELETE .../tags/{tag}`), what is new since the last visit
//!   (`GET .../new`) and marking files seen (`POST .../seen`).
//! - Their own account: `GET /external/me`, `POST /external/password`.
//! - Without a session (rate-limited, CSRF): sign-in
//!   (`POST /auth/external/login`), an onboarding link's state
//!   (`POST /auth/external/invitation`) and choosing the password from it
//!   (`POST /auth/external/onboard`). The token goes in the body, never the
//!   path, so it is in no access log.
//! - Administrators: every account, disable, enable, delete
//!   (`/admin/external-users`).
//!
//! Sign-in never meets the mail server: `/auth/login` (mailboxes) never looks
//! at these accounts, and `/auth/external/login` refuses any address that is
//! a mailbox user of this server. A browser holds mailbox accounts or one
//! external account, never both.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use super::files::parse_id;
use super::oidc::{session_sender, SenderError, SessionSender};
use crate::auth::external_scope::ExternalListener;
use crate::auth::session::SessionState;
use crate::db::{DbContext, DbError};
use crate::error::{AppError, codes};
use crate::files::db::{self as fdb, FileRow};
use crate::files::external::{self as ext, ExternalUser, Inviter, Invited, Refusal};
use crate::files::now;
use crate::files::password_checks::Checks;
use crate::files::ops::{run, status};
use crate::files::share_views::{on_owner, owner_as_seen, server, share_entry, share_root, shared_entry, SharedEntry};
use crate::files::sharing::{self as sh, Created, Share};

fn db_err(e: String) -> AppError {
    AppError::InternalError(e)
}

fn off() -> AppError {
    status(StatusCode::NOT_FOUND, codes::EXTERNAL_DISABLED, "Sharing with people outside Rave is off on this server")
}

fn not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::EXTERNAL_NOT_FOUND, "No such person")
}

fn share_not_found() -> AppError {
    status(StatusCode::NOT_FOUND, crate::routes::files_share::codes::SHARE_NOT_FOUND, "No such share")
}

/// The address their page is reached at, for links in mails: their own
/// listener's (FILES_EXTERNAL_URL) when set, else the configured public
/// origin (WEBAUTHN_RP_ORIGIN and BASE_PATH). Never the request's `Origin`
/// header: whoever shares sends it, and a link pointing at a host of their
/// choosing would hand them the one-time token of a person someone else
/// shares with too (as SSO invitations, which need WEBAUTHN_RP_ORIGIN).
pub(crate) fn public_base(services: &AppServices) -> Option<String> {
    services.config.files_external_url().or_else(|| super::oidc::public_url(&services.config))
}

/// Whether `email` is a mailbox here (any spelling a login has had, a login
/// the user directory lists, or a shared mailbox): never an external account.
async fn mailbox_address(services: &AppServices, email: &str) -> Result<bool, String> {
    let e = email.to_string();
    if server_db(services, move |c| ext::is_known_login(c, &e)).await? {
        return Ok(true);
    }
    if services.config.user_directory_command.is_some() {
        if crate::users::listing::listed_login(&services.config, email).await?.is_some() {
            return Ok(true);
        }
        if super::auth::is_shared_mailbox(services, email).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn server_db<T: Send + 'static>(services: &AppServices, f: impl FnOnce(&rusqlite::Connection) -> Result<T, DbError> + Send + 'static) -> Result<T, DbError> {
    crate::db::server::with_server_db(&services.server_db, f).await
}

/// One line in each of the inviters' sharing logs (`file_share_log`).
pub(crate) async fn log_to(services: &AppServices, owners: Vec<String>, share_id: Option<String>, event: &'static str, detail: String) {
    let now = now();
    let _ = server_db(services, move |c| {
        for o in &owners {
            sh::log(c, o, None, share_id.as_deref(), event, Some(&detail), now);
        }
        Ok(())
    })
    .await;
}

// ---------------------------------------------------------------------------
// Mail
// ---------------------------------------------------------------------------

/// Why a mail to a person outside Rave did not go out, as the inviter is
/// told: [`codes::EXTERNAL_NO_SENDER`] (nothing to send through) or
/// [`codes::EXTERNAL_MAIL_FAILED`] with the reason in `detail`.
#[derive(Debug, Serialize, PartialEq)]
pub struct MailError {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl From<&SenderError> for MailError {
    fn from(e: &SenderError) -> Self {
        match e {
            SenderError::NoSender => MailError { code: codes::EXTERNAL_NO_SENDER, detail: None },
            SenderError::Failed(reason) => MailError { code: codes::EXTERNAL_MAIL_FAILED, detail: Some(reason.chars().take(300).collect()) },
        }
    }
}

/// A new onboarding link for the account (the old one stops working), sent
/// by mail to the person only: the token is never shown to the inviter, who
/// could otherwise choose the password of someone others share with too. The
/// mail goes out as the inviter's own mail would (`oidc::session_sender`).
async fn send_invitation(services: &AppServices, session: &SessionState, base: &str, user: &ExternalUser, what: Option<&str>) -> Result<(), SenderError> {
    // Who it is from first: no new link (the old one stops working) when
    // nothing can carry it.
    let sender = session_sender(services, session).await?;
    let token = sh::new_token();
    let expires = now() + ext::INVITE_TTL_SECS;
    let (id, hash) = (user.id.clone(), sh::token_sha256(&token));
    if !server_db(services, move |c| ext::set_invite(c, &id, &hash, expires)).await.map_err(|e| SenderError::Failed(e.to_string()))? {
        return Err(SenderError::Failed("the account is disabled".into()));
    }
    let from = &sender.address;
    let until = chrono::DateTime::from_timestamp(expires, 0).unwrap_or_default().format("%Y-%m-%d %H:%M UTC");
    let shared = what.map(|w| format!("{from} has shared \"{w}\" with you in Rave.\n")).unwrap_or_else(|| format!("{from} has invited you to see files in Rave.\n"));
    let text = format!(
        "Hello {name},\n\n{shared}\nOpen this link to choose your password:\n\n{base}/guest#invite={token}\n\n\
         The link works once, until {until}. After that, sign in at {base}/guest with {email} and your password.\n\
         If you were not expecting this, you can ignore this email.\n",
        name = user.name,
        email = user.email,
    );
    sender.send(services, &user.email, format!("{from} shared files with you"), text).await?;
    remember_sender(services, session, &sender).await;
    Ok(())
}

/// Keep who a mail to a person outside Rave went from, in the inviter's
/// database: that name and address is who they are to the person
/// (`ext::sharer_label`), not their login.
async fn remember_sender(services: &AppServices, session: &SessionState, sender: &SessionSender) {
    let (name, address) = (sender.name.clone(), sender.address.clone());
    if let Err(e) = crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| ext::record_sender(c, &name, &address)).await {
        tracing::warn!(error = %e, "Files: could not keep who a mail to a person outside Rave was from");
    }
}

/// A note that something more was shared (the person has a password, or a
/// live link already).
async fn send_notice(services: &AppServices, session: &SessionState, base: &str, user: &ExternalUser, what: &str, has_password: bool) -> Result<(), SenderError> {
    let sender = session_sender(services, session).await?;
    let from = &sender.address;
    let how = if has_password {
        format!("Sign in at {base}/guest with {} and your password to see it.", user.email)
    } else {
        "Use the link in the invitation email you got to choose your password, then you can see it.".to_string()
    };
    let text = format!("Hello {},\n\n{from} has shared \"{what}\" with you in Rave.\n{how}\n", user.name);
    sender.send(services, &user.email, format!("{from} shared \"{what}\" with you"), text).await?;
    remember_sender(services, session, &sender).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// The inviter's side
// ---------------------------------------------------------------------------

/// Refused for: sharing off, the demo, users whose data is bound to another
/// mail server (as `files_share::check_sharer`), people outside Rave.
async fn check_inviter(services: &AppServices, session: &SessionState) -> Result<(), AppError> {
    if !services.config.files_external_on() {
        return Err(off());
    }
    if session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Not available to people outside Rave"));
    }
    let hash = session.user_hash.clone();
    if server(&services.base(), move |c| sh::on_custom_server(c, &hash)).await? {
        return Err(status(StatusCode::FORBIDDEN, crate::routes::files_share::codes::CUSTOM_SERVER, "Sharing is only for accounts on this server's mail server"));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteBody {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Serialize)]
pub struct InviteResponse {
    pub share: crate::files::share_views::ShareEntry,
    pub person: Person,
    /// Whether the mail (invitation or note) went out.
    pub sent: bool,
    /// Why not, when it did not (the share is made regardless).
    #[serde(rename = "mailError", skip_serializing_if = "Option::is_none")]
    pub mail_error: Option<MailError>,
}

/// `POST /api/files/{id}/external-shares`: share an item read-only with a
/// person outside Rave, making their account (or reusing the one for that
/// address), and mail them the link to choose a password (or a note).
pub async fn invite(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Json(body): Json<InviteBody>,
) -> Result<Response, AppError> {
    check_inviter(&services, &session).await?;
    let id = parse_id(&id)?;
    let name = body.name.trim().to_string();
    let email = ext::normalize_email(&body.email);
    if name.is_empty() || name.chars().count() > ext::MAX_NAME || name.chars().any(char::is_control) || !ext::email_ok(&email) {
        return Err(status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_INPUT, "Give a name and an email address"));
    }
    if email.eq_ignore_ascii_case(session.email.trim()) || mailbox_address(&services, &email).await.map_err(db_err)? {
        return Err(status(StatusCode::CONFLICT, codes::EXTERNAL_IS_USER, "That address has an account on this server: share with it as a user"));
    }
    let Some(base) = public_base(&services) else {
        return Err(status(StatusCode::SERVICE_UNAVAILABLE, codes::EXTERNAL_DISABLED, "Rave's public address is not known (WEBAUTHN_RP_ORIGIN)"));
    };
    let item = run(&services.base(), &session, move |c| fdb::get_live(c, id)).await?;
    let now = now();
    let (me, my_login) = (session.user_hash.clone(), session.email.clone());
    let (e, n) = (email.clone(), name.clone());
    let invited = server(&services.base(), move |c| ext::invite(c, &e, &n, &me, &my_login, now)).await?;
    let Invited::Ok { user, new_account, new_inviter } = invited else {
        return Err(status(StatusCode::CONFLICT, codes::EXTERNAL_LIMIT, format!("At most {} people outside Rave", ext::MAX_PER_INVITER)));
    };
    if user.disabled_at.is_some() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_ACCOUNT_DISABLED, "An administrator has disabled this person"));
    }
    // Sharing again is wanting them to see it: a person this user had turned
    // off is on again.
    let (uid, me) = (user.id.clone(), session.user_hash.clone());
    let reenabled = server(&services.base(), move |c| {
        Ok(ext::inviter(c, &uid, &me)?.is_some_and(|i| i.disabled_at.is_some()) && ext::set_inviter_disabled(c, &uid, &me, None)?)
    })
    .await?;
    let share = Share {
        id: sh::new_id(),
        owner_hash: session.user_hash.clone(),
        owner_login: session.email.clone(),
        file_id: item.id,
        recipient_hash: user.user_hash(),
        recipient_login: user.email.clone(),
        created_at: now,
        last_access_at: None,
    };
    let s = share.clone();
    let made = server(&services.base(), move |c| {
        let made = sh::create_share(c, &s)?;
        if let Created::New(n) = &made {
            sh::log(c, &n.owner_hash, None, Some(&n.id), "share_created", Some(&format!("file={} to={} external", n.file_id, n.recipient_login)), now);
        }
        Ok(made)
    })
    .await?;
    let (share, fresh) = match made {
        Created::New(s) => (s, true),
        Created::Exists(s) => (s, false),
        Created::Limit => return Err(status(StatusCode::CONFLICT, crate::routes::files_share::codes::SHARE_LIMIT, format!("At most {} shares", sh::MAX_SHARES_PER_USER))),
    };
    if new_inviter {
        log_to(&services, vec![session.user_hash.clone()], Some(share.id.clone()), "external_invited", format!("{} new_account={new_account}", user.email)).await;
    }
    if reenabled {
        log_to(&services, vec![session.user_hash.clone()], None, "external_enabled", user.email.clone()).await;
    }
    let has_password = user.password_hash.is_some();
    let sent = if !has_password && !user.invite_pending(now) {
        send_invitation(&services, &session, &base, &user, Some(&item.name)).await
    } else if fresh || new_inviter {
        send_notice(&services, &session, &base, &user, &item.name, has_password).await
    } else {
        Ok(())
    };
    let mail_error = match sent {
        Ok(()) => None,
        Err(e) => {
            tracing::warn!(error = %e, "Files: could not mail a person outside Rave");
            Some(MailError::from(&e))
        }
    };
    tracing::info!(share = %share.id, new_account, "Files: shared with a person outside Rave");
    let person = people_of(&services, &session).await?.into_iter().find(|p| p.id == user.id).ok_or_else(not_found)?;
    Ok((StatusCode::CREATED, Json(InviteResponse { share: share_entry(&share, Some(shared_entry(&item))), person, sent: mail_error.is_none(), mail_error })).into_response())
}

/// An item shared with a person, as their inviter sees it.
#[derive(Debug, Clone, Serialize)]
pub struct PersonShare {
    pub id: String,
    pub file_id: i64,
    pub created_at: i64,
    pub last_access_at: Option<i64>,
    /// Absent when the item is gone or in the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<SharedEntry>,
    /// The tags they may set on it.
    pub tag_ids: Vec<String>,
    /// They see its files' document fields (*Show document fields*).
    pub show_fields: bool,
}

/// One line of what happened, from the inviter's sharing log.
#[derive(Debug, Clone, Serialize)]
pub struct Activity {
    pub at: i64,
    pub event: String,
    pub detail: Option<String>,
}

/// A person outside Rave as one of their inviters sees them.
#[derive(Debug, Clone, Serialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub email: String,
    /// `invited` (no password yet), `active`, `off` (this inviter turned
    /// them off) or `disabled` (an administrator did).
    pub status: &'static str,
    pub invited_at: i64,
    pub last_login_at: Option<i64>,
    /// When the onboarding link sent last stops working (none: not pending).
    pub invite_expires_at: Option<i64>,
    pub shares: Vec<PersonShare>,
    /// The latest things they did with this inviter's shares (newest first).
    pub activity: Vec<Activity>,
}

/// `password_known`: the person has a password, as far as this inviter may
/// know ([`Seen`]).
fn person_status(u: &ExternalUser, i: &Inviter, password_known: bool) -> &'static str {
    if u.disabled_at.is_some() {
        "disabled"
    } else if i.disabled_at.is_some() {
        "off"
    } else if !password_known {
        "invited"
    } else {
        "active"
    }
}

/// What one inviter is shown of a person someone else may have invited
/// first: only what happened since they invited them. Their sign-in time
/// once they signed in since (which shows this inviter's shares too), that
/// they have a password once they chose it or signed in since, a link only
/// when sent since, and the name only when this inviter made the account
/// (the name is the account's, given by whoever invited them first; there
/// is no name per inviter, so others see the address).
struct Seen {
    name: String,
    last_login_at: Option<i64>,
    password_known: bool,
    invite_expires_at: Option<i64>,
}

fn seen_by(u: &ExternalUser, i: &Inviter, now: i64) -> Seen {
    let since = i.created_at;
    let last_login_at = u.last_login_at.filter(|t| *t >= since);
    Seen {
        name: if since <= u.created_at { u.name.clone() } else { u.email.clone() },
        password_known: u.password_hash.is_some() && (u.password_set_at.is_some_and(|t| t >= since) || last_login_at.is_some()),
        last_login_at,
        invite_expires_at: u.invite_expires_at.filter(|e| *e > now && *e - ext::INVITE_TTL_SECS >= since),
    }
}

/// The people the user invited, each with what they can see and did.
async fn people_of(services: &AppServices, session: &SessionState) -> Result<Vec<Person>, AppError> {
    let me = session.user_hash.clone();
    let (rows, shares, tags, log) = server(&services.base(), move |c| {
        let rows = ext::of_inviter(c, &me)?;
        let shares: Vec<Share> = sh::shares_of_owner(c, &me, None)?.into_iter().filter(|s| ext::is_external_hash(&s.recipient_hash)).collect();
        let mut tags = HashMap::new();
        let mut hidden = HashSet::new();
        for s in &shares {
            tags.insert(s.id.clone(), ext::share_tags(c, &s.id)?);
            if !ext::fields_shown(c, &s.id)? {
                hidden.insert(s.id.clone());
            }
        }
        let log = activity_log(c, &me)?;
        Ok((rows, shares, (tags, hidden), log))
    })
    .await?;
    let (tags, hidden) = tags;
    let mut ids: Vec<i64> = shares.iter().map(|s| s.file_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let items = run(&services.base(), session, move |c| {
        let mut m = HashMap::new();
        for id in ids {
            if let Ok(f) = fdb::get_live(c, id) {
                m.insert(id, shared_entry(&f));
            }
        }
        Ok(m)
    })
    .await?;
    let now = now();
    Ok(rows
        .into_iter()
        .map(|(u, i)| {
            let hash = u.user_hash();
            let mine: Vec<&Share> = shares.iter().filter(|s| s.recipient_hash == hash).collect();
            let share_ids: HashSet<&str> = mine.iter().map(|s| s.id.as_str()).collect();
            let activity = log
                .iter()
                .filter(|(sid, detail, _)| sid.as_deref().is_some_and(|s| share_ids.contains(s)) || detail.as_deref().is_some_and(|d| about(d, &u.email)))
                .take(20)
                .map(|(_, detail, a)| Activity { at: a.at, event: a.event.clone(), detail: detail.clone() })
                .collect();
            let seen = seen_by(&u, &i, now);
            Person {
                status: person_status(&u, &i, seen.password_known),
                invited_at: i.created_at,
                last_login_at: seen.last_login_at,
                invite_expires_at: seen.invite_expires_at,
                shares: mine
                    .iter()
                    .map(|s| PersonShare {
                        id: s.id.clone(),
                        file_id: s.file_id,
                        created_at: s.created_at,
                        last_access_at: s.last_access_at,
                        item: items.get(&s.file_id).cloned(),
                        tag_ids: tags.get(&s.id).cloned().unwrap_or_default(),
                        show_fields: !hidden.contains(&s.id),
                    })
                    .collect(),
                activity,
                id: u.id,
                name: seen.name,
                email: u.email,
            }
        })
        .collect())
}

/// Whether a log line's detail is about the person with this address: it is
/// the address, or starts with it and a space (not merely with the same
/// letters: `a@example.co` is not `a@example.com`).
fn about(detail: &str, email: &str) -> bool {
    detail.strip_prefix(email).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// The inviter's log lines about people outside Rave (newest first):
/// (share id, detail, the line).
/// (share id, detail, the line) of [`activity_log`].
type LogLine = (Option<String>, Option<String>, Activity);

fn activity_log(c: &rusqlite::Connection, owner: &str) -> Result<Vec<LogLine>, DbError> {
    let mut stmt = c
        .prepare(
            "SELECT at, event, detail, share_id FROM file_share_log WHERE owner_hash = ?1 AND event LIKE 'external_%'
             ORDER BY at DESC, id DESC LIMIT 2000",
        )
        .context("Failed to read the sharing log")?;
    let rows = stmt
        .query_map([owner], |r| {
            let detail: Option<String> = r.get(2)?;
            Ok((r.get::<_, Option<String>>(3)?, detail.clone(), Activity { at: r.get(0)?, event: r.get(1)?, detail }))
        })
        .context("Failed to read the sharing log")?;
    rows.collect::<Result<_, _>>().context("Failed to read the sharing log")
}

#[derive(Debug, Serialize)]
pub struct PeopleResponse {
    pub people: Vec<Person>,
    /// Sharing with people outside Rave is on.
    pub enabled: bool,
}

/// `GET /api/files/external-people`: the people outside Rave the user invited.
pub async fn people(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    if session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Not available to people outside Rave"));
    }
    let people = people_of(&services, &session).await?;
    Ok(Json(PeopleResponse { people, enabled: services.config.files_external_on() }).into_response())
}

/// The user's row for a person they invited.
async fn my_person(services: &AppServices, session: &SessionState, id: &str) -> Result<(ExternalUser, Inviter), AppError> {
    let (id, me) = (id.to_string(), session.user_hash.clone());
    server(&services.base(), move |c| {
        let Some(u) = ext::by_id(c, &id)? else { return Ok(None) };
        Ok(ext::inviter(c, &id, &me)?.map(|i| (u, i)))
    })
    .await?
    .ok_or_else(not_found)
}

async fn set_on(session: SessionState, services: AppServices, id: String, on: bool) -> Result<Response, AppError> {
    check_inviter(&services, &session).await?;
    let (u, _) = my_person(&services, &session, &id).await?;
    let (uid, me) = (u.id.clone(), session.user_hash.clone());
    let at = if on { None } else { Some(now()) };
    server(&services.base(), move |c| ext::set_inviter_disabled(c, &uid, &me, at)).await?;
    log_to(&services, vec![session.user_hash.clone()], None, if on { "external_enabled" } else { "external_disabled" }, u.email.clone()).await;
    // Sessions see it on their next request (`auth::middleware`); with no
    // inviter left on they are signed out there.
    let person = people_of(&services, &session).await?.into_iter().find(|p| p.id == u.id).ok_or_else(not_found)?;
    Ok(Json(person).into_response())
}

/// `POST /api/files/external-people/{id}/disable`: this user's shares are
/// hidden from them (their other inviters' stay).
pub async fn disable(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    set_on(session, services, id, false).await
}

/// `POST /api/files/external-people/{id}/enable`
pub async fn enable(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    set_on(session, services, id, true).await
}

/// How often one user may send one person the link again in
/// [`RESEND_WINDOW_SECS`] (each one mails them from the user's address).
pub const MAX_RESENDS: usize = 3;
pub const RESEND_WINDOW_SECS: i64 = 15 * 60;

/// Count a resend of the link by `inviter` to `person` at `now`, or the
/// seconds until one may be sent again (in memory: a restart forgets).
fn resend_turn(inviter: &str, person: &str, now: i64) -> Result<(), i64> {
    /// When each (inviter, person) was sent the link again lately.
    type Sent = HashMap<(String, String), Vec<i64>>;
    static SENT: std::sync::LazyLock<std::sync::Mutex<Sent>> = std::sync::LazyLock::new(Default::default);
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    sent.retain(|_, times| {
        times.retain(|t| now - *t < RESEND_WINDOW_SECS);
        !times.is_empty()
    });
    let times = sent.entry((inviter.to_string(), person.to_string())).or_default();
    if times.len() >= MAX_RESENDS {
        return Err((times[0] + RESEND_WINDOW_SECS - now).max(1));
    }
    times.push(now);
    Ok(())
}

/// `POST /api/files/external-people/{id}/resend`: a new onboarding link by
/// mail (the old one stops working); also how a forgotten password is
/// replaced (their password stays until they use the link).
pub async fn resend(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    check_inviter(&services, &session).await?;
    let (u, i) = my_person(&services, &session, &id).await?;
    if u.disabled_at.is_some() || i.disabled_at.is_some() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_ACCOUNT_DISABLED, "Turn the person on first"));
    }
    let Some(base) = public_base(&services) else {
        return Err(status(StatusCode::SERVICE_UNAVAILABLE, codes::EXTERNAL_DISABLED, "Rave's public address is not known (WEBAUTHN_RP_ORIGIN)"));
    };
    if let Err(wait) = resend_turn(&session.user_hash, &u.id, now()) {
        let mut resp = status(StatusCode::TOO_MANY_REQUESTS, codes::EXTERNAL_RESEND_LIMIT, "The link was sent again a few times already; wait a while").into_response();
        if let Ok(v) = axum::http::HeaderValue::from_str(&wait.to_string()) {
            resp.headers_mut().insert(axum::http::header::RETRY_AFTER, v);
        }
        return Ok(resp);
    }
    if let Err(e) = send_invitation(&services, &session, &base, &u, None).await {
        tracing::warn!(error = %e, "Files: could not send an invitation again");
        let MailError { code, detail } = MailError::from(&e);
        let err = if code == codes::EXTERNAL_NO_SENDER {
            status(StatusCode::BAD_GATEWAY, code, "There is no way to send mail from your address: no SMTP server, and your default identity has no Send through of its own")
        } else {
            status(StatusCode::BAD_GATEWAY, code, "The invitation email could not be sent")
        };
        return Err(match detail {
            Some(d) => err.with_detail(d),
            None => err,
        });
    }
    log_to(&services, vec![session.user_hash.clone()], None, "external_resent", u.email.clone()).await;
    let person = people_of(&services, &session).await?.into_iter().find(|p| p.id == u.id).ok_or_else(not_found)?;
    Ok(Json(person).into_response())
}

/// `DELETE /api/files/external-people/{id}`: stop sharing anything with them
/// and forget them; the account goes when nobody else has invited them.
pub async fn remove(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    if session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Not available to people outside Rave"));
    }
    let (u, _) = my_person(&services, &session, &id).await?;
    let (uid, me) = (u.id.clone(), session.user_hash.clone());
    let removed = server(&services.base(), move |c| ext::remove_inviter(c, &uid, &me)).await?.ok_or_else(not_found)?;
    log_to(&services, vec![session.user_hash.clone()], None, "external_removed", format!("{} shares={} account_deleted={}", u.email, removed.shares, removed.account_deleted)).await;
    if removed.account_deleted {
        services.store.remove_user(&u.user_hash());
    }
    Ok(Json(serde_json::json!({ "ok": true, "account_deleted": removed.account_deleted })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareTagsBody {
    pub tag_ids: Vec<String>,
}

/// `PUT /api/files/shares/{share}/tags`: which of the owner's tags the
/// share's recipient may put on and take off its files.
pub async fn put_share_tags(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(share): Path<String>,
    Json(body): Json<ShareTagsBody>,
) -> Result<Response, AppError> {
    if session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Not available to people outside Rave"));
    }
    let me = session.user_hash.clone();
    let sid = share.clone();
    let s = server(&services.base(), move |c| Ok(sh::shares_of_owner(c, &me, None)?.into_iter().find(|s| s.id == sid))).await?.ok_or_else(share_not_found)?;
    let mut ids = body.tag_ids;
    ids.sort();
    ids.dedup();
    if ids.len() > 50 {
        return Err(status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_INPUT, "At most 50 tags"));
    }
    let known: HashSet<String> = crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, crate::db::tags::all_tags)
        .await
        .map_err(|e| db_err(e.to_string()))?
        .into_iter()
        .map(|t| t.id)
        .collect();
    if ids.iter().any(|t| !known.contains(t)) {
        return Err(status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_INPUT, "No such tag"));
    }
    let (sid, ids2) = (s.id.clone(), ids.clone());
    server(&services.base(), move |c| ext::set_share_tags(c, &sid, &ids2)).await?;
    log_to(&services, vec![session.user_hash.clone()], Some(s.id.clone()), "share_tags", format!("tags={}", ids.join(","))).await;
    Ok(Json(serde_json::json!({ "tag_ids": ids })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareFieldsBody {
    pub show: bool,
}

/// `PUT /api/files/shares/{share}/fields`: whether the share's recipient
/// sees the document fields of its files (date, correspondent, type, ASN,
/// custom fields; never notes). On unless turned off.
pub async fn put_share_fields(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(share): Path<String>,
    Json(body): Json<ShareFieldsBody>,
) -> Result<Response, AppError> {
    if session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Not available to people outside Rave"));
    }
    let me = session.user_hash.clone();
    let sid = share.clone();
    let s = server(&services.base(), move |c| Ok(sh::shares_of_owner(c, &me, None)?.into_iter().find(|s| s.id == sid))).await?.ok_or_else(share_not_found)?;
    let (sid, show) = (s.id.clone(), body.show);
    server(&services.base(), move |c| ext::set_fields_shown(c, &sid, show)).await?;
    log_to(&services, vec![session.user_hash.clone()], Some(s.id.clone()), "share_fields", format!("show={show}")).await;
    Ok(Json(serde_json::json!({ "show": show })).into_response())
}

// ---------------------------------------------------------------------------
// The recipient's side of a share: tags, new, seen
// ---------------------------------------------------------------------------

/// The recipient's share by id with its live root item (as
/// `files_share::my_share`).
pub(crate) async fn recipient_share(services: &AppServices, session: &SessionState, id: String) -> Result<(Share, FileRow), AppError> {
    if !services.config.files_sharing_on() {
        return Err(share_not_found());
    }
    let me = session.user_hash.clone();
    let share = server(&services.base(), move |c| sh::share_for_recipient(c, &id, &me)).await?.ok_or_else(share_not_found)?;
    let root = share_root(&services.base(), &share).await.ok_or_else(share_not_found)?;
    Ok((share, root))
}

/// A tag as a recipient sees it.
#[derive(Debug, Clone, Serialize)]
pub struct ShareTag {
    pub id: String,
    pub name: String,
    pub color: String,
}

/// The allowed tags of a share as they are now in the owner's Files (a tag
/// the owner deleted is left out).
async fn allowed_tags(services: &AppServices, share: &Share) -> Result<Vec<ShareTag>, AppError> {
    let sid = share.id.clone();
    let ids: HashSet<String> = server(&services.base(), move |c| ext::share_tags(c, &sid)).await?.into_iter().collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let tags = crate::db::pool::with_user_db(&services.db_pool_manager, &share.owner_hash, crate::db::tags::all_tags).await.map_err(|e| db_err(e.to_string()))?;
    Ok(tags.into_iter().filter(|t| ids.contains(&t.id)).map(|t| ShareTag { id: t.id, name: t.name, color: t.color }).collect())
}

#[derive(Debug, Deserialize, Default)]
pub struct MarksQuery {
    /// A folder inside the share; absent: the share's own folder.
    pub folder: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct MarksResponse {
    /// The tags the recipient may set here.
    pub allowed_tags: Vec<ShareTag>,
    /// Of the items listed in that folder: the allowed tags on each.
    pub tags: HashMap<i64, Vec<String>>,
    /// For a person outside Rave: the items added since their last visit
    /// and not marked seen, and those marked seen.
    pub new: Vec<i64>,
    pub seen: Vec<i64>,
    /// Their visit before this one (what "new" counts from).
    pub since: Option<i64>,
}

/// The person outside Rave behind a session, if it is one.
pub(crate) async fn external_user(services: &AppServices, session: &SessionState) -> Result<Option<ExternalUser>, AppError> {
    let Some(id) = ext::id_of(&session.user_hash).map(str::to_string) else { return Ok(None) };
    if !session.is_external() {
        return Ok(None);
    }
    server(&services.base(), move |c| ext::by_id(c, &id)).await
}

/// `GET /api/files/shared-with-me/{share}/marks[?folder=]`: the share's
/// allowed tags, which of them the folder's items have, and (for a person
/// outside Rave) what is new and seen.
pub async fn marks(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<MarksQuery>,
) -> Result<Response, AppError> {
    let (share, root) = recipient_share(&services, &session, id).await?;
    let allowed = allowed_tags(&services, &share).await?;
    let allowed_ids: HashSet<String> = allowed.iter().map(|t| t.id.clone()).collect();
    let folder = if root.is_folder() { q.folder.unwrap_or(root.id) } else { root.id };
    let rows: Vec<FileRow> = on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root.id, folder)?;
        if f.is_folder() {
            Ok(fdb::list_children(c, Some(folder), fdb::Sort::Name, false, 0, 500)?.0)
        } else {
            Ok(vec![f])
        }
    })
    .await
    .map_err(|_| share_not_found())?;
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let mut tags = HashMap::new();
    if !allowed_ids.is_empty() {
        let ids2 = ids.clone();
        let all = on_owner(&services.base(), &share.owner_hash, move |c| fdb::tags_of(c, &ids2)).await?;
        for (fid, ts) in all {
            let mine: Vec<String> = ts.into_iter().map(|t| t.id).filter(|t| allowed_ids.contains(t)).collect();
            if !mine.is_empty() {
                tags.insert(fid, mine);
            }
        }
    }
    let (mut new, mut seen, mut since) = (vec![], vec![], None);
    if let Some(u) = external_user(&services, &session).await? {
        let (uid, owner) = (u.id.clone(), share.owner_hash.clone());
        let marked = server(&services.base(), move |c| ext::seen_of(c, &uid, &owner)).await?;
        since = u.previous_login_at;
        for r in &rows {
            if marked.contains(&r.id) {
                seen.push(r.id);
            } else if !r.is_folder() && r.created_at >= since.unwrap_or(0) {
                // Whole seconds: one added in the second of the sign-in is new
                // (as in `fdb::files_created_since`).
                new.push(r.id);
            }
        }
    }
    Ok(Json(MarksResponse { allowed_tags: allowed, tags, new, seen, since }).into_response())
}

#[derive(Debug, Serialize)]
pub struct NewResponse {
    pub since: Option<i64>,
    pub items: Vec<SharedEntry>,
}

/// `GET /api/files/shared-with-me/{share}/new`: a person outside Rave's
/// files in the share added since their last visit and not marked seen,
/// newest first (anywhere in it; the first 500).
pub async fn new_files(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(share_not_found()) };
    let (share, root) = recipient_share(&services, &session, id).await?;
    let since = u.previous_login_at;
    let rows = on_owner(&services.base(), &share.owner_hash, move |c| fdb::files_created_since(c, root.id, since.unwrap_or(0), 500)).await?;
    let (uid, owner) = (u.id.clone(), share.owner_hash.clone());
    let marked = server(&services.base(), move |c| ext::seen_of(c, &uid, &owner)).await?;
    let items = rows.iter().filter(|r| !marked.contains(&r.id)).map(shared_entry).collect();
    Ok(Json(NewResponse { since, items }).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenBody {
    pub file_ids: Vec<i64>,
    #[serde(default = "yes")]
    pub seen: bool,
}

fn yes() -> bool {
    true
}

/// `POST /api/files/shared-with-me/{share}/seen`: a person outside Rave marks
/// files of the share as seen (or not). Their own state; the owner's Files
/// do not change.
pub async fn set_seen(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Json(body): Json<SeenBody>,
) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(share_not_found()) };
    let (share, root) = recipient_share(&services, &session, id).await?;
    if body.file_ids.len() > 500 {
        return Err(status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_INPUT, "At most 500 files at a time"));
    }
    let ids = body.file_ids.clone();
    let ok = on_owner(&services.base(), &share.owner_hash, move |c| {
        let mut ok = Vec::new();
        for f in ids {
            if sh::within(c, root.id, f).is_ok() {
                ok.push(f);
            }
        }
        Ok(ok)
    })
    .await?;
    let (uid, owner, n) = (u.id.clone(), share.owner_hash.clone(), ok.len());
    let seen = body.seen;
    server(&services.base(), move |c| ext::set_seen(c, &uid, &owner, &ok, seen, now())).await?;
    Ok(Json(serde_json::json!({ "ok": true, "count": n })).into_response())
}

#[derive(Debug, Deserialize)]
pub struct FileQuery {
    pub file: i64,
}

async fn tag(session: SessionState, services: AppServices, id: String, tag_id: String, file: i64, on: bool) -> Result<Response, AppError> {
    let (share, root) = recipient_share(&services, &session, id).await?;
    let sid = share.id.clone();
    let allowed = server(&services.base(), move |c| ext::share_tags(c, &sid)).await?;
    if !allowed.contains(&tag_id) {
        return Err(status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "That tag cannot be set here"));
    }
    let t = tag_id.clone();
    let (name, item) = on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root.id, file)?;
        fdb::set_tag(c, f.id, &t, on)?;
        let name: String = c.query_row("SELECT name FROM tags WHERE id = ?1", [&t], |r| r.get(0)).unwrap_or_default();
        Ok((name, f))
    })
    .await
    .map_err(|_| share_not_found())?;
    log_to(
        &services,
        vec![share.owner_hash.clone()],
        Some(share.id.clone()),
        if on { "external_tag_added" } else { "external_tag_removed" },
        format!("{} file={} \"{}\" tag=\"{name}\"", session.email, item.id, item.name),
    )
    .await;
    services
        .event_bus
        .publish(&share.owner_hash, crate::realtime::events::MailEvent::FilesChanged { folders: vec![item.parent_id.unwrap_or(0)], ids: vec![item.id] })
        .await;
    Ok(Json(serde_json::json!({ "ok": true })).into_response())
}

/// `PUT /api/files/shared-with-me/{share}/tags/{tag}?file=`: put an allowed
/// tag on a file of the share (in the owner's Files; logged for the owner).
pub async fn add_tag(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((id, tag_id)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    tag(session, services, id, tag_id, q.file, true).await
}

/// `DELETE /api/files/shared-with-me/{share}/tags/{tag}?file=`
pub async fn remove_tag(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((id, tag_id)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    tag(session, services, id, tag_id, q.file, false).await
}

// ---------------------------------------------------------------------------
// Their own account
// ---------------------------------------------------------------------------

/// `GET /api/external/me`: who is signed in, and who shares with them.
pub async fn me(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(not_found()) };
    let shared_by = live_inviter_labels(&services, &u.id).await;
    Ok(Json(serde_json::json!({
        "email": u.email,
        "name": u.name,
        "shared_by": shared_by,
        "last_login_at": u.last_login_at,
        "previous_login_at": u.previous_login_at,
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordBody {
    pub current_password: String,
    pub new_password: String,
}

fn bad_password() -> AppError {
    status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_PASSWORD, format!("The password must be {} to {} characters", ext::MIN_PASSWORD, ext::MAX_PASSWORD))
}

/// `POST /api/external/password`: change their password. Every session of
/// theirs ends; this browser gets a new one (the answer's account and
/// cookies).
pub async fn change_password(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    super::ClientIp(ip): super::ClientIp,
    super::SecureCookies(secure): super::SecureCookies,
    Checks(checks): Checks,
    headers: HeaderMap,
    Json(body): Json<PasswordBody>,
) -> Result<Response, AppError> {
    let Some(u) = external_user(&services, &session).await? else { return Err(not_found()) };
    if !ext::password_ok(&body.new_password) {
        return Err(bad_password());
    }
    let source = crate::mfa::totp::source_key(ip);
    let (uid, src) = (u.id.clone(), source.clone());
    if server(&services.base(), move |c| ext::locked(c, &uid, &src, now())).await? {
        return Ok(super::auth::unauthorized_response());
    }
    let Ok(turn) = checks.turn().await else { return Ok(busy()) };
    let (stored, current, new) = (u.password_hash.clone().unwrap_or_default(), body.current_password, body.new_password);
    // The current password, then (when right) the new one's hash, in one turn.
    let checked = turn.run(move || sh::verify_password(&stored, &current).then(|| sh::hash_password(&new))).await.ok_or_else(|| db_err("hashing failed".into()))?;
    let Some(hash) = checked else {
        let (uid, src) = (u.id.clone(), source);
        let _ = server(&services.base(), move |c| ext::record_failure(c, &uid, &src, now())).await;
        return Ok(super::auth::unauthorized_response());
    };
    let hash = hash.map_err(db_err)?;
    let uid = u.id.clone();
    server(&services.base(), move |c| ext::set_password(c, &uid, &hash, now())).await?;
    let owners = live_inviters(&services, &u.id).await;
    log_to(&services, owners, None, "external_password_changed", u.email.clone()).await;
    services.store.remove_user(&u.user_hash());
    let browser = super::auth::extract_browser_id(&headers).filter(|b| crate::auth::session::SessionStore::valid_browser_id(b));
    let on_listener = session.auth_method == crate::auth::session::AuthMethod::ExternalListener;
    Ok(signed_in(&services, browser, &u, on_listener, secure, StatusCode::OK))
}

pub(crate) async fn live_inviters(services: &AppServices, id: &str) -> Vec<String> {
    let id = id.to_string();
    server_db(services, move |c| ext::inviters(c, &id))
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.disabled_at.is_none())
        .map(|i| i.inviter_hash)
        .collect()
}

// ---------------------------------------------------------------------------
// Signing in
// ---------------------------------------------------------------------------

/// A session for the person in this browser (a new one when none), with
/// its cookies. The browser was checked to hold no mailbox account.
/// The cookies last as long as they may stay signed in
/// (`FILES_EXTERNAL_MAX_HOURS`); being idle ends the session sooner
/// (`FILES_EXTERNAL_IDLE_MINUTES`, kept by the server).
pub(crate) fn signed_in(services: &AppServices, browser: Option<String>, u: &ExternalUser, on_listener: bool, secure: bool, code: StatusCode) -> Response {
    let store = &services.store;
    let browser_id = browser.unwrap_or_else(|| store.create_browser());
    let (token, account_id) = store.add_external_account(&browser_id, u.email.clone(), u.user_hash(), on_listener);
    let max_age = services.config.files_external_max_hours.max(1) * 3600;
    let mut resp = (
        code,
        Json(serde_json::json!({
            "account": {
                "id": account_id,
                "email": u.email,
                "name": u.name,
                "imapHost": "",
                "smtpHost": "",
                "isAdmin": false,
                "mustChangePassword": false,
                "ssoProvider": null,
                "external": true,
            }
        })),
    )
        .into_response();
    for c in [super::auth::browser_cookie(&browser_id, max_age, secure), super::auth::account_session_cookie(&account_id, &token, max_age, secure)] {
        if let Ok(v) = c.parse() {
            resp.headers_mut().append("set-cookie", v);
        }
    }
    resp
}

/// The browser of this request, unless it holds a mailbox account (409),
/// or this person already (409 as a second mailbox sign-in gets).
fn browser_for(services: &AppServices, headers: &HeaderMap, email: &str) -> Result<Option<String>, Response> {
    let Some(b) = super::auth::extract_browser_id(headers).filter(|b| crate::auth::session::SessionStore::valid_browser_id(b)) else { return Ok(None) };
    let accounts = services.store.get_browser_accounts(&b);
    if accounts.iter().any(|a| !a.is_external()) {
        return Err(crate::error::json_error(
            StatusCode::CONFLICT,
            codes::EXTERNAL_MIXED_BROWSER,
            "This browser is signed in to Rave: sign out first, or use a private window",
        ));
    }
    if accounts.iter().any(|a| a.email == email) {
        return Err(crate::error::json_error(StatusCode::CONFLICT, codes::DUPLICATE_ACCOUNT, "This account is already logged in"));
    }
    Ok(Some(b))
}

/// Whether they may sign in on this listener: off (sharing with them is
/// off), or elsewhere (their own listener only, FILES_EXTERNAL_ONLY_ON_BIND).
#[allow(clippy::result_large_err)]
fn signin_here(services: &AppServices, on_listener: bool) -> Result<(), Response> {
    if !services.config.files_external_on() {
        return Err(off().into_response());
    }
    if !services.config.files_external_signin_on(on_listener) {
        return Err(crate::error::json_error(
            StatusCode::FORBIDDEN,
            codes::EXTERNAL_NOT_ALLOWED,
            "People outside Rave sign in at the address in their invitation",
        ));
    }
    Ok(())
}

/// The Argon2id hash a wrong address is checked against, so an unknown
/// address takes as long as a wrong password (made on first use, on the
/// blocking pool inside a turn).
fn dummy_hash() -> &'static str {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| sh::hash_password("not a password of anyone").unwrap_or_default())
}

/// The 503 when no Argon2id turn came (`files::password_checks`).
fn busy() -> Response {
    crate::files::password_checks::busy_response(codes::EXTERNAL_BUSY)
}

// ---------------------------------------------------------------------------
// Slowing down wrong passwords per address
// ---------------------------------------------------------------------------

/// Wrong passwords per address, from any source (in memory): after
/// [`FREE_FAILURES`] each further sign-in for the address waits
/// [`SLOWDOWN_STEP`] longer, up to [`SLOWDOWN_MAX`]. Never a lock (the
/// per-source lockout is that); a sign-in resets it, and an address with no
/// wrong password for [`SLOWDOWN_FORGET`] starts over. Kept by address, not
/// account, so an unknown address is slowed down the same way.
pub struct Slowdown {
    failures: std::sync::Mutex<HashMap<String, (u32, std::time::Instant)>>,
}

pub const FREE_FAILURES: u32 = 3;
pub const SLOWDOWN_STEP: std::time::Duration = std::time::Duration::from_millis(500);
pub const SLOWDOWN_MAX: std::time::Duration = std::time::Duration::from_secs(4);
pub const SLOWDOWN_FORGET: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// Addresses kept at most (the oldest go first when there are more).
const SLOWDOWN_KEPT: usize = 10_000;

impl Default for Slowdown {
    fn default() -> Self {
        Slowdown { failures: std::sync::Mutex::new(HashMap::new()) }
    }
}

impl Slowdown {
    /// The server's.
    pub fn global() -> std::sync::Arc<Slowdown> {
        static G: std::sync::LazyLock<std::sync::Arc<Slowdown>> = std::sync::LazyLock::new(Default::default);
        G.clone()
    }

    /// How long a sign-in for `email` waits now.
    pub fn delay(&self, email: &str, now: std::time::Instant) -> std::time::Duration {
        let map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(email) {
            Some((n, at)) if now.duration_since(*at) < SLOWDOWN_FORGET && *n > FREE_FAILURES => {
                SLOWDOWN_STEP.saturating_mul(*n - FREE_FAILURES).min(SLOWDOWN_MAX)
            }
            _ => std::time::Duration::ZERO,
        }
    }

    /// A wrong password for `email`.
    pub fn failed(&self, email: &str, now: std::time::Instant) {
        let mut map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= SLOWDOWN_KEPT && !map.contains_key(email) {
            map.retain(|_, (_, at)| now.duration_since(*at) < SLOWDOWN_FORGET);
            if map.len() >= SLOWDOWN_KEPT
                && let Some(oldest) = map.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let e = map.entry(email.to_string()).or_insert((0, now));
        if now.duration_since(e.1) >= SLOWDOWN_FORGET {
            e.0 = 0;
        }
        *e = (e.0.saturating_add(1), now);
    }

    /// `email` signed in.
    pub fn succeeded(&self, email: &str) {
        self.failures.lock().unwrap_or_else(|e| e.into_inner()).remove(email);
    }
}

/// The slowdown a handler uses: an `Extension<Arc<Slowdown>>` on the
/// router when there is one (tests), else the server's.
pub struct Slow(pub std::sync::Arc<Slowdown>);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Slow {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Slow(parts.extensions.get::<std::sync::Arc<Slowdown>>().cloned().unwrap_or_else(Slowdown::global)))
    }
}

#[derive(Debug, Deserialize)]
pub struct LoginBody {
    pub email: String,
    pub password: String,
}

/// `POST /api/auth/external/login`: sign in as a person outside Rave.
/// Wrong address, wrong password, a locked-out source, no password yet and
/// an address that is a mailbox here all get the same 401, after the same
/// work (an Argon2id check, a lockout count: for an unknown address under
/// [`ext::UNKNOWN_ACCOUNT`]) and the same per-address slowdown.
pub async fn login(
    services: AppServices,
    listener: Option<Extension<ExternalListener>>,
    super::ClientIp(ip): super::ClientIp,
    super::SecureCookies(secure): super::SecureCookies,
    (Checks(checks), Slow(slow)): (Checks, Slow),
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Response {
    if let Err(r) = signin_here(&services, listener.is_some()) {
        return r;
    }
    let email = ext::normalize_email(&body.email);
    if email.is_empty() || body.password.is_empty() {
        return crate::error::json_error(StatusCode::BAD_REQUEST, codes::CREDENTIALS_REQUIRED, "Email and password are required");
    }
    let browser = match browser_for(&services, &headers, &email) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let wait = slow.delay(&email, std::time::Instant::now());
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    let source = crate::mfa::totp::source_key(ip);
    let (e, src) = (email.clone(), source.clone());
    let found = server_db(&services, move |c| {
        let Some(u) = ext::by_email(c, &e)? else { return Ok(None) };
        let locked = ext::locked(c, &u.id, &src, now())?;
        Ok(Some((u, locked)))
    })
    .await;
    let found = match found {
        Ok(f) => f,
        Err(e) => {
            tracing::error!(error = %e, "External sign-in: the server database could not be read");
            return crate::error::json_error(StatusCode::SERVICE_UNAVAILABLE, "SERVICE_UNAVAILABLE", "Signing in is not possible right now; try again later");
        }
    };
    let hash = match &found {
        Some((u, false)) => u.password_hash.clone(),
        _ => None,
    };
    // No turn: refused before anything about the attempt is counted.
    let Ok(turn) = checks.turn().await else { return busy() };
    let password = body.password.clone();
    let stored = hash.clone();
    let ok = turn
        .run(move || sh::verify_password(stored.as_deref().unwrap_or_else(|| dummy_hash()), &password))
        .await
        .unwrap_or(false)
        && hash.is_some();
    let Some((u, _)) = found.clone().filter(|_| ok) else {
        // The same counting for every failure: the account's (or, for an
        // unknown address, the placeholder's) count for this source.
        let uid = found.map_or_else(|| ext::UNKNOWN_ACCOUNT.to_string(), |(u, _)| u.id);
        let src = source.clone();
        let _ = server_db(&services, move |c| ext::record_failure(c, &uid, &src, now())).await;
        slow.failed(&email, std::time::Instant::now());
        super::auth::log_failed_login(ip, &email, "external_invalid_credentials");
        return super::auth::unauthorized_response();
    };
    // The mailbox wins: an address that is a mailbox here never signs in as
    // an external account.
    match mailbox_address(&services, &email).await {
        Ok(false) => {}
        Ok(true) => {
            tracing::warn!(email = %email, "External sign-in refused: the address is a mailbox user of this server");
            return super::auth::unauthorized_response();
        }
        Err(e) => {
            tracing::error!(error = %e, "External sign-in refused: could not check for a mailbox");
            return crate::error::json_error(StatusCode::SERVICE_UNAVAILABLE, "SERVICE_UNAVAILABLE", "Signing in is not possible right now; try again later");
        }
    }
    let uid = u.id.clone();
    match server_db(&services, move |c| ext::usable(c, &uid)).await {
        Ok(Ok(_)) => {}
        Ok(Err(Refusal::Disabled | Refusal::NoInviter)) => {
            return crate::error::json_error(StatusCode::FORBIDDEN, codes::ACCOUNT_DISABLED, "This account is disabled");
        }
        Ok(Err(_)) => return super::auth::unauthorized_response(),
        Err(e) => {
            tracing::error!(error = %e, "External sign-in: the server database could not be read");
            return crate::error::json_error(StatusCode::SERVICE_UNAVAILABLE, "SERVICE_UNAVAILABLE", "Signing in is not possible right now; try again later");
        }
    }
    slow.succeeded(&email);
    let (uid, src) = (u.id.clone(), source);
    let _ = server_db(&services, move |c| {
        ext::reset_failures(c, &uid, &src)?;
        ext::record_login(c, &uid, now())
    })
    .await;
    let owners = live_inviters(&services, &u.id).await;
    log_to(&services, owners, None, "external_sign_in", u.email.clone()).await;
    tracing::info!(account = %u.id, "Files: a person outside Rave signed in");
    signed_in(&services, browser, &u, listener.is_some(), secure, StatusCode::CREATED)
}

#[derive(Debug, Deserialize)]
pub struct TokenBody {
    pub token: String,
}

fn invite_invalid() -> Response {
    crate::error::json_error(StatusCode::BAD_REQUEST, codes::EXTERNAL_INVITE_INVALID, "This link does not work any more; ask for a new one")
}

/// The live account of an onboarding token.
async fn invited(services: &AppServices, token: &str) -> Result<Option<ExternalUser>, DbError> {
    if !sh::token_shape_ok(token) {
        return Ok(None);
    }
    let hash = sh::token_sha256(token);
    server_db(services, move |c| ext::by_invite(c, &hash, now())).await
}

/// `POST /api/auth/external/invitation`: what an onboarding link is for (the
/// page shows the name, address and who invited them), or that it does not
/// work.
pub async fn invitation(services: AppServices, listener: Option<Extension<ExternalListener>>, Json(body): Json<TokenBody>) -> Response {
    if let Err(r) = signin_here(&services, listener.is_some()) {
        return r;
    }
    let u = match invited(&services, &body.token).await {
        Ok(Some(u)) => u,
        Ok(None) => return Json(serde_json::json!({ "valid": false })).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "Could not read an onboarding link");
            return Json(serde_json::json!({ "valid": false })).into_response();
        }
    };
    let by: Vec<String> = live_inviter_labels(&services, &u.id).await;
    let mut resp = Json(serde_json::json!({
        "valid": true,
        "email": u.email,
        "name": u.name,
        "invited_by": by,
        "password_set": u.password_hash.is_some(),
        "min_password": ext::MIN_PASSWORD,
    }))
    .into_response();
    crate::routes::files_share::public_headers(resp.headers_mut());
    resp
}

/// Who shares with the person (their inviters who have them on), as the
/// person knows them: the name and address the mail came from, never the
/// login (`share_views::owner_as_seen`).
async fn live_inviter_labels(services: &AppServices, id: &str) -> Vec<String> {
    let uid = id.to_string();
    let who = server_db(services, move |c| ext::inviters(c, &uid)).await.unwrap_or_default();
    let me = ext::hash_of(id);
    let mut out = Vec::new();
    for i in who.into_iter().filter(|i| i.disabled_at.is_none()) {
        let l = owner_as_seen(&services.base(), &me, &i.inviter_hash, &i.inviter_login).await;
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

#[derive(Debug, Deserialize)]
pub struct OnboardBody {
    pub token: String,
    pub password: String,
}

/// `POST /api/auth/external/onboard`: choose the password from an onboarding
/// link (once). Every earlier session ends; this browser is signed in
/// unless it holds a mailbox account (`signed_in: false` then).
pub async fn onboard(
    services: AppServices,
    listener: Option<Extension<ExternalListener>>,
    super::SecureCookies(secure): super::SecureCookies,
    Checks(checks): Checks,
    headers: HeaderMap,
    Json(body): Json<OnboardBody>,
) -> Response {
    if let Err(r) = signin_here(&services, listener.is_some()) {
        return r;
    }
    if !ext::password_ok(&body.password) {
        return bad_password().into_response();
    }
    let u = match invited(&services, &body.token).await {
        Ok(Some(u)) => u,
        Ok(None) => return invite_invalid(),
        Err(e) => {
            tracing::warn!(error = %e, "Could not read an onboarding link");
            return invite_invalid();
        }
    };
    if !matches!(mailbox_address(&services, &u.email).await, Ok(false)) {
        tracing::warn!(email = %u.email, "Onboarding refused: the address is a mailbox user of this server");
        return invite_invalid();
    }
    let Ok(turn) = checks.turn().await else { return busy() };
    let password = body.password;
    let hash = match turn.run(move || sh::hash_password(&password)).await {
        Some(Ok(h)) => h,
        _ => return AppError::InternalError("hashing failed".into()).into_response(),
    };
    let token_hash = sh::token_sha256(&body.token);
    let taken = server_db(&services, move |c| {
        let Some(u) = ext::take_invite(c, &token_hash, &hash, now())? else { return Ok(None) };
        ext::record_login(c, &u.id, now())?;
        Ok(Some(u))
    })
    .await;
    let Ok(Some(u)) = taken else { return invite_invalid() };
    services.store.remove_user(&u.user_hash());
    let owners = live_inviters(&services, &u.id).await;
    log_to(&services, owners, None, "external_onboarded", u.email.clone()).await;
    tracing::info!(account = %u.id, "Files: a person outside Rave chose their password");
    let usable = { let id = u.id.clone(); matches!(server_db(&services, move |c| ext::usable(c, &id)).await, Ok(Ok(_))) };
    match browser_for(&services, &headers, &u.email) {
        Ok(browser) if usable => signed_in(&services, browser, &u, listener.is_some(), secure, StatusCode::CREATED),
        _ => Json(serde_json::json!({ "signed_in": false, "email": u.email })).into_response(),
    }
}

// ---------------------------------------------------------------------------
// Administrators
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct AdminPerson {
    pub id: String,
    pub name: String,
    pub email: String,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    pub disabled: bool,
    pub password_set: bool,
    pub invite_pending: bool,
    /// Who invited them, and whether each has them turned off.
    pub invited_by: Vec<AdminInviter>,
    pub shares: i64,
}

#[derive(Debug, Serialize)]
pub struct AdminInviter {
    pub login: String,
    pub off: bool,
}

/// `GET /api/admin/external-users`: every person outside Rave.
pub async fn admin_list(services: AppServices) -> Result<Response, AppError> {
    let now = now();
    let people = server(&services.base(), move |c| {
        let mut out = Vec::new();
        for u in ext::all(c)? {
            let who = ext::inviters(c, &u.id)?;
            let shares: i64 = c.query_row("SELECT COUNT(*) FROM file_shares WHERE recipient_hash = ?1", [u.user_hash()], |r| r.get(0))?;
            out.push(AdminPerson {
                invite_pending: u.invite_pending(now),
                password_set: u.password_hash.is_some(),
                disabled: u.disabled_at.is_some(),
                invited_by: who.into_iter().map(|i| AdminInviter { login: i.inviter_login, off: i.disabled_at.is_some() }).collect(),
                shares,
                id: u.id,
                name: u.name,
                email: u.email,
                created_at: u.created_at,
                last_login_at: u.last_login_at,
            });
        }
        Ok(out)
    })
    .await?;
    Ok(Json(serde_json::json!({ "people": people, "enabled": services.config.files_external_on() })).into_response())
}

async fn admin_set(session: SessionState, services: AppServices, id: String, on: bool) -> Result<Response, AppError> {
    let at = if on { None } else { Some(now()) };
    let uid = id.clone();
    let u = server(&services.base(), move |c| {
        let Some(u) = ext::by_id(c, &uid)? else { return Ok(None) };
        ext::set_disabled(c, &uid, at)?;
        Ok(Some(u))
    })
    .await?
    .ok_or_else(not_found)?;
    if !on {
        services.store.remove_user(&u.user_hash());
    }
    let owners = live_inviters(&services, &u.id).await;
    log_to(&services, owners, None, if on { "external_admin_enabled" } else { "external_admin_disabled" }, u.email.clone()).await;
    super::admin::log_action(&services, &session.email, if on { "external_user_enable" } else { "external_user_disable" }, &u.email).await;
    Ok(Json(serde_json::json!({ "ok": true })).into_response())
}

/// `POST /api/admin/external-users/{id}/disable`: no sign-in, sessions end,
/// the onboarding link stops working.
pub async fn admin_disable(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    admin_set(session, services, id, false).await
}

/// `POST /api/admin/external-users/{id}/enable`
pub async fn admin_enable(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    admin_set(session, services, id, true).await
}

/// `DELETE /api/admin/external-users/{id}`: the account, the shares made with
/// it and what is kept about it go.
pub async fn admin_delete(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let uid = id.clone();
    let u = server(&services.base(), move |c| ext::by_id(c, &uid)).await?.ok_or_else(not_found)?;
    let uid = id.clone();
    let who = server(&services.base(), move |c| ext::delete(c, &uid)).await?;
    services.store.remove_user(&u.user_hash());
    log_to(&services, who.into_iter().map(|i| i.inviter_hash).collect(), None, "external_admin_removed", u.email.clone()).await;
    super::admin::log_action(&services, &session.email, "external_user_delete", &u.email).await;
    Ok(Json(serde_json::json!({ "ok": true })).into_response())
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

/// The inviter's routes and the recipient's share routes (session, CSRF,
/// the Files guard), and the person's own account routes.
pub(crate) fn routes(limits: &crate::routes::RateLimits) -> crate::routes::Routes {
    use axum::routing::{get, post, put};
    use std::time::Duration;
    use tower_governor::GovernorLayer;
    let files = crate::routes::Routes::new()
        .route("/files/{id}/external-shares", post(invite))
        .route("/files/external-people", get(people))
        .route("/files/external-people/{id}", axum::routing::delete(remove))
        .route("/files/external-people/{id}/disable", post(disable))
        .route("/files/external-people/{id}/enable", post(enable))
        .route("/files/external-people/{id}/resend", post(resend))
        .route("/files/shares/{share}/tags", put(put_share_tags))
        .route("/files/shares/{share}/fields", put(put_share_fields))
        .route("/files/shared-with-me/{share}/marks", get(marks))
        .route("/files/shared-with-me/{share}/new", get(new_files))
        .route("/files/shared-with-me/{share}/seen", post(set_seen))
        .route("/files/shared-with-me/{share}/tags/{tag}", put(add_tag).delete(remove_tag))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed();
    let me = crate::routes::Routes::new().route("/external/me", get(me)).authed();
    // The current password is checked here: the same limit as sign-in.
    let password = crate::routes::Routes::new()
        .route("/external/password", post(change_password))
        .authed()
        .layer(GovernorLayer::new(limits.config(Duration::from_secs(12), 5)));
    files.merge(me).merge(password)
}

/// Sign-in and onboarding, without a session: CSRF, and sign-in's rate
/// limit per address.
pub(crate) fn public_routes(limits: &crate::routes::RateLimits) -> crate::routes::Routes {
    use axum::routing::post;
    use std::time::Duration;
    use tower_governor::GovernorLayer;
    crate::routes::Routes::new()
        .route("/auth/external/login", post(login))
        .route("/auth/external/invitation", post(invitation))
        .route("/auth/external/onboard", post(onboard))
        .layer(axum::middleware::from_fn(crate::auth::csrf::csrf_protection))
        .layer(GovernorLayer::new(limits.config(Duration::from_secs(12), 5)))
}

/// Administrators' routes (inside the administration chain).
pub(crate) fn admin_routes() -> crate::routes::Routes {
    use axum::routing::{delete, get, post};
    crate::routes::Routes::new()
        .route("/external-users", get(admin_list))
        .route("/external-users/{id}", delete(admin_delete))
        .route("/external-users/{id}/disable", post(admin_disable))
        .route("/external-users/{id}/enable", post(admin_enable))
}
