//! Drafts (`mail.draft`): new drafts and replies, changing and deleting
//! them. Drafts land in the Drafts folder for the user to review; nothing
//! here sends.

use serde::Deserialize;
use serde_json::{Value, json};

use super::mail_organize::bulk_move;
use super::mail_read::{address_list, body_text};
use super::mailbox::{draft_identity, drafts_folder, folder_uid_props, message_detail, own_identity, writable_identity, writes_as};
use super::send::{NO_SUCH_DRAFT, draft_of, staged_draft, stored_draft};
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, user_db, AUDIT_NAME_CHARS};
use crate::auth::app_tokens::SCOPE_MAIL_DRAFT;
use crate::db;
use crate::mcp::reply_identity::{ReplyAccount, extract_header, reply_identity_id};
use crate::messages::types::AddressEntry;

pub(super) const CREATE_DRAFT: ToolDef = ToolDef {
    name: "create_draft",
    title: "Create a draft",
    scope: SCOPE_MAIL_DRAFT,
    needs_login: true,
    read_only: false,
    description: "Write a new message as a draft in the Drafts folder, for the user to review and send from Rave. \
Never sends. A plain-text body, or HTML (sanitized: no scripts, forms or style sheets; links and images only http(s) and \
mailto) with the plain text made from it unless body is given too. Attachments: files from the user's mail or small \
inline files. From is the given identity (list_accounts), else the default one. Returns the draft_id.",
    schema: || {
        json!({ "type": "object", "properties": {
            "to": addresses_schema("Recipients, e.g. \"anna@example.com\" or \"Anna <anna@example.com>\""),
            "cc": addresses_schema("Cc recipients"),
            "bcc": addresses_schema("Bcc recipients"),
            "subject": { "type": "string" },
            "body": { "type": "string", "description": "Plain text (with html: the plain-text version; left out, made from the HTML)" },
            "html": { "type": "string", "description": "The body as HTML (optional)" },
            "attachments": super::draft_parts::attachments_schema(),
            "from_identity_id": { "type": "integer", "description": "Identity id from list_accounts" }
        }, "required": ["to", "subject"] })
    },
    run: run!(create_draft),
};

pub(super) const DRAFT_REPLY: ToolDef = ToolDef {
    name: "draft_reply",
    title: "Draft a reply",
    scope: SCOPE_MAIL_DRAFT,
    needs_login: true,
    read_only: false,
    description: "Write a reply to a message as a draft in Drafts, as Rave's Reply (or Reply all) would: the sender as \
recipient, Re: subject, threading headers, the original quoted below your text, and From the identity Rave would pick for \
the reply. Never sends. A plain-text body, or HTML (sanitized as for create_draft; the quote then comes as HTML too). \
Attachments as for create_draft; forward_attachments also puts the original's attachments on the reply (needs mail.read). \
Returns the draft_id.",
    schema: || {
        let mut p = folder_uid_props();
        p["body"] = json!({ "type": "string", "description": "Your reply, plain text (the quote is added below it); with html, its plain-text version (left out, made from the HTML)" });
        p["html"] = json!({ "type": "string", "description": "Your reply as HTML (optional; the quote is added below it)" });
        p["attachments"] = super::draft_parts::attachments_schema();
        p["forward_attachments"] = json!({ "type": "boolean", "default": false, "description": "Attach the original's attachments, as a forward would (needs mail.read)" });
        p["reply_all"] = json!({ "type": "boolean", "default": false, "description": "Also to everyone in To and Cc" });
        p["from_identity_id"] = json!({ "type": "integer", "description": "Override the identity Rave picks" });
        json!({ "type": "object", "properties": p, "required": ["folder", "uid"] })
    },
    run: run!(draft_reply),
};

