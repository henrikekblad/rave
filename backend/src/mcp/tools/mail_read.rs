//! Reading mail (`mail.read`): search, one message or a conversation, an
//! attachment's text, the folders, the user's own addresses and the
//! address book's suggestions.

use serde::Deserialize;
use serde_json::{Value, json};

use super::mailbox::{drafts_folder, folder_uid_props, message_detail, require_folder, sees_folder, writes_as};
use super::send::draft_of;
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, untrusted, user_configured, user_db, MAX_SEARCH, MAX_BODY_CHARS, MAX_THREAD, MAX_THREAD_BODY_CHARS, MAX_ATTACHMENT_CHARS, MAX_DATA_BYTES};
use crate::auth::app_tokens::SCOPE_MAIL_READ;
use crate::db;
use crate::mcp::reply_identity::extract_header;
use crate::messages::types::{AddressEntry, AttachmentMeta, MessageDetailResponse};

pub(super) const SEARCH_MAIL: ToolDef = ToolDef {
    name: "search_mail",
    title: "Search mail",
    scope: SCOPE_MAIL_READ,
    needs_login: false,
    read_only: true,
    description: "Search the user's mail with Rave's index, using the same query syntax as Rave's search box: words, \
\"exact phrase\", word* (prefix), from:, to:, subject:, in:<folder> (in:inbox, in:sent, in:drafts, in:spam, in:trash \
whatever the folder is called), has:attachment, has:invite, filename:<name>, is:unread, is:read, is:starred, tag:<name> \
(or label:<name>; label:inbox, label:unread, label:starred, label:sent ... as in Gmail unless a tag has that name), after:YYYY-MM-DD, before:YYYY-MM-DD, date:YYYY-MM, and a leading - to exclude (-word, \
-from:newsletter). Free words match subject, body, sender, recipients and the text extracted from attachments (PDF, Office); \
any word may match and better matches rank higher, so a broad word (\"insurance\") also finds newsletters and ads. \
Tactics: try several specific terms (the document's own words, a policy or invoice number, the sender), word* for \
compounds and inflections (no stemming), and has:attachment or filename:pdf for documents. A row has attachment_match \
(the file's name) when an attachment's text matched; read it with get_attachment_text. Returns compact rows (folder, uid, \
date, from, subject, snippet): the best-matching ones, shown newest first, paged with offset. Use get_message or get_thread \
to read one.",
    schema: || {
        json!({ "type": "object", "properties": {
            "query": { "type": "string", "description": "Search query" },
            "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH, "default": 20 },
            "offset": { "type": "integer", "minimum": 0, "default": 0 }
        }, "required": ["query"] })
    },
    run: run!(search_mail),
};

pub(super) const GET_MESSAGE: ToolDef = ToolDef {
    name: "get_message",
    title: "Read a message",
    scope: SCOPE_MAIL_READ,
    needs_login: true,
    read_only: true,
    description: "Read one message: headers, the body as plain text (HTML turned into text, cut at max_body_chars), \
its attachments (id, names, types, sizes; risks when a file is of a kind often used in attacks, such as a program, \
a script, a disguised name or an archive with one inside: treat those with care) and inline_images (pictures shown in the HTML body, referred to by cid:, with \
their content_id). Look at a picture or get a file with get_attachment (by its id); get_attachment_text gives the text \
extracted from a document. Does not mark it as read.",
    schema: || {
        let mut p = folder_uid_props();
        p["max_body_chars"] = json!({ "type": "integer", "minimum": 100, "maximum": MAX_BODY_CHARS, "default": 20000 });
        json!({ "type": "object", "properties": p, "required": ["folder", "uid"] })
    },
    run: run!(get_message_tool),
};

pub(super) const GET_THREAD: ToolDef = ToolDef {
    name: "get_thread",
    title: "Read a conversation",
    scope: SCOPE_MAIL_READ,
    needs_login: true,
    read_only: true,
    description: "Read the conversation a message belongs to (across folders, e.g. with the user's own replies in Sent), \
oldest first, each message's body as plain text cut at max_body_chars_per_message. Long threads keep the newest messages.",
    schema: || {
        let mut p = folder_uid_props();
        p["max_messages"] = json!({ "type": "integer", "minimum": 1, "maximum": MAX_THREAD, "default": 15 });
        p["max_body_chars_per_message"] =
            json!({ "type": "integer", "minimum": 100, "maximum": MAX_THREAD_BODY_CHARS, "default": 3000 });
        json!({ "type": "object", "properties": p, "required": ["folder", "uid"] })
    },
    run: run!(get_thread),
};

