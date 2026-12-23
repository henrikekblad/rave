//! `POST /api/messages/send` (sent at once) and `POST /api/messages/pgp-body`
//! (the body a message will have, for the client to sign or encrypt). Sending
//! itself is `crate::send`, shared with the Outbox, its worker, calendar
//! scheduling and AI agents.

use std::sync::Arc;

use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;
use crate::imap::client::ImapClient;
use crate::mail_transport::MailTransport;
use crate::send::{
    PGP_REQUEST_LIMIT, SendCredentials, SendJob, SendRequest, Sent, body_part, clean_recipients, follow_up_days, load_body_parts, normalize_optional_draft_id,
    refuse_shared_for_agent, resolve_pgp_params, send_and_keep, validate_send_request,
};
use crate::smtp::client::{SendableMessage, SmtpClient};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SendResponse {
    pub status: String,
    pub message_id: String,
}

/// Handler for `POST /api/messages/send`.
///
/// Sends immediately, bypassing the outbox/undo-delay queue. Kept as a
/// direct API primitive; the webmail frontend itself goes through
/// `POST /api/outbox` so sends are undoable and retryable.
pub async fn send_message_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(transport): Extension<Arc<MailTransport>>,
    Extension(smtp_client): Extension<Arc<dyn SmtpClient>>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(mut req): Json<SendRequest>,
) -> Result<Response, AppError> {
    clean_recipients(&mut req);
    validate_send_request(&req)?;
    refuse_shared_for_agent(&session, &db_pool_manager, req.from_identity_id).await?;
    let draft_id = normalize_optional_draft_id(req.draft_id.as_deref())?;

    let pgp = req.pgp.take().map(resolve_pgp_params).transpose()?;
    let follow_up_days = follow_up_days(req.follow_up_days)?;

    // A draft also queued in the Outbox ("Send later") goes only once.
    if let Some(d) = draft_id.clone() {
        let outcome = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            db::outbox::cancel_for_draft(conn, &d)
        })
        .await
        .map_err(AppError::InternalError)?;
        match outcome {
            db::outbox::DraftResend::Sending => {
                return Err(AppError::BadRequest(crate::outbox::DRAFT_IN_FLIGHT.to_string()));
            }
            // The web client sends through the Outbox and is told there; a
            // direct-API caller sees the queue change on its next list.
            db::outbox::DraftResend::Cancelled(_) => {}
        }
    }

    let creds = SendCredentials::for_session(&session);
    let follow_up = follow_up_days.map(|days| (days, req.subject.clone(), req.in_reply_to.clone(), req.references.clone()));
    let job = SendJob {
        to: req.to,
        cc: req.cc,
        bcc: req.bcc,
        subject: req.subject,
        text_body: req.text_body.unwrap_or_default(),
        html_body: req.html_body,
        in_reply_to: req.in_reply_to,
        references: req.references,
        draft_id,
        from_identity_id: req.from_identity_id,
        pgp,
        calendar: None,
        agent: None,
    };

    let Sent { message_id, copy } = send_and_keep(&config, &transport, &smtp_client, &imap_client, &db_pool_manager, &creds, job).await?;

    if let Some((days, subject, in_reply_to, references)) = follow_up {
        let mid = message_id.clone();
        let saved = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            let now = chrono::Utc::now().timestamp();
            let thread = db::messages::compute_thread_id(Some(&mid), in_reply_to.as_deref(), references.as_deref());
            db::follow_up::add_sent(conn, &db::follow_up::SentFollowUp { message_id: &mid, thread_id: thread.as_deref(), subject: &subject, days, sent_at: now, remind_at: now + days * db::follow_up::DAY, copy: copy.as_ref() }, now).map(|_| ())
        })
        .await;
        match saved {
            Ok(()) => db_pool_manager.stats().bump(&session.user_hash, crate::internal_stats::Key::FollowUps),
            Err(e) => tracing::warn!(error = %e, "Follow-up: could not save the reminder"),
        }
    }

    Ok(Json(SendResponse {
        status: "sent".to_string(),
        message_id,
    })
    .into_response())
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PgpBodyResponse {
    /// The message's MIME body (text, HTML, inline images, attachments) in
    /// 7-bit form with CRLF line ends: what the client signs and sends back
    /// as `pgp.signed_part`, or encrypts as the message's content.
    pub part: String,
}

/// Handler for `POST /api/messages/pgp-body`: the body the message of this
/// send request would have, for the client to sign or encrypt (OpenPGP/MIME,
/// RFC 3156: the signature covers these bytes as they are sent).
pub async fn pgp_body_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(mut req): Json<SendRequest>,
) -> Result<Response, AppError> {
    clean_recipients(&mut req);
    validate_send_request(&req)?;
    let draft_id = normalize_optional_draft_id(req.draft_id.as_deref())?;
    let (html_body, attachments) =
        load_body_parts(&db_pool_manager, &session.user_hash, draft_id.as_deref(), req.html_body).await?;
    let message = SendableMessage {
        from: session.email.clone(),
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: String::new(),
        text_body: req.text_body.unwrap_or_default(),
        html_body,
        in_reply_to: None,
        reply_to: None,
        references: None,
        attachments,
        auto_submitted: false,
        filter_forward: false,
        pgp: None,
        calendar: None,
    };
    let part = String::from_utf8(body_part(&message, true).formatted())
        .map_err(|_| AppError::InternalError("the message body is not 7-bit".to_string()))?;
    Ok(Json(PgpBodyResponse { part }).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::post;

    Routes::new()
        // A signed or encrypted message carries its attachments in the request.
        .route(
            "/messages/send",
            post(send_message_handler).layer(axum::extract::DefaultBodyLimit::max(PGP_REQUEST_LIMIT)),
        )
        .demo(Method::POST, Demo::Send)
        .route("/messages/pgp-body", post(pgp_body_handler))
        .authed()
}