pub(super) const UPDATE_DRAFT: ToolDef = ToolDef {
    name: "update_draft",
    title: "Change a draft",
    scope: SCOPE_MAIL_DRAFT,
    needs_login: true,
    read_only: false,
    description: "Change a draft in Drafts by its draft_id (from create_draft, draft_reply, or get_message and \
search_mail for a draft Rave saved): an agent's draft or one the user wrote. Changing the user's draft leaves it theirs: \
only the user sends it (send_draft takes only agents' drafts). On a draft the user wrote only subject, body/html and \
attachments change: to, cc, bcc and from_identity_id are refused (the user changes those in Rave). If the user has the draft open in Rave's compose window, \
their next save there replaces your change. Give only the fields to change; the rest stay as the draft has them, the reply's \
threading headers too. body and html are the whole text together: giving either replaces the text, the quote draft_reply \
put below it included (get_message shows the current text), and body alone makes the draft plain text. attachments \
replaces the draft's files (an empty list removes them all); with keep_attachments true the files given are added to those \
it has. The draft_id stays the same, so send_draft still takes it. Never sends.",
    schema: || {
        json!({ "type": "object", "properties": {
            "draft_id": { "type": "string", "description": "The draft's id (create_draft, draft_reply, get_message or search_mail give it)" },
            "to": addresses_schema("New recipients (replace the draft's)"),
            "cc": addresses_schema("New Cc recipients (replace the draft's)"),
            "bcc": addresses_schema("New Bcc recipients (replace the draft's)"),
            "subject": { "type": "string" },
            "body": { "type": "string", "description": "The new text, plain (with html: its plain-text version; left out, made from the HTML)" },
            "html": { "type": "string", "description": "The new text as HTML (sanitized as for create_draft)" },
            "attachments": super::draft_parts::attachments_schema(),
            "keep_attachments": { "type": "boolean", "default": false, "description": "Add the attachments given to the draft's files instead of replacing them" },
            "from_identity_id": { "type": "integer", "description": "Identity id from list_accounts" }
        }, "required": ["draft_id"] })
    },
    run: run!(update_draft),
};

pub(super) const DELETE_DRAFT: ToolDef = ToolDef {
    name: "delete_draft",
    title: "Discard a draft",
    scope: SCOPE_MAIL_DRAFT,
    needs_login: true,
    read_only: false,
    description: "Discard a draft in Drafts by its draft_id. An agent's draft is removed with its files as Rave's \
Discard does (not moved to Trash). A draft the user wrote is moved to Trash instead, where the user can get it back. \
Only when the user has asked for it or the draft is your own.",
    schema: || json!({ "type": "object", "properties": { "draft_id": { "type": "string", "description": "The draft's id" } }, "required": ["draft_id"] }),
    run: run!(delete_draft),
};

/// Most recipients of a draft (To, Cc and Bcc together).
const MAX_RECIPIENTS: usize = 50;

/// Longest draft body an agent may write.
const MAX_DRAFT_BODY: usize = 100_000;

fn addresses_schema(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": what })
}

fn check_addresses(list: &[String]) -> Result<(), ToolError> {
    for a in list {
        if a.trim().parse::<lettre::message::Mailbox>().is_err() {
            return Err(ToolError::quoting("Not an address:", json!({ "address": a })));
        }
    }
    Ok(())
}

struct NewDraft {
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
    subject: String,
    body: String,
    /// Sanitized already (`super::draft_parts::clean_html`).
    html: Option<String>,
    /// Checked already (`super::draft_parts::collect`).
    files: Vec<crate::drafts::attachments::NewDraftFile>,
    in_reply_to: Option<String>,
    references: Option<String>,
    identity: Option<i64>,
}

/// The plain text and sanitized HTML of an agent's body: `body`, `html` or both.
fn draft_bodies(body: Option<String>, html: Option<String>) -> Result<(String, Option<String>), ToolError> {
    let html = html.filter(|h| !h.trim().is_empty()).map(|h| super::draft_parts::clean_html(&h)).transpose()?;
    let text = match (body, &html) {
        (Some(b), _) if !b.trim().is_empty() => b,
        (_, Some(h)) => crate::snippet::body_text(None, Some(h)),
        _ => return Err("Give the body (plain text) or html".into()),
    };
    Ok((text, html))
}

/// Where `save_draft` writes: a new draft, or an agent's draft it replaces
/// under the same id (update_draft).
enum Target {
    New,
    /// `drop_files`: the draft's files to take off once the new version is
    /// saved; `read_uid`: where the copy changed was read (saved only if the
    /// draft is still there).
    Existing { id: uuid::Uuid, drop_files: Vec<db::drafts::DraftAttachment>, read_uid: u32 },
}