pub(super) const GET_ATTACHMENT_TEXT: ToolDef = ToolDef {
    name: "get_attachment_text",
    title: "Read an attachment's text",
    scope: SCOPE_MAIL_READ,
    needs_login: false,
    read_only: true,
    description: "The text Rave extracted from an attachment (PDF, Office documents, ...) for its search index. \
Only text, never the file itself (get_attachment gives the file, and shows pictures). filename is optional: without it, the message's only attachment with text is read; when \
several have text, the result lists their names to pick one. An error when the server does not extract attachment text or \
has not reached the message yet.",
    schema: || {
        let mut p = folder_uid_props();
        p["filename"] = json!({ "type": "string", "description": "The attachment's file name, as get_message or search_mail's attachment_match gives it. Optional when only one attachment has text" });
        p["max_chars"] = json!({ "type": "integer", "minimum": 100, "maximum": MAX_ATTACHMENT_CHARS, "default": 20000 });
        json!({ "type": "object", "properties": p, "required": ["folder", "uid"] })
    },
    run: run!(get_attachment_text),
};

pub(super) const LIST_FOLDERS: ToolDef = ToolDef {
    name: "list_folders",
    title: "List folders and tags",
    scope: SCOPE_MAIL_READ,
    needs_login: false,
    read_only: true,
    description: "The user's mail folders (name, special use such as inbox/sent/drafts/archive/junk/trash, unread and \
total counts) and tag names. Folder names are what the other tools take. Folders of a shared mailbox the user let this \
token reach (when an administrator allows agents there) have shared_mailbox (its name) and read_only (the user may only \
read it, so the agent may too).",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(list_folders, no_args),
};

pub(super) const LIST_ACCOUNTS: ToolDef = ToolDef {
    name: "list_accounts",
    title: "List addresses",
    scope: SCOPE_MAIL_READ,
    needs_login: false,
    read_only: true,
    description: "The user's own addresses: the mailbox login, their identities (From addresses, with ids for \
create_draft and draft_reply; one is the default) and connected accounts. An address with shared_mailbox is a shared \
mailbox's that this token reaches and the user may send as; draft_reply to mail in that mailbox picks it.",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(list_accounts, no_args),
};

pub(super) const LOOKUP_CONTACT: ToolDef = ToolDef {
    name: "lookup_contact",
    title: "Look up a contact",
    scope: SCOPE_MAIL_READ,
    needs_login: false,
    read_only: true,
    description: "Find email addresses by name or address among the user's contacts and the addresses they have \
mailed with (as the address field in Rave's compose window suggests them). Only people with an email address; for a \
contact's full details or a search by phone, company or postal address, use search_contacts and get_contact (scope \
contacts.read).",
    schema: || {
        json!({ "type": "object", "properties": {
            "query": { "type": "string", "description": "Part of a name or address" },
            "limit": { "type": "integer", "minimum": 1, "maximum": 25, "default": 10 }
        }, "required": ["query"] })
    },
    run: run!(lookup_contact),
};

fn addresses(list: &[AddressEntry]) -> Vec<Value> {
    list.iter().map(|x| json!({ "name": x.name.as_deref().unwrap_or(""), "address": x.address })).collect()
}

pub(super) fn address_list(list: &[AddressEntry]) -> Vec<String> {
    list.iter().map(|x| x.address.clone()).collect()
}

pub(super) fn body_text(detail: &MessageDetailResponse) -> String {
    crate::snippet::body_text(detail.text.as_deref(), detail.html.as_deref())
}

