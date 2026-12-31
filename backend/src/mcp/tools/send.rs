//! Sending (`mail.send`): an agent's own draft, through the Outbox with a
//! delay the user can still cancel in.

use serde::Deserialize;
use serde_json::json;

use super::mail_draft::stored_bcc;
use super::mail_read::address_list;
use super::mailbox::{draft_identity, drafts_folder, message_detail};
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, user_db, SEND_DELAY_SECS};
use crate::auth::app_tokens::SCOPE_MAIL_SEND;
use crate::db;
use crate::mcp::reply_identity::extract_header;
use crate::messages::types::MessageDetailResponse;

pub(super) const SEND_DRAFT: ToolDef = ToolDef {
    name: "send_draft",
    title: "Send a draft",
    scope: SCOPE_MAIL_SEND,
    needs_login: true,
    read_only: false,
    description: "Send a draft that an agent made with create_draft or draft_reply (by the draft_id they returned) \
and that is still in Drafts, exactly as it is stored there. Drafts the user wrote are never sent by an agent. Only when \
the user has explicitly asked to send it. It goes through Rave's Outbox and waits at least a minute there, so the user \
can still cancel it.",
    schema: || json!({ "type": "object", "properties": { "draft_id": { "type": "string", "description": "The draft's id" } }, "required": ["draft_id"] }),
    run: run!(send_draft),
};

#[derive(Deserialize)]
struct SendArgs {
    draft_id: String,
}

/// A draft Rave saved, by its draft_id (create_draft, draft_reply, or
/// get_message for a draft in Drafts): the id (normalised), its UID in Drafts
/// (None: its last save did not reach the mail server) and whether an agent
/// made it (only such drafts may an agent send).
pub(super) async fn staged_draft(ctx: &ToolCtx, draft_id: &str) -> Result<(String, Option<u32>, bool), ToolError> {
    let id = uuid::Uuid::parse_str(draft_id.trim()).map_err(|_| ToolError::from("Not a draft id"))?.to_string();
    let lookup = id.clone();
    let (staged, made_by) = user_db(ctx, move |c| Ok((db::drafts::get_staging(c, &lookup)?, db::drafts::mcp_token_of(c, &lookup)?))).await?;
    let staged = staged.ok_or_else(|| ToolError::from(NO_SUCH_DRAFT))?;
    Ok((id, staged.imap_uid, made_by.is_some()))
}

/// For the audit log and results: whose draft it is.
pub(super) fn draft_of(by_agent: bool) -> &'static str {
    if by_agent { "agent" } else { "user" }
}

pub(super) const NO_SUCH_DRAFT: &str = "No such draft in Drafts (it may have been sent or discarded)";

/// A draft as Drafts holds it: decoded headers (subject, addresses) as Rave
/// shows them, and the bodies exactly as stored, not the copy made for
/// display (remote images through the image proxy, cid: images pointed at
/// Rave, an invitation's buttons left out). Refused when its text has
/// images (cid:), which only Rave's compose window carries along.
pub(super) async fn stored_draft(ctx: &ToolCtx, drafts: &str, uid: u32, refusal: &'static str) -> Result<(MessageDetailResponse, crate::imap::types::ImapMessageBody), ToolError> {
    let detail = message_detail(ctx, drafts, uid).await?;
    if ctx.session.imap_host.is_empty() {
        return Err(ToolError::from("The mail server is not configured"));
    }
    let creds = crate::messages::build_creds(&ctx.session);
    let stored = ctx
        .services
        .imap_client
        .fetch_body(&creds, drafts, uid)
        .await
        .map_err(|_| ToolError::from("Rave could not read the draft from the mail server"))?;
    let html = stored.text_html.as_deref().filter(|h| !h.trim().is_empty());
    if html.is_some_and(|h| h.to_ascii_lowercase().contains("cid:")) || stored.attachments.iter().any(|x| x.content_id.is_some()) {
        return Err(refusal.into());
    }
    Ok((detail, stored))
}