/// Save with `crate::drafts::save`, as the compose window's autosave
/// does (the new version appended, the old one removed); the draft id and
/// Drafts folder.
async fn save_draft(ctx: &ToolCtx, d: NewDraft, target: Target) -> Result<(String, Value), ToolError> {
    writable_identity(ctx, d.identity).await?;
    check_addresses(&d.to)?;
    check_addresses(&d.cc)?;
    check_addresses(&d.bcc)?;
    if d.to.len() + d.cc.len() + d.bcc.len() > MAX_RECIPIENTS {
        return Err(format!("At most {MAX_RECIPIENTS} recipients").into());
    }
    if d.body.chars().count() > MAX_DRAFT_BODY {
        return Err(format!("The body may be at most {MAX_DRAFT_BODY} characters").into());
    }
    if d.subject.chars().count() > 900 || d.subject.contains(['\r', '\n']) {
        return Err("The subject is too long or has line breaks".into());
    }
    // The identity named, else the default one (as a new compose window).
    let identity = match d.identity {
        Some(id) => Some(id),
        None => user_db(ctx, |c| Ok(db::identities::list_identities(c)?.into_iter().find(|i| i.is_default).map(|i| i.id))).await?,
    };
    let (draft_uuid, drop_files, read_uid) = match target {
        Target::New => (uuid::Uuid::new_v4(), None, None),
        Target::Existing { id, drop_files, read_uid } => (id, Some(drop_files), Some(read_uid)),
    };
    let uuid = draft_uuid.to_string();
    // A draft's files from before this call: those a failed save leaves alone.
    let before: Vec<String> = match &drop_files {
        Some(_) if !d.files.is_empty() => {
            let id = uuid.clone();
            user_db(ctx, move |c| db::drafts::get_draft_attachments(c, &id).map_err(String::from)).await?.into_iter().map(|f| f.id).collect()
        }
        _ => Vec::new(),
    };
    let new_draft = drop_files.is_none();
    // The files first, as the compose window puts them on a draft (it saves
    // after): a draft is never there without the files it was made with.
    let attachments = d.files.len();
    let files_size: usize = d.files.iter().map(|f| f.data.len()).sum();
    if !d.files.is_empty() {
        let s = &ctx.services;
        if let Err(e) = crate::drafts::attachments::stage_files(&s.config, &s.db_pool_manager, &ctx.session.user_hash, draft_uuid, d.files).await {
            tracing::warn!(error = %e, "MCP: could not put the files on a draft");
            undo_files(ctx, draft_uuid, new_draft, &before).await;
            return Err("Rave could not store the attachments".into());
        }
    }
    let req = crate::drafts::SaveDraftRequest {
        to: d.to.join(", "),
        cc: d.cc.join(", "),
        bcc: d.bcc.join(", "),
        subject: d.subject,
        text_body: d.body,
        html_body: d.html,
        in_reply_to: d.in_reply_to,
        references: d.references,
        from_identity_id: identity,
        pgp: None,
        forwarded: None,
    };
    let saved = match read_uid {
        None => crate::drafts::save(&ctx.session, &ctx.services, &uuid, req).await,
        Some(read_uid) => match crate::drafts::save_if_at(&ctx.session, &ctx.services, &uuid, req, read_uid).await {
            Ok(Some(saved)) => Ok(saved),
            Ok(None) => {
                if attachments > 0 {
                    undo_files(ctx, draft_uuid, new_draft, &before).await;
                }
                return Err("The draft was saved again while you changed it (the user may be editing it in Rave); nothing was \
changed. Read it again with get_message and give your change once more."
                    .into());
            }
            Err(e) => Err(e),
        },
    };
    let saved = match outcome(saved).await {
        Ok(saved) => saved,
        Err(e) => {
            if attachments > 0 {
                undo_files(ctx, draft_uuid, new_draft, &before).await;
            }
            return Err(e);
        }
    };
    match drop_files {
        // Only drafts an agent made can be sent by an agent (send_draft).
        None => {
            let (draft, token_id) = (uuid.clone(), ctx.token.id.clone());
            user_db(ctx, move |c| db::drafts::set_mcp_token(c, &draft, &token_id).map_err(String::from)).await?;
        }
        // The files the new version no longer has.
        Some(files) => remove_files(ctx, files).await,
    }
    let drafts = drafts_folder(ctx).await?;
    let mut out = json!({ "draft_id": uuid, "folder": drafts, "uid": saved.uid, "from_identity_id": identity });
    if attachments > 0 {
        out["attachments"] = json!(attachments);
        out["attachments_bytes"] = json!(files_size);
    }
    Ok((uuid.clone(), out))
}