/// The compact form of a message for the agent. `in_drafts`: a draft's
/// Message-ID carries its draft id, so it is left out.
fn message_view(detail: &MessageDetailResponse, max_body: usize, in_drafts: bool) -> Value {
    let raw = detail.raw_headers.as_str();
    let text = body_text(detail);
    let total = text.chars().count();
    let (body, truncated) = cut(&text, max_body);
    let (inline, attachments): (Vec<&AttachmentMeta>, Vec<&AttachmentMeta>) = detail.attachments.iter().partition(|x| x.inline);
    // With the reasons the reading pane warns about (`attachment_risk`), when there are any.
    let attachments: Vec<Value> = attachments
        .iter()
        .map(|x| {
            let mut v = json!({ "id": x.id, "filename": x.filename, "content_type": x.content_type, "size": x.size });
            if let Some(risk) = x.risk.as_ref().filter(|r| !r.is_empty()) {
                v["risks"] = json!(risk);
            }
            v
        })
        .collect();
    // The pictures the HTML shows (cid:), for get_attachment by their id.
    let inline_images: Vec<Value> = inline
        .iter()
        .map(|x| json!({ "id": x.id, "content_id": x.content_id, "filename": x.filename, "content_type": x.content_type, "size": x.size }))
        .collect();
    let flags = &detail.flags;
    json!({
        "folder": detail.folder_name,
        "uid": detail.uid,
        "date": detail.date,
        "from": { "name": detail.from_name, "address": detail.from_address },
        "to": addresses(&detail.to_addresses),
        "cc": addresses(&detail.cc_addresses),
        "subject": detail.subject,
        "message_id": if in_drafts { None } else { extract_header(raw, "Message-ID") },
        "unread": !flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")),
        "starred": flags.iter().any(|f| f.eq_ignore_ascii_case("\\Flagged")),
        "attachments": attachments,
        "inline_images": inline_images,
        "body": body,
        "body_chars": total,
        "body_truncated": truncated,
    })
}

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
}

/// Bring Rave's cache of `folders` up to date with the mail server before a
/// tool reads it (#172, `realtime::catch_up`): mail that arrived while no
/// Rave window was open is synced first, waiting a few seconds at most.
/// With no kept login (or one for another server) the cache is read as it is.
async fn catch_up(ctx: &ToolCtx, folders: &[String]) {
    // The session carries the kept login's password only when agents may use it.
    let creds = (!ctx.session.password.is_empty()).then(|| ctx.session.imap_creds());
    // Only folders the agent may see (a shared mailbox's when its token reaches it).
    let folders: Vec<String> = folders.iter().filter(|f| sees_folder(ctx, f)).cloned().collect();
    let done = ctx.services.sync_worker_manager.catch_up(&ctx.session.user_hash, creds, &folders).await;
    tracing::debug!(?done, "MCP: cache catch-up");
}

/// The folders new mail lands in: INBOX, and the folders the user's enabled
/// connected accounts deliver into. What a read of every folder checks:
/// any news there brings every folder up to date (one sync cycle), and
/// other folders are not asked about on every call.
async fn arrival_folders(ctx: &ToolCtx) -> Vec<String> {
    let mut folders = vec!["INBOX".to_string()];
    let accounts = user_db(ctx, |c| db::fetch_accounts::list_accounts(c).map_err(String::from)).await.unwrap_or_default();
    for folder in accounts.into_iter().filter(|a| a.enabled).filter_map(|a| a.deliver_folder) {
        if !folder.trim().is_empty() && !folders.iter().any(|f| f.eq_ignore_ascii_case(&folder)) {
            folders.push(folder);
        }
    }
    folders
}

async fn search_mail(ctx: &ToolCtx, a: SearchArgs) -> Result<ToolOutput, ToolError> {
    if a.query.trim().is_empty() {
        return Err("Give a query".into());
    }
    // The folder the query names, else the folders new mail arrives in.
    let folders = match crate::search::mail::query_folder(&ctx.services.db_pool_manager, &ctx.session.user_hash, &a.query).await {
        Some(folder) => vec![folder],
        None => arrival_folders(ctx).await,
    };
    catch_up(ctx, &folders).await;
    let limit = a.limit.unwrap_or(20).clamp(1, MAX_SEARCH);
    let offset = a.offset.unwrap_or(0).min(10_000);
    let params = crate::search::mail::SearchParams::query(a.query, limit, offset);
    let found = outcome(crate::search::mail::search(&ctx.session, &ctx.services, params).await).await?;
    let mut rows: Vec<Value> = found
        .results
        .iter()
        .filter(|m| sees_folder(ctx, &m.folder_name))
        .take(limit)
        .map(|m| {
            let unread = !m.flags.split([',', ' ']).any(|f| f.eq_ignore_ascii_case("\\Seen"));
            let mut row = json!({
                "folder": m.folder_name,
                "uid": m.uid,
                "date": m.date,
                "from": if m.from_name.is_empty() { m.from_address.clone() } else { format!("{} <{}>", m.from_name, m.from_address) },
                "subject": m.subject,
                "snippet": cut(&m.snippet, 300).0,
                "unread": unread,
                "has_attachments": m.has_attachments,
            });
            if let Some(found) = &m.attachment_match {
                row["attachment_match"] = json!(found.name);
            }
            row
        })
        .collect();
    mark_drafts(ctx, &mut rows).await?;
    let total = found.total_count as u64;
    let count = rows.len();
    let next = (offset + count < total as usize).then_some(offset + count);
    let data = json!({ "total": total, "offset": offset, "next_offset": next, "results": rows });
    Ok(ToolOutput {
        text: untrusted(&format!("{count} of {total} matching messages."), &data),
        count: Some(count as i64),
        detail: None,
    })
}

