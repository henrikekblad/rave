//! Answering invitations (`calendar.write`): an event in a connected
//! calendar (rave-calendar-app's `calendar::events::respond`) or an
//! invitation mail (`messages::invite::reply`, the mail side). The other
//! calendar tools are rave-mcp's (`tools::events`, `tools::calendars`).

use serde::Deserialize;
use serde_json::json;

use super::mailbox::fid;
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, outcome};
use crate::auth::app_tokens::{SCOPE_CALENDAR_WRITE, SCOPE_MAIL_SEND};
use crate::calendar::events;

pub(super) const RESPOND_TO_INVITATION: ToolDef = ToolDef {
    name: "respond_to_invitation",
    title: "Answer an invitation",
    scope: SCOPE_CALENDAR_WRITE,
    needs_login: true,
    read_only: false,
    description: "Accept, tentatively accept or decline a meeting invitation, as Rave's invitation card does: either an \
event in a connected calendar (event_id from list_events) or an invitation mail (folder and uid). The organizer is told \
the answer (by their calendar server, or by a reply mail). A reply mail is a send: it also needs the scope mail.send, \
counts against the send limit, and is refused when the invitation's organizer did not send the mail.",
    schema: || {
        json!({ "type": "object", "properties": {
            "response": { "type": "string", "enum": ["accepted", "tentative", "declined"] },
            "event_id": { "type": "string" },
            "folder": { "type": "string" },
            "uid": { "type": "integer", "minimum": 1 }
        }, "required": ["response"] })
    },
    run: run!(respond),
};

#[derive(Deserialize)]
struct RespondArgs {
    response: String,
    event_id: Option<String>,
    folder: Option<String>,
    uid: Option<u32>,
}

/// What an answer that goes by mail must pass: it is a send, so it needs
/// `mail.send` (beyond `calendar.write`) and counts against the send limit.
/// Answers through a calendar's own API do not.
fn mail_gate(ctx: &ToolCtx) -> crate::messages::invite::MailGate {
    let (scope, token_id, mcp) = (ctx.token.scope.clone(), ctx.token.id.clone(), std::sync::Arc::clone(&ctx.services.mcp));
    crate::messages::invite::MailGate(std::sync::Arc::new(move || {
        if !crate::auth::app_tokens::has_scope(&scope, SCOPE_MAIL_SEND) {
            return Err("This invitation is answered by mailing the organizer, which needs the scope mail.send as well \
(this token does not have it). The user can answer it in Rave, or create a token with mail.send."
                .to_string());
        }
        mcp.take_send(&token_id)
    }))
}

async fn respond(ctx: &ToolCtx, a: RespondArgs) -> Result<ToolOutput, ToolError> {
    let response = a.response.trim().to_lowercase();
    if !matches!(response.as_str(), "accepted" | "tentative" | "declined") {
        return Err("response must be accepted, tentative or declined".into());
    }
    let gate = mail_gate(ctx);
    let v = match (a.event_id, a.folder, a.uid) {
        (Some(id), None, None) => outcome(events::respond(&ctx.services.base(), &ctx.session, Some(&gate), &id, &response).await).await?,
        (None, Some(folder), Some(uid)) => {
            let body = crate::messages::invite::ReplyBody { response: response.to_uppercase(), calendar: None };
            outcome(crate::messages::invite::reply(&ctx.services, &ctx.session, Some(&gate), &fid(ctx, &folder), uid, body).await).await?
        }
        _ => return Err("Give either event_id, or folder and uid of the invitation mail".into()),
    };
    let audit = json!({ "organizer": v["organizer"], "via": v["via"] });
    Ok(ToolOutput { text: json!({ "status": "answered", "response": response, "via": v["via"] }).to_string(), count: Some(1), detail: Some(audit) })
}