/// Files put on a draft whose save then failed: gone again (the staging row,
/// so its file rows, and the files).
async fn discard_files(ctx: &ToolCtx, draft_uuid: uuid::Uuid) {
    let id = draft_uuid.to_string();
    let _ = user_db(ctx, move |c| db::drafts::delete_staging(c, &id).map_err(String::from)).await;
    if let Ok(dir) = crate::drafts::paths::attachment_dir(&ctx.services.config.data_dir, &ctx.session.user_hash, draft_uuid)
        && let Err(e) = tokio::fs::remove_dir_all(&dir).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, "MCP: could not remove a failed draft's files");
    }
}

/// Files put on a draft in a call whose save then failed, gone again: a new
/// draft's staging row with them, an existing draft's new files only (those
/// not in `before`).
async fn undo_files(ctx: &ToolCtx, draft_uuid: uuid::Uuid, new_draft: bool, before: &[String]) {
    if new_draft {
        return discard_files(ctx, draft_uuid).await;
    }
    let id = draft_uuid.to_string();
    if let Ok(files) = user_db(ctx, move |c| db::drafts::get_draft_attachments(c, &id).map_err(String::from)).await {
        remove_files(ctx, files.into_iter().filter(|f| !before.contains(&f.id)).collect()).await;
    }
}

/// Some of a draft's files off it (their rows, then the files on disk), as
/// the compose window's remove does.
async fn remove_files(ctx: &ToolCtx, files: Vec<db::drafts::DraftAttachment>) {
    if files.is_empty() {
        return;
    }
    let ids: Vec<String> = files.iter().map(|f| f.id.clone()).collect();
    let removed = user_db(ctx, move |c| ids.iter().try_for_each(|id| db::drafts::delete_draft_attachment(c, id).map(|_| ())).map_err(String::from)).await;
    if removed.is_err() {
        tracing::warn!("MCP: could not take files off a draft");
        return;
    }
    for f in files {
        if let Err(e) = tokio::fs::remove_file(&f.file_path).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = %e, "MCP: could not remove a draft's file");
        }
    }
}

#[derive(Deserialize)]
struct CreateDraftArgs {
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    subject: String,
    body: Option<String>,
    html: Option<String>,
    #[serde(default)]
    attachments: Vec<super::draft_parts::AttachmentArg>,
    from_identity_id: Option<i64>,
}

async fn create_draft(ctx: &ToolCtx, a: CreateDraftArgs) -> Result<ToolOutput, ToolError> {
    if a.to.is_empty() && a.cc.is_empty() && a.bcc.is_empty() {
        return Err("Give at least one recipient".into());
    }
    let (body, html) = draft_bodies(a.body, a.html)?;
    let files = super::draft_parts::collect(ctx, None, a.attachments).await?;
    let (_, saved) = save_draft(
        ctx,
        NewDraft {
            to: a.to,
            cc: a.cc,
            bcc: a.bcc,
            subject: a.subject,
            body,
            html,
            files,
            in_reply_to: None,
            references: None,
            identity: a.from_identity_id,
        },
        Target::New,
    )
    .await?;
    Ok(ToolOutput {
        text: format!("Draft saved in Drafts for the user to review; nothing was sent.\n{saved}"),
        count: Some(1),
        detail: None,
    })
}

#[derive(Deserialize)]
struct ReplyArgs {
    folder: String,
    uid: u32,
    body: Option<String>,
    html: Option<String>,
    #[serde(default)]
    attachments: Vec<super::draft_parts::AttachmentArg>,
    #[serde(default)]
    forward_attachments: bool,
    #[serde(default)]
    reply_all: bool,
    from_identity_id: Option<i64>,
}

/// "Re: " unless it starts with one (as the web's `buildReplySubject`).
fn reply_subject(subject: &str) -> String {
    let lower = subject.to_lowercase();
    if lower.starts_with("re:") && subject[3..].starts_with(char::is_whitespace) {
        subject.to_string()
    } else {
        format!("Re: {subject}")
    }
}

/// The original quoted below the reply (the web's `buildReplyQuoteText`, in English).
fn quote(text: &str, from: &str, date: &str) -> String {
    let (text, truncated) = cut(text, 20_000);
    let mut out = format!("On {date}, {from} wrote:\n");
    for line in text.split('\n') {
        out.push_str("> ");
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
        out.push('\n');
    }
    if truncated {
        out.push_str("> […]\n");
    }
    out
}