#[derive(Deserialize)]
struct MessageArgs {
    folder: String,
    uid: u32,
    max_body_chars: Option<usize>,
}

async fn get_message_tool(ctx: &ToolCtx, a: MessageArgs) -> Result<ToolOutput, ToolError> {
    let max = a.max_body_chars.unwrap_or(20_000).clamp(100, MAX_BODY_CHARS);
    // A message that arrived without a window open has its headers cached first.
    catch_up(ctx, std::slice::from_ref(&a.folder)).await;
    let detail = message_detail(ctx, &a.folder, a.uid).await?;
    let in_drafts = drafts_folder(ctx).await? == a.folder;
    let mut view = message_view(&detail, max, in_drafts);
    if let Some(s) = &detail.smime_status {
        view["smime"] = json!({ "kind": s.kind, "verdict": s.verdict, "signer": s.signer.as_ref().map(|x| &x.emails) });
    }
    if in_drafts {
        let uid = a.uid;
        if let Some((_, id, by_agent)) = user_db(ctx, move |c| db::drafts::drafts_at_uids(c, &[uid]).map_err(String::from)).await?.into_iter().next() {
            view["draft_id"] = json!(id);
            view["draft_of"] = json!(draft_of(by_agent));
        }
    }
    Ok(ToolOutput { text: untrusted("The message:", &view), count: Some(1), detail: None })
}