async fn send_draft(ctx: &ToolCtx, a: SendArgs) -> Result<ToolOutput, ToolError> {
    let (id, uid, by_agent) = staged_draft(ctx, &a.draft_id).await?;
    // An agent sends only drafts agents made; the user sends their own
    // (also those an agent changed with update_draft).
    if !by_agent {
        return Err("This draft was not made by an AI agent. Agents send only drafts made with create_draft or draft_reply; \
the user sends their own drafts from Rave."
            .into());
    }
    let uid = uid.ok_or_else(|| ToolError::from(NO_SUCH_DRAFT))?;
    let identities = user_db(ctx, |c| db::identities::list_identities(c).map_err(String::from)).await?;
    let drafts = drafts_folder(ctx).await?;
    let (detail, stored) = stored_draft(ctx, &drafts, uid, "This draft has images in its text; the user has to send it from Rave").await?;
    let raw = stored.raw_headers.as_str();
    // Set to be signed or encrypted (the user turned PGP on for it): that
    // needs the user's key and passphrase in the browser, so sending it
    // here would send it in the clear.
    if has_header(raw, crate::drafts::DRAFT_PGP_HEADER) {
        return Err("This draft is set to be signed/encrypted with PGP; send it from Rave.".into());
    }
    let html = stored.text_html.as_deref().filter(|h| !h.trim().is_empty());
    // The user's own address, or a shared mailbox's the agent may write as
    // (sending as it is checked again when queued and when it goes); one it
    // may not is refused, not sent from the user's own address.
    let identity = draft_identity(ctx, &identities, &detail.from_address).await?;
    let bcc = stored_bcc(raw);
    let (to, cc) = (address_list(&detail.to_addresses), address_list(&detail.cc_addresses));
    let text = stored.text_plain.clone().unwrap_or_else(|| crate::snippet::body_text(None, html));
    let send_at = (chrono::Utc::now() + chrono::Duration::seconds(SEND_DELAY_SECS)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let req = crate::send::SendRequest {
        to: to.clone(),
        cc: cc.clone(),
        bcc: bcc.clone(),
        subject: detail.subject.clone(),
        text_body: Some(text),
        html_body: html.map(str::to_string),
        in_reply_to: extract_header(raw, "In-Reply-To"),
        references: extract_header(raw, "References"),
        forwarded: extract_header(raw, crate::drafts::DRAFT_FORWARDED_HEADER),
        draft_id: Some(id),
        from_identity_id: identity,
        pgp: None,
        send_at: Some(send_at),
        follow_up_days: None,
    };
    let s = &ctx.services;
    let queued = outcome(crate::outbox::enqueue(&ctx.session, &s.config, &s.outbox_worker_manager, &s.event_bus, &s.db_pool_manager, req).await).await?;
    let data = json!({
        "status": "queued",
        "outbox_id": queued.id,
        "send_after": queued.send_after,
        "note": "It waits in the Outbox until then; the user can still cancel it there.",
    });
    // The audit log: where it went (addresses only), never the body.
    let recipients: Vec<String> = to.iter().chain(&cc).chain(&bcc).map(|r| bare_address(r)).collect();
    let audit = json!({
        "recipients": recipients,
        "subject": cut(&detail.subject, 80).0,
        "outbox_id": queued.id,
    });
    Ok(ToolOutput { text: data.to_string(), count: Some(1), detail: Some(audit) })
}

/// Whether a raw header block has a header, whatever its value (empty too).
fn has_header(raw_headers: &str, name: &str) -> bool {
    raw_headers.lines().any(|line| line.split_once(':').is_some_and(|(key, _)| key.trim_end().eq_ignore_ascii_case(name)))
}

/// `Name <a@example.com>` → `a@example.com`.
fn bare_address(r: &str) -> String {
    match r.trim().parse::<lettre::message::Mailbox>() {
        Ok(m) => m.email.to_string(),
        Err(_) => r.trim().to_string(),
    }
}