async fn draft_reply(ctx: &ToolCtx, a: ReplyArgs) -> Result<ToolOutput, ToolError> {
    let (text, html) = draft_bodies(a.body, a.html)?;
    let detail = message_detail(ctx, &a.folder, a.uid).await?;
    let raw = detail.raw_headers.clone();
    let from = detail.from_address.clone();
    if from.is_empty() {
        return Err("The message has no sender to reply to".into());
    }
    let to_list = address_list(&detail.to_addresses);
    let cc_list = address_list(&detail.cc_addresses);
    let (identities, accounts) =
        user_db(ctx, |c| Ok((db::identities::list_identities(c)?, db::fetch_accounts::list_accounts(c)?))).await?;

    let mut recipients = to_list.clone();
    recipients.extend(cc_list.iter().cloned());
    let accounts: Vec<ReplyAccount> = accounts.into_iter().map(|a| ReplyAccount { id: a.id, name: a.name, username: a.username }).collect();
    // Mail in a shared mailbox the agent may write as is answered as the
    // mailbox (the web's step 0): its address the mail was sent to, else its
    // first. Otherwise one of the user's own addresses, never a shared one.
    let mailbox = crate::shared_mailbox::root_of(&a.folder).map(|r| r.mailbox_id);
    let theirs: Vec<_> = identities.iter().filter(|i| mailbox.is_some() && i.shared_mailbox_id == mailbox && writes_as(ctx, i)).collect();
    let lowered: Vec<String> = recipients.iter().map(|r| r.trim().to_lowercase()).collect();
    let picked = match theirs.iter().find(|i| lowered.contains(&i.email.trim().to_lowercase())).or(theirs.first()) {
        Some(i) => Some(i.id),
        None => {
            let personal: Vec<_> = identities.iter().filter(|i| own_identity(i)).cloned().collect();
            reply_identity_id(&recipients, Some(&raw), detail.fetched_from.as_deref(), &personal, &accounts)
        }
    };
    let identity = a.from_identity_id.or(picked);

    // Reply all: everyone else in To and Cc, without the user's own addresses or the sender.
    let cc = if a.reply_all {
        let mut own: Vec<String> = identities.iter().map(|i| i.email.to_lowercase()).collect();
        own.push(ctx.session.email.to_lowercase());
        own.push(from.to_lowercase());
        let mut seen = std::collections::HashSet::new();
        recipients.into_iter().filter(|r| !own.contains(&r.to_lowercase()) && seen.insert(r.to_lowercase())).collect()
    } else {
        Vec::new()
    };
    let message_id = extract_header(&raw, "Message-ID");
    let refs = extract_header(&raw, "References");
    // Headers of the reply: a line break or other control character in them
    // would start a header of the sender's choosing.
    if [&message_id, &refs].iter().any(|h| h.as_deref().is_some_and(|v| v.chars().any(char::is_control) || v.len() > 8000)) {
        return Err("The message's Message-ID or References header is malformed (control characters); the user can reply to it in Rave".into());
    }
    let references = match (refs, &message_id) {
        (Some(refs), Some(id)) => Some(format!("{refs} {id}")),
        (None, Some(id)) => Some(id.clone()),
        (refs, None) => refs,
    };
    let date = detail.date.as_str();
    let original = body_text(&detail);
    let body = format!("{}\n\n{}", text.trim_end(), quote(&original, &from, date));
    let html = html.map(|h| format!("{h}{}", super::draft_parts::quote_html(&original, &from, date)));
    let forward = a.forward_attachments.then_some((a.folder.as_str(), a.uid, &detail));
    let files = super::draft_parts::collect(ctx, forward, a.attachments).await?;
    let (_, saved) = save_draft(
        ctx,
        NewDraft {
            to: vec![from],
            cc,
            bcc: Vec::new(),
            subject: reply_subject(&detail.subject),
            body,
            html,
            files,
            in_reply_to: message_id,
            references,
            identity,
        },
        Target::New,
    )
    .await?;
    Ok(ToolOutput { text: format!("Reply draft saved in Drafts for the user to review; nothing was sent.\n{saved}"), count: Some(1), detail: None })
}

