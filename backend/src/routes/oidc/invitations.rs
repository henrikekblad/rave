//! SSO invitations: administrators invite existing or new users by email
//! with a one-time link to an onboarding page where they link their SSO
//! account and are signed in.
//!
//! - `GET/POST /api/admin/invitations`, `POST /api/admin/invitations/{id}/resend`,
//!   `DELETE /api/admin/invitations/{id}` (administrators).
//! - `GET /api/auth/invitations/{token}`: public status for the onboarding page.
//! - `GET /api/auth/invitations/{token}/start`: start the OIDC invitation flow.
//!
//! Only the SHA-256 of a token is stored. The raw token exists in the email
//! link and in the administrator's create/resend response (shown so it can be
//! shared securely when the email cannot be sent).

use super::*;
use axum::extract::{Path, Query};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use crate::auth::password_change::ChangeError;
use crate::auth::session::SessionState;
use crate::db::server::SsoInvitation;
use crate::error::codes;
use crate::routes::admin::{self, AdminState};
use crate::routes::auth::json_error;
use crate::routes::AppServices;
use crate::smtp::client::SendableMessage;
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const INVITE_TTL_SECS: i64 = 7 * 24 * 3600;
const INVITE_PATH: &str = "/onboarding";

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// SHA-256 hex of an invitation token; only this is stored.
pub(super) fn hash_invite_token(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn new_invite_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn no_store_json(status: StatusCode, body: serde_json::Value) -> Response {
    let mut resp = (status, Json(body)).into_response();
    resp.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    resp
}

/// Whether invitations can be created and completed: a public URL, the
/// bundled-Dovecot SSO mailbox path and at least one enabled provider.
pub(crate) async fn invitations_available(services: &AppServices) -> bool {
    !services.config.demo.mode
        && services.config.user_directory_command.is_some()
        && super::public_url(&services.config).is_some()
        && oidc::mailbox_available(&services.config)
        && oidc::providers_from_db(&services.server_db, true)
            .await
            .map(|providers| !providers.is_empty())
            .unwrap_or(false)
}

/// The directory's users, lower-case login and disabled flag.
pub(super) async fn directory_users(services: &AppServices) -> Result<Vec<(String, bool)>, ChangeError> {
    let out = admin::directory(&services.config, serde_json::json!({ "op": "list" })).await?;
    let value: serde_json::Value =
        serde_json::from_str(&out).map_err(|e| ChangeError::Failed(format!("unreadable list: {e}")))?;
    let list = value
        .get("users")
        .and_then(|u| u.as_array())
        .ok_or_else(|| ChangeError::Failed("no users in the list".into()))?;
    Ok(list
        .iter()
        .filter_map(|u| {
            let login = u.get("username")?.as_str()?.trim().to_lowercase();
            let disabled = u.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false);
            Some((login, disabled))
        })
        .collect())
}

