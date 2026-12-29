use std::collections::HashSet;
use std::sync::Arc;
use crate::mail_transport::MailTransportExt;

use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::db::filters::{FilterRule, MessageContext};
use crate::error::AppError;
use crate::filters::{
    CreateBody, ForwardGuard, JUNK_SENDERS_RULE, UpdateBody, Writer, current_rules, forward_message, invalid_filter, open_script, push_sieve_async,
    save_script, sieve_rules_with_tag_ids,
};
use crate::sieve::server_mode;
use crate::imap::client::ImapClient;
use crate::mail_transport::MailTransport;
use crate::smtp::client::{SmtpClient, SmtpCredentials};

/// Owned copy of `MessageContext`'s fields, used to carry a message's
/// filter-matching context into a `with_user_db` closure (which must be
/// `'static`, so it can't hold borrows into the message list).
struct OwnedMessageContext {
    from_address: String,
    from_name: String,
    to_addresses: String,
    cc_addresses: String,
    subject: String,
    body_snippet: String,
    size: u32,
    has_attachments: bool,
    is_reply: bool,
    marked_spam: bool,
}

/// `DELETE /api/filters/{id}?version=`: see [`UpdateBody::version`].
#[derive(Deserialize, Default)]
pub struct DeleteQuery {
    #[serde(default)]
    pub version: Option<String>,
}

/// The rules, where they live (`source`), whether Rave's own rules are
/// handed to the mail server's Sieve too (`sieve_push`, see
/// [`crate::sieve::pushes_filters`]), and whether fetched mail is scanned
/// for spam (`spam_scan`: the editor offers "Marked as spam").
fn rules_response(rules: Vec<FilterRule>, config: &AppConfig, session: &SessionState) -> Response {
    Json(serde_json::json!({
        "rules": rules,
        "source": if server_mode(config) { "sieve" } else { "local" },
        "sieve_push": crate::sieve::pushes_filters(config, &session.imap_endpoint()),
        "spam_scan": crate::fetch::global().is_some_and(|f| f.spam_scan.is_some()),
    }))
    .into_response()
}

/// `GET /api/filters`
pub async fn list_filters_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let rules = current_rules(&config, &session, &db_pool_manager).await?;
    Ok(rules_response(rules, &config, &session))
}

/// `POST /api/filters`
pub async fn create_filter_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<CreateBody>,
) -> Result<Response, AppError> {
    let rule = crate::filters::create_filter(&session, &config, &db_pool_manager, body, Writer::User).await?;
    db_pool_manager.stats().bump(&session.user_hash, crate::internal_stats::Key::FiltersCreated);
    Ok(Json(rule).into_response())
}

/// `PUT /api/filters/{id}`
pub async fn update_filter_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Result<Response, AppError> {
    let rule = crate::filters::update_filter(&session, &config, &db_pool_manager, id, body, Writer::User).await?;
    Ok(Json(rule).into_response())
}

/// `DELETE /api/filters/{id}`
pub async fn delete_filter_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> Result<Response, AppError> {
    crate::filters::delete_filter(&session, &config, &db_pool_manager, id, q.version, Writer::User).await?;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

#[derive(Deserialize)]
pub struct ReorderBody {
    /// Ordered list of filter rule IDs. Rules are assigned priority 0, 1, 2, ... in this order.
    pub ids: Vec<String>,
}

/// `PUT /api/filters/reorder`
pub async fn reorder_filters_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<ReorderBody>,
) -> Result<Response, AppError> {
    if server_mode(&config) {
        let mut s = open_script(&config, &session).await?;
        s.script.reorder(&body.ids).map_err(AppError::BadRequest)?;
        let rules = s.script.rules();
        save_script(s).await?;
        let rules = sieve_rules_with_tag_ids(&db_pool_manager, &session.user_hash, rules).await?;
        return Ok(rules_response(rules, &config, &session));
    }
    let rules = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::filters::reorder_filters(conn, &body.ids)?;
        db::filters::list_filters(conn)
    })
    .await
    .map_err(AppError::from)?;
    push_sieve_async(&config, &session, &db_pool_manager, rules.clone()).await;
    Ok(rules_response(rules, &config, &session))
}

#[derive(Deserialize)]
pub struct JunkSenderBody {
    pub address: String,
    /// true: always file mail from this sender as junk; false: stop doing so.
    pub blocked: bool,
}