#[derive(Deserialize)]
struct UpdateDraftArgs {
    draft_id: String,
    to: Option<Vec<String>>,
    cc: Option<Vec<String>>,
    bcc: Option<Vec<String>>,
    subject: Option<String>,
    body: Option<String>,
    html: Option<String>,
    attachments: Option<Vec<super::draft_parts::AttachmentArg>>,
    #[serde(default)]
    keep_attachments: bool,
    from_identity_id: Option<i64>,
}

/// A stored draft's Bcc, as `Name <address>` (quoted as needed): parsed as
/// a mail header, so a quoted name with a comma stays one mailbox, encoded
/// names are decoded and groups give their members.
pub(super) fn stored_bcc(raw_headers: &str) -> Vec<String> {
    let Some(parsed) = mail_parser::MessageParser::default().parse_headers(raw_headers.as_bytes()) else { return Vec::new() };
    let Some(bcc) = parsed.bcc() else { return Vec::new() };
    bcc.iter()
        .filter_map(|a| {
            let address = a.address()?.trim();
            let name = a.name().map(str::trim).filter(|n| !n.is_empty());
            Some(match (name, address.parse::<lettre::Address>()) {
                (Some(n), Ok(addr)) => lettre::message::Mailbox::new(Some(n.to_string()), addr).to_string(),
                _ => address.to_string(),
            })
        })
        .filter(|a| !a.is_empty())
        .collect()
}

/// Addresses as `get_message` decodes them, as `Name <address>` (quoted as needed).
fn mailbox_list(list: &[AddressEntry]) -> Vec<String> {
    list.iter()
        .map(|x| {
            let address = x.address.as_str();
            let name = x.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
            match (name, address.parse::<lettre::Address>()) {
                (Some(n), Ok(addr)) => lettre::message::Mailbox::new(Some(n.to_string()), addr).to_string(),
                _ => address.to_string(),
            }
        })
        .collect()
}

/// What update_draft never changes on a draft the user wrote.
const USER_DRAFT_FIXED: [&str; 4] = ["to", "cc", "bcc", "from_identity_id"];