async fn send_invite_email(
    services: &AppServices,
    session: &SessionState,
    login: &str,
    url: &str,
    expires_at: i64,
) -> Result<(), String> {
    // Prefer the administrator's configured "Send through" server (the
    // default stack has no shared SMTP_HOST), then the signed-in account's
    // own SMTP server.
    let creds = match crate::smtp::identity::credentials(
        &services.db_pool_manager,
        &session.user_hash,
        None,
        &session.email,
        &services.config,
        services.fetch.as_deref(),
    )
    .await
    {
        Ok(Some(creds)) => creds,
        _ => services
            .transport
            .smtp_login(
                &services.config,
                &session.imap_endpoint(),
                Some(&session.smtp_endpoint()),
                &session.email,
                &session.password,
            )
            .ok_or_else(|| "SMTP server is not configured".to_string())?,
    };
    let until = chrono::DateTime::from_timestamp(expires_at, 0).unwrap_or_default().format("%Y-%m-%d %H:%M UTC");
    let message = SendableMessage {
        from: session.email.clone(),
        to: vec![login.to_string()],
        cc: vec![],
        bcc: vec![],
        subject: "You have been invited to Rave".to_string(),
        text_body: format!(
            "Hello,\n\nYou have been invited to sign in to Rave with your SSO account.\n\
             Open this link to link your account:\n\n{url}\n\n\
             The link is valid until {until}. If you were not expecting this invitation, you can ignore this email.\n"
        ),
        html_body: None,
        in_reply_to: None,
        reply_to: Some(session.email.clone()),
        references: None,
        attachments: vec![],
        auto_submitted: false,
        filter_forward: false,
        pgp: None,
        calendar: None,
    };
    services.smtp_client.send_message(&creds, &message).await.map(|_| ()).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
pub struct InviteBody {
    pub login: String,
}

/// `POST /api/admin/invitations`: create (or reuse) the user and send a
/// one-time link to link their SSO account.
pub(crate) async fn admin_create_invitation(
    Extension(session): Extension<SessionState>,
    Extension(state): Extension<Arc<AdminState>>,
    services: AppServices,
    Json(body): Json<InviteBody>,
) -> Response {
    let login = match admin::clean_login(&body.login) {
        Ok(l) => l,
        Err(r) => return *r,
    };
    if let Err(r) = admin::check_target(&services.config, &session, &login) {
        return *r;
    }
    if !crate::users::login_case::is_address(&login) {
        return json_error(StatusCode::BAD_REQUEST, codes::INVALID_LOGIN, "Invitations require an email address as the login");
    }
    if !state.take(&session.email) {
        return json_error(StatusCode::TOO_MANY_REQUESTS, codes::RATE_LIMITED, "Too many invitations; wait a few minutes");
    }
    let Some(public_url) = super::public_url(&services.config) else {
        return json_error(
            StatusCode::CONFLICT,
            codes::SSO_PRECONDITION,
            "Set WEBAUTHN_RP_ORIGIN before sending invitations",
        );
    };
    if !oidc::mailbox_available(&services.config) || services.config.demo.mode {
        return json_error(
            StatusCode::CONFLICT,
            codes::SSO_PRECONDITION,
            "SSO mailbox sign-in is not configured on this server",
        );
    }
    let providers = match oidc::providers_from_db(&services.server_db, true).await {
        Ok(providers) => providers,
        Err(e) => {
            tracing::error!(error = %e, "Could not read SSO providers for an invitation");
            return json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "SSO provider configuration could not be read",
            );
        }
    };
    if providers.is_empty() {
        return json_error(
            StatusCode::CONFLICT,
            codes::SSO_PRECONDITION,
            "Enable an SSO provider before inviting users",
        );
    }
    let users = match directory_users(&services).await {
        Ok(u) => u,
        Err(e) => return admin::directory_error(e),
    };
    let existing = users.iter().find(|(l, _)| l == &login);
    if existing.is_some_and(|(_, disabled)| *disabled) {
        return json_error(StatusCode::CONFLICT, codes::ACCOUNT_DISABLED, "Enable the user before inviting them");
    }
    if services.db_pool_manager.flags().is_disabled(&login) {
        return json_error(StatusCode::CONFLICT, codes::ACCOUNT_DISABLED, "Enable the user before inviting them");
    }
    match db::server::with_server_db(&services.server_db, {
        let login = login.clone();
        move |c| db::server::get_user_ci(c, &login)
    })
    .await
    {
        Ok(Some(row)) if row.disabled_at.is_some() || row.deletion_pending_at.is_some() => {
            return json_error(StatusCode::CONFLICT, codes::ACCOUNT_DISABLED, "Enable the user before inviting them");
        }
        Ok(_) => {}
        Err(e) => {
            tracing::error!(error = %e, "Could not read a user for an SSO invitation");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    }

    if existing.is_none() {
        let password = admin::one_time_password();
        let input = serde_json::json!({ "op": "add", "username": login, "password": password });
        let created_new = match admin::directory(&services.config, input).await {
            Ok(_) => true,
            Err(ChangeError::Exists) => false,
            Err(e) => return admin::directory_error(e),
        };
        if created_new {
            let (l, hash, by, at) =
                (login.clone(), services.config.user_hash(&login), session.email.clone(), now());
            let hash_for_add = hash.clone();
            if let Err(e) = db::server::with_server_db(&services.server_db, move |c| {
                db::server::add_user(c, &l, &hash_for_add, &by, at)
            })
            .await
            {
                tracing::error!(error = %e, "Could not record the invited user in the server database");
            }
            // The invited user signs in through SSO, not with a temporary
            // password: never force the password-change screen on them.
            let l = login.clone();
            if let Err(e) = db::server::with_server_db(&services.server_db, move |c| {
                db::server::set_must_change(c, &l, &hash, false)
            })
            .await
            {
                tracing::warn!(error = %e, "Could not clear must-change password for invited user");
            }
            services.db_pool_manager.flags().set_disabled(&login, false);
            services.db_pool_manager.flags().set_must_change(&login, false);
        }
    }

    let token = new_invite_token();
    let token_hash = hash_invite_token(&token);
    let id = uuid::Uuid::new_v4().to_string();
    let created_at = now();
    let expires_at = created_at + INVITE_TTL_SECS;
    let (id_db, hash_db, login_db, by_db) = (id.clone(), token_hash.clone(), login.clone(), session.email.clone());
    if let Err(e) = db::server::with_server_db(&services.server_db, move |c| {
        db::server::create_sso_invitation(c, &id_db, &hash_db, &login_db, &by_db, created_at, expires_at)
    })
    .await
    {
        tracing::error!(error = %e, "Could not create the SSO invitation");
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
    }
    let url = format!("{public_url}{INVITE_PATH}?token={token}");
    let sent = match send_invite_email(&services, &session, &login, &url, expires_at).await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, user = %login, "Could not send the SSO invitation email");
            false
        }
    };
    admin::log_action(&services, &session.email, "invite_user", &login).await;
    tracing::info!(admin = %session.email, user = %login, sent, "Administrator invited a user to link SSO");
    no_store_json(
        StatusCode::CREATED,
        serde_json::json!({
            "invitation": {
                "id": id,
                "login": login,
                "createdBy": session.email,
                "createdAt": created_at,
                "expiresAt": expires_at,
                "lastSentAt": created_at,
                "expired": false,
            },
            "sent": sent,
            "inviteUrl": url,
        }),
    )
}