/// Rows in Drafts that Rave saved get their draft_id and whose draft it is
/// (for update_draft, delete_draft and send_draft).
async fn mark_drafts(ctx: &ToolCtx, rows: &mut [Value]) -> Result<(), ToolError> {
    let drafts = drafts_folder(ctx).await?;
    let uids: Vec<u32> = rows.iter().filter(|r| r["folder"] == drafts.as_str()).filter_map(|r| r["uid"].as_u64().map(|u| u as u32)).collect();
    if uids.is_empty() {
        return Ok(());
    }
    let found = user_db(ctx, move |c| db::drafts::drafts_at_uids(c, &uids).map_err(String::from)).await?;
    for row in rows.iter_mut().filter(|r| r["folder"] == drafts.as_str()) {
        if let Some((_, id, by_agent)) = found.iter().find(|(uid, _, _)| row["uid"].as_u64() == Some(u64::from(*uid))) {
            row["draft_id"] = json!(id);
            row["draft_of"] = json!(draft_of(*by_agent));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct ThreadArgs {
    folder: String,
    uid: u32,
    max_messages: Option<usize>,
    max_body_chars_per_message: Option<usize>,
}

async fn get_thread(ctx: &ToolCtx, a: ThreadArgs) -> Result<ToolOutput, ToolError> {
    let max_messages = a.max_messages.unwrap_or(15).clamp(1, MAX_THREAD);
    let max_body = a.max_body_chars_per_message.unwrap_or(3000).clamp(100, MAX_THREAD_BODY_CHARS);
    // The conversation comes from the cache: replies that arrived without a
    // window open are synced first.
    let mut folders = arrival_folders(ctx).await;
    if !folders.contains(&a.folder) {
        folders.push(a.folder.clone());
    }
    catch_up(ctx, &folders).await;
    let anchor = message_detail(ctx, &a.folder, a.uid).await?;
    let mut members: Vec<(String, u32)> = anchor.thread.iter().map(|m| (m.folder_name.clone(), m.uid)).collect();
    if members.is_empty() {
        members.push((a.folder.clone(), a.uid));
    }
    let total = members.len();
    let skipped = total.saturating_sub(max_messages);
    let mut messages = Vec::new();
    for (folder, uid) in members.into_iter().skip(skipped) {
        let fetched;
        let detail = if folder == a.folder && uid == a.uid {
            Ok(&anchor)
        } else {
            fetched = message_detail(ctx, &folder, uid).await;
            fetched.as_ref()
        };
        match detail {
            Ok(d) => {
                let mut view = message_view(d, max_body, true);
                if let Some(o) = view.as_object_mut() {
                    o.remove("to");
                    o.remove("message_id");
                }
                messages.push(view);
            }
            Err(e) => messages.push(json!({ "folder": folder, "uid": uid, "error": e.message })),
        }
    }
    // Keep within one result: leave out the oldest until the data fits, so
    // it is never cut in the middle (which would lose the end marker).
    let mut skipped = skipped;
    let mut data = json!({ "messages_in_thread": total, "older_left_out": skipped, "messages": messages });
    while data.to_string().len() > MAX_DATA_BYTES && data["messages"].as_array().is_some_and(|m| m.len() > 1) {
        if let Some(m) = data["messages"].as_array_mut() {
            m.remove(0);
        }
        skipped += 1;
        data["older_left_out"] = json!(skipped);
    }
    let count = data["messages"].as_array().map_or(0, Vec::len);
    Ok(ToolOutput { text: untrusted(&format!("{count} messages of the conversation, oldest first."), &data), count: Some(count as i64), detail: None })
}

#[derive(Deserialize)]
struct AttachmentArgs {
    folder: String,
    uid: u32,
    /// None: the message's only attachment with extracted text.
    filename: Option<String>,
    max_chars: Option<usize>,
}

async fn get_attachment_text(ctx: &ToolCtx, a: AttachmentArgs) -> Result<ToolOutput, ToolError> {
    // Only a folder the agent may see (a shared mailbox's only when its token reaches it).
    require_folder(ctx, &a.folder).await?;
    let max = a.max_chars.unwrap_or(20_000).clamp(100, MAX_ATTACHMENT_CHARS);
    let engine = ctx.services.search_engine.clone();
    let user_hash = ctx.session.user_hash.clone();
    let folder = a.folder.clone();
    let texts = tokio::task::spawn_blocking(move || engine.open_user_index(&user_hash).map(|ix| ix.attachment_texts(a.uid, &folder)))
        .await
        .map_err(|e| ToolError::from(e.to_string()))?
        .map_err(|_| ToolError::from("Rave's search index is not available"))?;
    let names: Vec<&str> = texts.iter().map(|t| t.name.as_str()).collect();
    if names.is_empty() {
        return Err("Rave has no extracted text for this message's attachments (attachment text extraction is off on this server, \
             the attachment holds no text, or it has not been read yet)."
            .into());
    }
    let found = match a.filename.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(asked) => {
            let wanted = asked.to_lowercase();
            texts.iter().find(|t| t.name.trim().to_lowercase() == wanted).ok_or_else(|| {
                ToolError::quoting(
                    "No extracted text for an attachment of that name. The attachments with text are listed below (their names come from the mail):",
                    json!({ "asked_for": asked, "attachments_with_text": names }),
                )
            })?
        }
        // Without a name: the only one, else ask which (not a guess).
        None => match texts.as_slice() {
            [only] => only,
            _ => {
                return Err(ToolError::quoting(
                    "Several attachments of this message have text: call again with filename set to one of the names below (they come from the mail):",
                    json!({ "attachments_with_text": names }),
                ));
            }
        },
    };
    let total = found.text.chars().count();
    let (text, truncated) = cut(&found.text, max);
    let data = json!({ "filename": found.name, "text": text, "chars": total, "truncated": truncated });
    Ok(ToolOutput { text: untrusted("The attachment's extracted text:", &data), count: Some(1), detail: None })
}

fn special_use(f: &db::folders::CachedFolder) -> Option<&'static str> {
    if f.name.eq_ignore_ascii_case("INBOX") {
        return Some("inbox");
    }
    let flags = f.flags.to_ascii_lowercase();
    [("\\sent", "sent"), ("\\drafts", "drafts"), ("\\archive", "archive"), ("\\junk", "junk"), ("\\trash", "trash"), ("\\all", "all")]
        .iter()
        .find(|(flag, _)| flags.split(',').any(|x| x.trim() == *flag))
        .map(|(_, kind)| *kind)
}

async fn list_folders(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    // The counts come from the cache: mail that arrived without a window
    // open is synced first.
    catch_up(ctx, &arrival_folders(ctx).await).await;
    let (folders, tags, all_mail) =
        user_db(ctx, |c| Ok((db::folders::get_all_folders(c)?, db::tags::list_tags(c)?, db::folders::all_mail_takes_moves(c)))).await?;
    let own: Vec<db::folders::CachedFolder> = folders.iter().filter(|f| !crate::shared_mailbox::is_shared(&f.name)).cloned().collect();
    let archive = crate::tag_jobs::find_archive(&own, all_mail);
    let rows: Vec<Value> = folders
        .iter()
        .filter(|f| !f.flags.to_ascii_lowercase().contains("\\noselect"))
        .filter(|f| sees_folder(ctx, &f.name))
        .map(|f| {
            // A shared mailbox's folder: whose, and whether the agent may
            // change it (only as far as the member may).
            if let Some(r) = ctx.session.agent_reaches(&f.name) {
                let root = crate::shared_mailbox::root_of(&f.name);
                let special = root.and_then(|root| root.kind_of(&f.name)).map(|k| k.as_str());
                return json!({
                    "name": f.name, "special_use": special, "unread": f.unread_count, "total": f.total_count, "subscribed": f.is_subscribed,
                    "shared_mailbox": r.name, "read_only": !r.role.may_send(),
                });
            }
            let special = special_use(f).or_else(|| (archive.as_deref() == Some(f.name.as_str())).then_some("archive"));
            json!({ "name": f.name, "special_use": special, "unread": f.unread_count, "total": f.total_count, "subscribed": f.is_subscribed })
        })
        .collect();
    let tag_names: Vec<&str> = tags.iter().map(|t| t.name.as_str()).collect();
    let count = rows.len();
    let data = json!({ "folders": rows, "tags": tag_names });
    Ok(ToolOutput { text: untrusted(&format!("{count} folders."), &data), count: Some(count as i64), detail: None })
}

async fn list_accounts(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    let (mut identities, accounts) =
        user_db(ctx, |c| Ok((db::identities::list_identities(c)?, db::fetch_accounts::list_accounts(c)?))).await?;
    // A shared mailbox's addresses only where the agent may write as it.
    identities.retain(|i| writes_as(ctx, i));
    let names: std::collections::HashMap<i64, String> = accounts.iter().map(|a| (a.id, a.name.clone())).collect();
    let ids: Vec<Value> = identities
        .iter()
        .map(|i| {
            json!({
                "id": i.id,
                "name": i.display_name,
                "address": i.email,
                "default": i.is_default,
                "connected_account": i.account_id.and_then(|a| names.get(&a).cloned()),
                "shared_mailbox": i.shared_mailbox_id.and_then(|id| ctx.session.agent.as_deref().and_then(|a| a.mailbox(id)).map(|r| r.name.clone())),
            })
        })
        .collect();
    let connected: Vec<Value> = accounts.iter().map(|a| json!({ "name": a.name, "address": a.username, "enabled": a.enabled })).collect();
    let data = json!({ "login": ctx.session.email, "identities": ids, "connected_accounts": connected });
    Ok(ToolOutput { text: user_configured("The user's addresses.", &data), count: Some(identities.len() as i64), detail: None })
}

#[derive(Deserialize)]
struct ContactArgs {
    query: String,
    limit: Option<u32>,
}

async fn lookup_contact(ctx: &ToolCtx, a: ContactArgs) -> Result<ToolOutput, ToolError> {
    if a.query.trim().is_empty() {
        return Err("Give a name or address".into());
    }
    let limit = a.limit.unwrap_or(10).clamp(1, 25);
    let found = outcome(crate::contacts::lookup::autocomplete(&ctx.services.db_pool_manager, &ctx.session.user_hash, Some(&a.query), limit).await).await?;
    let people: Vec<Value> = found.into_iter().map(|p| json!({ "name": p.name, "address": p.email, "source": p.source })).collect();
    let count = people.len();
    Ok(ToolOutput { text: untrusted(&format!("{count} people."), &json!({ "people": people })), count: Some(count as i64), detail: None })
}

#[cfg(test)]
mod unit_tests {
    use super::super::find;

    #[test]
    fn search_mail_teaches_the_syntax_and_tactics() {
        let d = find("search_mail").unwrap().description;
        for needle in ["from:", "subject:", "has:attachment", "filename:", "is:unread", "after:", "-word", "\"exact phrase\"", "word*", "attachment_match", "attachments"] {
            assert!(d.contains(needle), "{needle}");
        }
    }
}