async fn update_draft(ctx: &ToolCtx, a: UpdateDraftArgs) -> Result<ToolOutput, ToolError> {
    // What is to change, by name (for the audit log; never the values).
    let changed: Vec<&str> = [
        ("to", a.to.is_some()),
        ("cc", a.cc.is_some()),
        ("bcc", a.bcc.is_some()),
        ("subject", a.subject.is_some()),
        ("body", a.body.is_some() || a.html.is_some()),
        ("attachments", a.attachments.is_some()),
        ("from_identity_id", a.from_identity_id.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, given)| given.then_some(name))
    .collect();
    if changed.is_empty() {
        return Err("Give at least one field to change (to, cc, bcc, subject, body, html, attachments, from_identity_id)".into());
    }
    // The user's drafts too; saving one leaves it the user's (it is not
    // marked as an agent's), so send_draft still refuses it.
    let (id, uid, by_agent) = staged_draft(ctx, &a.draft_id).await?;
    // Who a user's draft goes to and from stays the user's choice: an agent
    // may change its text, subject and files, which the user reads before
    // sending, but a Bcc or a changed address is easy to miss.
    if !by_agent {
        let refused: Vec<&str> = USER_DRAFT_FIXED.iter().copied().filter(|f| changed.contains(f)).collect();
        if !refused.is_empty() {
            return Err(format!(
                "This draft was written by the user: agents may change its subject, text and attachments, but not who it goes to or \
is from ({} refused). Leave those out, or ask the user to change them in Rave.",
                refused.join(", ")
            )
            .into());
        }
    }
    let uid = uid.ok_or_else(|| ToolError::from(NO_SUCH_DRAFT))?;
    let drafts = drafts_folder(ctx).await?;
    let (detail, stored) = stored_draft(ctx, &drafts, uid, "This draft has images in its text; the user has to change it in Rave").await?;
    let raw = stored.raw_headers.as_str();

    // The text: the new one, else as stored.
    let (body, html) = if a.body.is_some() || a.html.is_some() {
        draft_bodies(a.body, a.html)?
    } else {
        let html = stored.text_html.clone().filter(|h| !h.trim().is_empty());
        let text = stored.text_plain.clone().unwrap_or_else(|| crate::snippet::body_text(None, html.as_deref()));
        (text, html)
    };
    let to = a.to.unwrap_or_else(|| mailbox_list(&detail.to_addresses));
    let cc = a.cc.unwrap_or_else(|| mailbox_list(&detail.cc_addresses));
    let bcc = a.bcc.unwrap_or_else(|| stored_bcc(raw));
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err("A draft keeps at least one recipient".into());
    }
    let subject = a.subject.unwrap_or_else(|| detail.subject.clone());
    // The reply's threading, as the draft has it.
    let (in_reply_to, references) = (extract_header(raw, "In-Reply-To"), extract_header(raw, "References"));
    if [&in_reply_to, &references].iter().any(|h| h.as_deref().is_some_and(|v| v.chars().any(char::is_control) || v.len() > 8000)) {
        return Err("The draft's In-Reply-To or References header is malformed; the user can change it in Rave".into());
    }
    // From: the identity named, else the one the draft is from.
    writable_identity(ctx, a.from_identity_id).await?;
    let identity = match a.from_identity_id {
        Some(id) => Some(id),
        None => draft_identity(ctx, &user_db(ctx, |c| db::identities::list_identities(c).map_err(String::from)).await?, &detail.from_address).await?,
    };

    // The files: those given replace the draft's, or with keep_attachments join them.
    let lookup = id.clone();
    let current = user_db(ctx, move |c| db::drafts::get_draft_attachments(c, &lookup).map_err(String::from)).await?;
    let (files, drop_files) = match a.attachments {
        None => (Vec::new(), Vec::new()),
        Some(list) => {
            let files = super::draft_parts::collect(ctx, None, list).await?;
            if a.keep_attachments {
                if current.len() + files.len() > super::draft_parts::MAX_ATTACHMENTS {
                    return Err(format!("At most {} attachments (the draft's own included)", super::draft_parts::MAX_ATTACHMENTS).into());
                }
                let total = current.iter().map(|f| f.size.max(0) as usize).sum::<usize>() + files.iter().map(|f| f.data.len()).sum::<usize>();
                if total > super::draft_parts::MAX_FILES_TOTAL {
                    return Err(format!(
                        "The attachments may be at most {} MB together (the draft's own included)",
                        super::draft_parts::MAX_FILES_TOTAL / (1024 * 1024)
                    )
                    .into());
                }
                (files, Vec::new())
            } else {
                (files, current.clone())
            }
        }
    };
    let kept: Vec<&db::drafts::DraftAttachment> = current.iter().filter(|f| !drop_files.iter().any(|d| d.id == f.id)).collect();
    let (kept_count, kept_bytes) = (kept.len(), kept.iter().map(|f| f.size.max(0) as usize).sum::<usize>());
    let draft_uuid = uuid::Uuid::parse_str(&id).map_err(|_| ToolError::from("Not a draft id"))?;
    let (_, mut saved) = save_draft(
        ctx,
        NewDraft { to, cc, bcc, subject: subject.clone(), body, html, files, in_reply_to, references, identity },
        Target::Existing { id: draft_uuid, drop_files, read_uid: uid },
    )
    .await?;
    // All the files the draft now has, not only those added.
    let added = saved["attachments"].as_u64().unwrap_or(0) as usize;
    let added_bytes = saved["attachments_bytes"].as_u64().unwrap_or(0) as usize;
    saved["attachments"] = json!(kept_count + added);
    saved["attachments_bytes"] = json!(kept_bytes + added_bytes);
    saved["draft_of"] = json!(draft_of(by_agent));
    Ok(ToolOutput {
        text: format!("Draft updated in Drafts (same draft_id) for the user to review; nothing was sent.\n{saved}"),
        count: Some(1),
        detail: Some(json!({ "draft_id": id, "draft_of": draft_of(by_agent), "changed": changed, "subject": cut(&subject, AUDIT_NAME_CHARS).0 })),
    })
}

#[derive(Deserialize)]
struct DeleteDraftArgs {
    draft_id: String,
}