fn view_invitation(i: SsoInvitation, now: i64) -> serde_json::Value {
    serde_json::json!({
        "id": i.id,
        "login": i.login,
        "createdBy": i.created_by,
        "createdAt": i.created_at,
        "expiresAt": i.expires_at,
        "lastSentAt": i.last_sent_at,
        "expired": i.expires_at <= now,
    })
}

/// `GET /api/admin/invitations`: pending invitations.
pub(crate) async fn admin_list_invitations(services: AppServices) -> Response {
    let invitations = match db::server::with_server_db(&services.server_db, db::server::list_sso_invitations).await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(error = %e, "Could not list SSO invitations");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    };
    let now = now();
    let list: Vec<serde_json::Value> = invitations.into_iter().map(|i| view_invitation(i, now)).collect();
    Json(serde_json::json!({ "invitations": list })).into_response()
}

/// `POST /api/admin/invitations/{id}/resend`: rotate the token (the old link
/// stops working), extend the expiry and send it again.
pub(crate) async fn admin_resend_invitation(
    Extension(session): Extension<SessionState>,
    Extension(state): Extension<Arc<AdminState>>,
    services: AppServices,
    Path(id): Path<String>,
) -> Response {
    if !state.take(&session.email) {
        return json_error(StatusCode::TOO_MANY_REQUESTS, codes::RATE_LIMITED, "Too many invitations; wait a few minutes");
    }
    let Some(public_url) = super::public_url(&services.config) else {
        return json_error(
            StatusCode::CONFLICT,
            codes::SSO_PRECONDITION,
            "Set WEBAUTHN_RP_ORIGIN before sending invitations",
        );
    };
    let existing = match db::server::with_server_db(&services.server_db, {
        let id = id.clone();
        move |c| db::server::find_sso_invitation_by_id(c, &id)
    })
    .await
    {
        Ok(Some(i)) if i.accepted_at.is_none() && i.revoked_at.is_none() => i,
        Ok(_) => return json_error(StatusCode::NOT_FOUND, codes::INVITATION_INVALID, "No pending invitation with that id"),
        Err(e) => {
            tracing::error!(error = %e, "Could not read the SSO invitation");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    };
    if let Err(r) = admin::check_target(&services.config, &session, &existing.login) {
        return *r;
    }
    let token = new_invite_token();
    let token_hash = hash_invite_token(&token);
    let created = now();
    let expires_at = created + INVITE_TTL_SECS;
    let (id_db, hash_db) = (id.clone(), token_hash.clone());
    match db::server::with_server_db(&services.server_db, move |c| {
        db::server::rotate_sso_invitation_token(c, &id_db, &hash_db, created, expires_at)
    })
    .await
    {
        Ok(true) => {}
        Ok(false) => return json_error(StatusCode::NOT_FOUND, codes::INVITATION_INVALID, "No pending invitation with that id"),
        Err(e) => {
            tracing::error!(error = %e, "Could not update the SSO invitation");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    }
    let url = format!("{public_url}{INVITE_PATH}?token={token}");
    let sent = match send_invite_email(&services, &session, &existing.login, &url, expires_at).await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, user = %existing.login, "Could not resend the SSO invitation email");
            false
        }
    };
    admin::log_action(&services, &session.email, "resend_invitation", &existing.login).await;
    let invitation = SsoInvitation {
        token_sha256: token_hash,
        last_sent_at: Some(created),
        expires_at,
        ..existing
    };
    no_store_json(
        StatusCode::OK,
        serde_json::json!({
            "invitation": view_invitation(invitation, created),
            "sent": sent,
            "inviteUrl": url,
        }),
    )
}

