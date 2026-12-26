//! Which mail an agent's tools reach: the folders it sees and the
//! identities it writes as (a shared mailbox's only when its token reaches
//! it, `shared_mailbox::agents`), folder
//! names to the web's encrypted ids, the messages a call names, and reading
//! one message as the web does. The mail tools resolve folders, messages
//! and identities through here only.

use serde_json::{Value, json};

use super::{ToolCtx, ToolError, outcome, user_db, MAX_UIDS};
use crate::db;
use crate::folder_cipher::{FolderCipher, FolderId};
use crate::messages::types::MessageDetailResponse;

pub(super) fn folder_uid_props() -> Value {
    json!({
        "folder": { "type": "string", "description": "Folder name as list_folders or search_mail gives it, e.g. INBOX" },
        "uid": { "type": "integer", "minimum": 1, "description": "The message's UID in that folder" }
    })
}

pub(super) fn uids_schema(extra: Value, required: &[&str]) -> Value {
    let mut props = json!({
        "folder": { "type": "string", "description": "Folder the messages are in (name as list_folders gives it)" },
        "uids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1, "maxItems": MAX_UIDS, "description": "Message UIDs in that folder" }
    });
    if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    let mut req = vec!["folder", "uids"];
    req.extend_from_slice(required);
    json!({ "type": "object", "properties": props, "required": req })
}

pub(super) fn fid(ctx: &ToolCtx, folder: &str) -> FolderId {
    FolderCipher::new(&ctx.session.folder_key).encrypt(folder)
}

pub(super) fn check_uids(uids: &[u32]) -> Result<(), ToolError> {
    if uids.is_empty() {
        return Err("Give at least one uid".into());
    }
    if uids.len() > MAX_UIDS {
        return Err(format!("At most {MAX_UIDS} messages per call").into());
    }
    Ok(())
}

/// Whether an agent sees a folder: the user's own, or one of a shared
/// mailbox its token reaches (`shared_mailbox::agents`: ticked on the token,
/// allowed by an administrator, the user a member). Other shared mailboxes
/// are other people's mail.
pub(super) fn sees_folder(ctx: &ToolCtx, name: &str) -> bool {
    !crate::shared_mailbox::is_shared(name) || ctx.session.agent_reaches(name).is_some()
}

/// Whether an identity is the user's own, not a shared mailbox's.
pub(super) fn own_identity(identity: &db::identities::Identity) -> bool {
    identity.shared_mailbox_id.is_none()
}

/// Whether an agent may write (draft, and with `mail.send` send) as an
/// identity: the user's own, or a shared mailbox's its token reaches where
/// the member may send.
pub(super) fn writes_as(ctx: &ToolCtx, identity: &db::identities::Identity) -> bool {
    match identity.shared_mailbox_id {
        None => true,
        Some(id) => ctx.session.agent.as_deref().is_some_and(|a| a.writes_as(id)),
    }
}

/// The identity a stored draft is from, for an agent saving it again or
/// sending it: one with the draft's From address it writes as
/// ([`writes_as`]). A From of an identity it may not write as (a shared
/// mailbox its token no longer reaches, or the member may only read), or of
/// a shared mailbox that is no longer the user's identity at all (the
/// member removed), is refused rather than left out: without an identity
/// the mail would go from the user's own address instead, past the
/// shared-mailbox checks. None when the address is no identity's and no
/// shared mailbox's.
pub(super) async fn draft_identity(ctx: &ToolCtx, identities: &[db::identities::Identity], from: &str) -> Result<Option<i64>, ToolError> {
    const REFUSED: &str = "This draft is from a shared mailbox's address this agent may not write as (the token no longer reaches \
the mailbox, the user may only read it, or is no longer a member). The user can change or send it in Rave.";
    let from = from.trim().to_lowercase();
    let matching: Vec<&db::identities::Identity> = identities.iter().filter(|i| i.email.trim().to_lowercase() == from).collect();
    if matching.is_empty() {
        let ctx = crate::shared_mailbox::Ctx::from_app(&ctx.services);
        return match crate::shared_mailbox::is_mailbox_address(&ctx, &from).await {
            Ok(false) => Ok(None),
            Ok(true) => Err(REFUSED.into()),
            Err(e) => {
                tracing::warn!(error = %e, "MCP: could not check a draft's From against the shared mailboxes");
                Err("Rave could not check the draft's From address; try again later".into())
            }
        };
    }
    match matching.into_iter().find(|i| writes_as(ctx, i)) {
        Some(i) => Ok(Some(i.id)),
        None => Err(REFUSED.into()),
    }
}

/// An identity an agent may write as ([`writes_as`]).
pub(super) async fn writable_identity(ctx: &ToolCtx, id: Option<i64>) -> Result<(), ToolError> {
    let Some(id) = id else { return Ok(()) };
    match user_db(ctx, move |c| db::identities::get_identity(c, id).map_err(String::from)).await? {
        Some(i) if writes_as(ctx, &i) => Ok(()),
        Some(_) => Err("That address is a shared mailbox's this agent may not write as (the token does not reach the mailbox, \
or the user may only read it). list_accounts gives the addresses the agent may use."
            .into()),
        None => Err("No identity with that id; list_accounts gives the ids".into()),
    }
}

/// The folders an agent sees ([`sees_folder`]): the user's own, and those
/// of the shared mailboxes its token reaches.
pub(super) async fn folders(ctx: &ToolCtx) -> Result<Vec<db::folders::CachedFolder>, ToolError> {
    let mut all = user_db(ctx, |c| db::folders::get_all_folders(c).map_err(String::from)).await?;
    all.retain(|f| sees_folder(ctx, &f.name));
    Ok(all)
}

/// The user's own folders only (their archive, their filters' targets).
pub(super) async fn personal_folders(ctx: &ToolCtx) -> Result<Vec<db::folders::CachedFolder>, ToolError> {
    let mut all = user_db(ctx, |c| db::folders::get_all_folders(c).map_err(String::from)).await?;
    all.retain(|f| !crate::shared_mailbox::is_shared(&f.name));
    Ok(all)
}

pub(super) async fn require_folder(ctx: &ToolCtx, name: &str) -> Result<(), ToolError> {
    if folders(ctx).await?.iter().any(|f| f.name == name) {
        Ok(())
    } else {
        Err(format!("No folder named \"{name}\"; list_folders gives the names").into())
    }
}

/// The message as the web's reading pane gets it (`crate::messages::read`,
/// without the link proxy), from a folder the session may read.
pub(super) async fn message_detail(ctx: &ToolCtx, folder: &str, uid: u32) -> Result<MessageDetailResponse, ToolError> {
    let read = async {
        crate::messages::may_read(&ctx.session, folder)?;
        crate::messages::read(&ctx.session, &ctx.services, None, folder, uid).await
    };
    outcome(read.await).await
}

/// The name of the user's Drafts folder.
pub(super) async fn drafts_folder(ctx: &ToolCtx) -> Result<String, ToolError> {
    user_db(ctx, |c| Ok(db::folders::find_folder_by_attribute(c, "\\Drafts")?.unwrap_or_else(|| "Drafts".into()))).await
}