async fn delete_draft(ctx: &ToolCtx, a: DeleteDraftArgs) -> Result<ToolOutput, ToolError> {
    let (id, uid, by_agent) = staged_draft(ctx, &a.draft_id).await?;
    // Its subject for the audit log, from Rave's copy of Drafts.
    let subject = match uid {
        Some(uid) => {
            let drafts = drafts_folder(ctx).await?;
            user_db(ctx, move |c| db::messages::get_single_message(c, &drafts, uid).map_err(String::from)).await?.map(|m| m.subject).unwrap_or_default()
        }
        None => String::new(),
    };
    // The user's own draft goes to Trash, where the user can get it back.
    if !by_agent {
        return trash_user_draft(ctx, &id, uid, subject).await;
    }
    outcome(crate::drafts::delete(&ctx.session, &ctx.services, &id).await).await?;
    Ok(ToolOutput {
        text: json!({ "status": "deleted", "draft_id": id, "draft_of": draft_of(by_agent), "note": "Removed from Drafts with its files, as Rave's Discard does." }).to_string(),
        count: Some(1),
        detail: Some(json!({ "draft_id": id, "draft_of": draft_of(by_agent), "subject": cut(&subject, AUDIT_NAME_CHARS).0 })),
    })
}

/// A draft the user wrote, moved to Trash (every copy in Drafts, found by
/// its Message-ID too), as deleting it from the Drafts list does. Its
/// staging row and files stay, so moved back to Drafts it opens in Rave with
/// its attachments; its draft_id no longer finds it in Drafts.
async fn trash_user_draft(ctx: &ToolCtx, id: &str, uid: Option<u32>, subject: String) -> Result<ToolOutput, ToolError> {
    let s = &ctx.services;
    let (drafts, trash) = user_db(ctx, |c| {
        Ok((
            db::folders::find_folder_by_attribute(c, "\\Drafts")?.unwrap_or_else(|| "Drafts".to_string()),
            // The trash as Delete finds it (`[Gmail]/Trash`, "Deleted Items"), if the account has it.
            {
                let trash = db::folders::trash_folder(c);
                db::folders::get_all_folders(c)?.iter().any(|f| f.name == trash).then_some(trash)
            },
        ))
    })
    .await?;
    let trash = trash.ok_or_else(|| ToolError::from("The user has no Trash folder, so their draft cannot be moved there; the user discards it in Rave"))?;
    if ctx.session.imap_host.is_empty() {
        return Err("The mail server is not configured".into());
    }
    let creds = crate::messages::build_creds(&ctx.session);
    let message_id = format!("<{id}@draft>");
    // Under the draft's lock: a save from the compose window finishes first.
    s.draft_locks
        .with_lock(&ctx.session.user_hash, id, || async {
            let mut uids = s.imap_client.find_uids_by_message_id(&creds, &drafts, &message_id).await.unwrap_or_default();
            if let Some(uid) = uid
                && !uids.contains(&uid)
            {
                uids.push(uid);
            }
            if uids.is_empty() {
                return Err(ToolError::from(NO_SUCH_DRAFT));
            }
            bulk_move(ctx, &drafts, &trash, uids).await?;
            let staged = id.to_string();
            user_db(ctx, move |c| db::drafts::upsert_staging(c, &staged, None, None).map_err(String::from)).await
        })
        .await?;
    Ok(ToolOutput {
        text: json!({ "status": "moved_to_trash", "draft_id": id, "draft_of": "user", "folder": trash,
            "note": "The user's draft was moved to Trash (not deleted): the user can move it back to Drafts." })
        .to_string(),
        count: Some(1),
        detail: Some(json!({ "draft_id": id, "draft_of": "user", "subject": cut(&subject, AUDIT_NAME_CHARS).0, "to": "trash" })),
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn a_stored_bcc_keeps_names_with_commas_and_group_members() {
        let raw = "From: a@example.com\r\nBcc: \"Doe, Jane\" <jane@example.com>, bob@example.com,\r\n =?UTF-8?Q?J=C3=B6rg?= <jorg@example.com>\r\n";
        assert_eq!(stored_bcc(raw), vec!["\"Doe, Jane\" <jane@example.com>", "bob@example.com", "Jörg <jorg@example.com>"]);
        let group = "Bcc: Team: ann@example.com, Ben <ben@example.com>;\r\n";
        assert_eq!(stored_bcc(group), vec!["ann@example.com", "Ben <ben@example.com>"]);
        assert!(stored_bcc("From: a@example.com\r\n").is_empty());
    }

    #[test]
    fn replies_follow_the_web() {
        assert_eq!(reply_subject("Lunch"), "Re: Lunch");
        assert_eq!(reply_subject("RE: Lunch"), "RE: Lunch");
        assert_eq!(reply_subject("Re:Lunch"), "Re: Re:Lunch");
        assert_eq!(quote("a\n> b", "x@example.com", "D"), "On D, x@example.com wrote:\n> a\n> > b\n");
    }
}