/// `DELETE /api/admin/invitations/{id}`: revoke a pending invitation.
pub(crate) async fn admin_revoke_invitation(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
) -> Response {
    let existing = match db::server::with_server_db(&services.server_db, {
        let id = id.clone();
        move |c| db::server::find_sso_invitation_by_id(c, &id)
    })
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(error = %e, "Could not read the SSO invitation");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    };
    let (id_db, at) = (id.clone(), now());
    let removed = match db::server::with_server_db(&services.server_db, move |c| {
        db::server::revoke_sso_invitation(c, &id_db, at)
    })
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(error = %e, "Could not revoke the SSO invitation");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred");
        }
    };
    if removed
        && let Some(i) = existing
    {
        admin::log_action(&services, &session.email, "revoke_invitation", &i.login).await;
    }
    Json(serde_json::json!({ "removed": removed })).into_response()
}

// ---- Public invitation info and start --------------------------------------

#[derive(Deserialize)]
pub struct ProviderQuery {
    pub provider: Option<String>,
}

/// `GET /api/auth/invitations/{token}`: whether an invitation link is valid
/// and which login it is for (for the onboarding page).
pub(crate) async fn public_invitation(Path(token): Path<String>, services: AppServices) -> Response {
    let hash = hash_invite_token(&token);
    let invitation = match db::server::with_server_db(&services.server_db, move |c| {
        db::server::find_sso_invitation_by_token_hash(c, &hash)
    })
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, "Could not read an SSO invitation");
            None
        }
    };
    let now = now();
    let body = match invitation {
        None => serde_json::json!({ "valid": false, "reason": "invalid", "login": null }),
        Some(i) if i.revoked_at.is_some() => serde_json::json!({ "valid": false, "reason": "revoked", "login": i.login }),
        Some(i) if i.accepted_at.is_some() => serde_json::json!({ "valid": false, "reason": "used", "login": i.login }),
        Some(i) if i.expires_at <= now => serde_json::json!({ "valid": false, "reason": "expired", "login": i.login }),
        Some(i) => serde_json::json!({ "valid": true, "reason": null, "login": i.login }),
    };
    let mut resp = Json(body).into_response();
    crate::routes::files_share::public_headers(resp.headers_mut());
    resp
}