/// `POST /api/filters/junk-sender`
///
/// Server-side Sieve mode: add or remove `address` in the "Spam senders" rule, which
/// files mail from its senders into the Junk folder and is kept first in the script.
pub async fn junk_sender_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<JunkSenderBody>,
) -> Result<Response, AppError> {
    if !server_mode(&config) {
        return Err(AppError::BadRequest("Blocking senders needs server-side Sieve (SIEVE_SCRIPT)".to_string())
            .with_code(crate::error::codes::SIEVE_NOT_CONFIGURED));
    }
    let junk_folder = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        Ok::<_, db::DbError>(db::folders::find_folder_by_attribute(conn, "\\Junk").ok().flatten())
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| "Spam".to_string());

    let mut s = open_script(&config, &session).await?;
    let changed = s
        .script
        .set_sender_blocked(JUNK_SENDERS_RULE, &body.address, &junk_folder, body.blocked)
        .map_err(invalid_filter)?;
    if changed {
        save_script(s).await?;
    } else {
        s.close().await;
    }
    Ok(Json(serde_json::json!({ "changed": changed, "rule": JUNK_SENDERS_RULE })).into_response())
}

/// `POST /api/filters/apply`
///
/// Runs all enabled filter rules against every message currently cached in INBOX.
/// Useful after creating or editing rules to apply them retroactively.
/// Returns the number of messages that matched at least one rule.
pub async fn apply_filters_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(transport): Extension<Arc<MailTransport>>,
    Extension(smtp_client): Extension<Arc<dyn SmtpClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let messages = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::messages::list_messages_in_folder(conn, "INBOX")
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Failed to list messages: {e}")))?;

    let creds = session.imap_creds();

    let smtp_creds_opt: Option<SmtpCredentials> = transport
        .smtp_login(
            &config,
            &session.imap_endpoint(),
            Some(&session.smtp_endpoint()),
            &session.email,
            &session.password,
        )
        .await?;

    let server_rules: Option<Vec<FilterRule>> = if server_mode(&config) {
        let s = open_script(&config, &session).await?;
        let rules = s.script.rules();
        s.close().await;
        Some(sieve_rules_with_tag_ids(&db_pool_manager, &session.user_hash, rules).await?)
    } else {
        None
    };

    // "Marked as spam" reads a header the cache does not keep: asked of the
    // server once for the whole inbox's cached messages.
    let uses_spam_mark = match &server_rules {
        Some(rules) => db::filters::uses_marked_spam(rules),
        None => {
            let rules = db::pool::with_user_db(&db_pool_manager, &session.user_hash, db::filters::list_filters).await.unwrap_or_default();
            db::filters::uses_marked_spam(&rules)
        }
    };
    let spam_marked = if uses_spam_mark {
        let uids: Vec<u32> = messages.iter().map(|m| m.uid).collect();
        crate::realtime::idle::marked_spam_uids(imap_client.as_ref(), &creds, "INBOX", &uids).await
    } else {
        HashSet::new()
    };

    let mut applied = 0u32;
    let mut moved = 0u64;
    let mut errors: Vec<String> = Vec::new();
    let mut forward_guard = ForwardGuard::new(&config, &session.email, &session.user_hash);

    'msg: for msg in &messages {
        let owned_ctx = OwnedMessageContext {
            from_address: msg.from_address.clone(),
            from_name: msg.from_name.clone(),
            to_addresses: msg.to_addresses.clone(),
            cc_addresses: msg.cc_addresses.clone(),
            subject: msg.subject.clone(),
            body_snippet: msg.snippet.clone(),
            size: msg.size,
            has_attachments: msg.has_attachments,
            is_reply: msg.in_reply_to.is_some(),
            marked_spam: spam_marked.contains(&msg.uid),
        };
        let server_rules = server_rules.clone();
        let matched = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            let ctx = MessageContext {
                from_address: &owned_ctx.from_address,
                from_name: &owned_ctx.from_name,
                to_addresses: &owned_ctx.to_addresses,
                cc_addresses: &owned_ctx.cc_addresses,
                subject: &owned_ctx.subject,
                body_snippet: &owned_ctx.body_snippet,
                size: owned_ctx.size,
                has_attachments: owned_ctx.has_attachments,
                is_reply: owned_ctx.is_reply,
                marked_spam: owned_ctx.marked_spam,
            };
            match server_rules {
                Some(rules) => Ok(db::filters::matching_rules_in(rules, &ctx)),
                None => db::filters::matching_rules(conn, &ctx),
            }
        })
        .await;
        let matched = match matched {
            Ok(m) => m,
            Err(e) => { errors.push(format!("uid {}: {e}", msg.uid)); continue; }
        };

        if matched.is_empty() {
            continue;
        }
        applied += 1;

        for rule in matched {
            // Save attachments to Files first: a move takes the message away.
            if crate::files::filter_save::saves(&rule)
                && let Some(saver) = crate::files::filter_save::global()
            {
                let o = saver.run_rule(crate::files::filter_save::Mailbox { imap: imap_client.as_ref(), creds: &creds, user: &session.user_hash }, "INBOX", msg.uid, &rule).await;
                if o.quota_full {
                    errors.push(format!("uid {} save to Files: your files are at their quota", msg.uid));
                }
            }
            for action in &rule.actions {
                match action.action_type.as_str() {
                    "mark_read" => {
                        match imap_client.add_flags(&creds, "INBOX", msg.uid, &["\\Seen"]).await {
                            Ok(_) => {
                                let uid = msg.uid;
                                let _ = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                                    db::messages::update_message_flags(conn, "INBOX", uid, "\\Seen")
                                }).await;
                            }
                            Err(e) => errors.push(format!("uid {} mark_read: {e}", msg.uid)),
                        }
                    }
                    "mark_starred" => {
                        match imap_client.add_flags(&creds, "INBOX", msg.uid, &["\\Flagged"]).await {
                            Ok(_) => {
                                let uid = msg.uid;
                                let _ = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                                    db::messages::update_message_flags(conn, "INBOX", uid, "\\Flagged")
                                }).await;
                            }
                            Err(e) => errors.push(format!("uid {} mark_starred: {e}", msg.uid)),
                        }
                    }
                    "move" => {
                        if let Some(ref target) = action.action_value {
                            match imap_client.move_message(&creds, "INBOX", msg.uid, target).await {
                                Ok(_) => {
                                    let uid = msg.uid;
                                    let user = session.user_hash.clone();
                                    let _ = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                                        // Run by hand on mail already there: no new mail where it goes.
                                        crate::webhooks::note_left(conn, &user, "INBOX", &[uid]);
                                        db::messages::delete_message(conn, "INBOX", uid)
                                    }).await;
                                    moved += 1;
                                    continue 'msg;
                                }
                                Err(e) => errors.push(format!("uid {} move: {e}", msg.uid)),
                            }
                        }
                    }
                    "delete" => {
                        match imap_client.move_message(&creds, "INBOX", msg.uid, "Trash").await {
                            Ok(_) => {
                                let uid = msg.uid;
                                let _ = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                                    db::messages::delete_message(conn, "INBOX", uid)
                                }).await;
                                moved += 1;
                                continue 'msg;
                            }
                            Err(e) => errors.push(format!("uid {} delete: {e}", msg.uid)),
                        }
                    }
                    "tag" => {
                        if let Some(ref tag_id) = action.action_value {
                            let tag_id = tag_id.clone();
                            let tag = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
                                db::tags::get_tag(conn, &tag_id)
                            }).await;
                            let ctx = crate::tags::TagCtx {
                                imap_client: imap_client.as_ref(),
                                creds: &creds,
                                db_pool_manager: &db_pool_manager,
                                user_hash: &session.user_hash,
                            };
                            let result = match tag {
                                Ok(Some(tag)) => crate::tags::set_tag_on_messages(ctx, &tag, "INBOX", vec![msg.uid], true).await.map(|_| ()),
                                Ok(None) => Ok(()),
                                Err(e) => Err(String::from(e)),
                            };
                            if let Err(e) = result {
                                errors.push(format!("uid {} tag: {e}", msg.uid));
                            }
                        }
                    }
                    "forward" => {
                        if let (Some(forward_to), Some(smtp_creds)) = (&action.action_value, &smtp_creds_opt) {
                            if !forward_guard.allows(&db_pool_manager, imap_client.as_ref(), &creds, msg.uid, &msg.from_address).await {
                                errors.push(format!("uid {} forward: not forwarded (own address, already forwarded, or demo)", msg.uid));
                                continue;
                            }
                            let fwd = forward_message(&session.email, forward_to, msg);
                            if let Err(e) = smtp_client.send_message(smtp_creds, &fwd).await {
                                errors.push(format!("uid {} forward: {e}", msg.uid));
                            }
                        }
                    }
                    // notify_webhook: new mail only; a run over the inbox is no news.
                    _ => {}
                }
            }
            if rule.stop_processing {
                break;
            }
        }
    }

    db_pool_manager.stats().add(&session.user_hash, crate::internal_stats::Key::FilterMoved, moved);
    Ok(Json(serde_json::json!({ "applied": applied, "errors": errors })).into_response())
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, put};

    Routes::new()
        .route("/filters", get(list_filters_handler).post(create_filter_handler))
        .demo_capped(Method::POST, Demo::Write, "filter_rules", 20)
        .route("/filters/reorder", put(reorder_filters_handler))
        .demo(Method::PUT, Demo::Write)
        .route("/filters/apply", post(apply_filters_handler))
        .demo(Method::POST, Demo::Write)
        .route("/filters/junk-sender", post(junk_sender_handler))
        .demo(Method::POST, Demo::Write)
        .route("/filters/{id}", put(update_filter_handler).delete(delete_filter_handler))
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .authed()
}