/// Validate an invitation token for starting OIDC: returns the invitation
/// and its token hash, or the error code for the onboarding page.
async fn valid_invitation(services: &AppServices, token: &str) -> Result<(SsoInvitation, String), &'static str> {
    let hash = hash_invite_token(token);
    let invitation = db::server::with_server_db(&services.server_db, {
        let hash = hash.clone();
        move |c| db::server::find_sso_invitation_by_token_hash(c, &hash)
    })
    .await
    .map_err(|_| "unavailable")?
    .ok_or("invalid")?;
    if invitation.revoked_at.is_some() {
        return Err("revoked");
    }
    if invitation.accepted_at.is_some() {
        return Err("used");
    }
    if invitation.expires_at <= now() {
        return Err("expired");
    }
    Ok((invitation, hash))
}

/// `GET /api/auth/invitations/{token}/start?provider=...`: start the OIDC
/// flow that will link the invited account and sign the user in.
pub(crate) async fn invitation_start(
    Path(token): Path<String>,
    services: AppServices,
    crate::routes::SecureCookies(secure): crate::routes::SecureCookies,
    Query(q): Query<ProviderQuery>,
) -> Response {
    let base = frontend_base(&services.config);
    let encoded_token = query_value(&token);
    let invitation = match valid_invitation(&services, &token).await {
        Ok((invitation, hash)) => (invitation, hash),
        Err(reason) => return redirect(&format!("{base}/onboarding?error={reason}"), vec![]),
    };
    let (invitation, token_hash) = invitation;
    if !oidc::mailbox_available(&services.config) || services.config.demo.mode {
        return redirect(&format!("{base}/onboarding?token={encoded_token}&error=unavailable"), vec![]);
    }
    let providers = oidc::providers_from_db(&services.server_db, true).await.unwrap_or_default();
    let requested = q.provider.as_deref().map(str::trim).filter(|p| !p.is_empty());
    let provider = match requested {
        Some(id) => providers.iter().find(|p| p.id == id).cloned(),
        None if providers.len() == 1 => providers.first().cloned(),
        None => None,
    };
    let Some(provider) = provider else {
        return redirect(
            &format!("{base}/onboarding?token={encoded_token}&error=provider"),
            vec![],
        );
    };
    let discovery = match oidc::discovery(&provider).await {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(provider = %provider.id, error = %e, "OIDC provider discovery failed");
            return redirect(
                &format!("{base}/onboarding?token={encoded_token}&error=unavailable"),
                vec![],
            );
        }
    };
    let (nonce, verifier, challenge) = oidc::new_flow();
    // The raw token is sealed in the state so a failed callback can send the
    // user back to the onboarding page with the still-valid link.
    let extra = format!("{}\t{}\t{}", invitation.id, token_hash, token);
    let Some(state) = oidc::seal_state(&nonce, "invite", &provider.id, &extra) else {
        return redirect(
            &format!("{base}/onboarding?token={encoded_token}&error=failed"),
            vec![],
        );
    };
    let url = oidc::auth_url(&provider, &discovery, &state, &nonce, &challenge, Some(&invitation.login));
    redirect(&url, vec![set_cookie(&nonce, &verifier, secure, STATE_TTL_SECS)])
}

/// Whether the invited login may still be onboarded, and its spelling in the
/// user directory. `Err` is the onboarding page's reason code.
pub(super) async fn active_invited_login(services: &AppServices, login: &str) -> Result<String, &'static str> {
    if services.db_pool_manager.flags().is_disabled(login) {
        return Err("disabled");
    }
    match db::server::with_server_db(&services.server_db, {
        let login = login.to_string();
        move |c| db::server::get_user_ci(c, &login)
    })
    .await
    {
        Ok(Some(user)) if user.disabled_at.is_some() || user.deletion_pending_at.is_some() => return Err("disabled"),
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(error = %e, "OIDC invitation: could not read the invited account");
            return Err("unavailable");
        }
    }
    match crate::users::listing::listed_active_login(&services.config, login).await {
        Ok(Some(listed)) => Ok(listed),
        Ok(None) => Err("disabled"),
        Err(e) => {
            tracing::warn!(error = %e, "OIDC invitation: the user directory could not be read");
            Err("unavailable")
        }
    }
}
