//! Organising mail (`mail.organize`): moving, archiving, read/starred,
//! marking a whole folder read, tags (and making new ones), snoozing and
//! unsnoozing, muting and unmuting conversations. The last few run the
//! web's own routes (`routes::messages`, `routes::snooze`, `routes::mute`)
//! with the agent's session, as the command palette and the message's
//! actions do (board card #251).

use serde::Deserialize;
use serde_json::{Value, json};

use axum::extract::Path;
use axum::{Extension, Json};

use super::mailbox::{check_uids, fid, folders, personal_folders, require_folder, uids_schema};
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, answer, outcome, user_configured, user_db};
use crate::auth::app_tokens::SCOPE_MAIL_ORGANIZE;
use crate::db;

pub(super) const MOVE: ToolDef = ToolDef {
    name: "move",
    title: "Move messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Move messages to another folder (by name, as list_folders gives it).",
    schema: || uids_schema(json!({ "to_folder": { "type": "string", "description": "Destination folder name" } }), &["to_folder"]),
    run: run!(move_messages),
};

pub(super) const ARCHIVE: ToolDef = ToolDef {
    name: "archive",
    title: "Archive messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Move messages to the user's archive folder.",
    schema: || uids_schema(json!({}), &[]),
    run: run!(archive),
};

pub(super) const SET_FLAGS: ToolDef = ToolDef {
    name: "set_flags",
    title: "Mark read, unread or starred",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Mark messages read or unread, and/or starred or not.",
    schema: || {
        uids_schema(
            json!({
                "read": { "type": "boolean", "description": "true: read, false: unread; leave out to keep" },
                "starred": { "type": "boolean", "description": "true: starred, false: not; leave out to keep" }
            }),
            &[],
        )
    },
    run: run!(set_flags),
};

pub(super) const ADD_TAGS: ToolDef = ToolDef {
    name: "add_tags",
    title: "Tag messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Add tags (names as list_tags lists them, any case) to messages. With create_missing: true, a name \
no tag has is made into a new tag first, as create_tag does (same checks and limits).",
    schema: || {
        uids_schema(
            json!({
                "tags": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 10 },
                "create_missing": { "type": "boolean", "description": "Make tags that do not exist yet (default false)" }
            }),
            &["tags"],
        )
    },
    run: run!(tags, true),
};

pub(super) const REMOVE_TAGS: ToolDef = ToolDef {
    name: "remove_tags",
    title: "Untag messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Remove tags from messages.",
    schema: || uids_schema(json!({ "tags": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 10 } }), &["tags"]),
    run: run!(tags, false),
};

pub(super) const CREATE_TAG: ToolDef = ToolDef {
    name: "create_tag",
    title: "Create a tag",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: false,
    read_only: false,
    description: "Make a new tag for mail (and Files) with an optional colour. When a tag with the same name exists \
(ignoring case and extra spaces), that tag is returned with existing: true and nothing is made. Names: at most 60 \
characters, \"/\" only between parts of a nested tag (\"Bills/Power\"). An agent makes at most 20 tags a day, and \
agents together at most 200: prefer the user's existing tags (list_tags) and a few broad tags over many narrow ones.",
    schema: || {
        json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "The tag's name" },
                "color": {
                    "type": "string",
                    "enum": crate::tag_keywords::TAG_PALETTE.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
                    "description": "Its colour (default gray)"
                }
            },
            "required": ["name"]
        })
    },
    run: run!(create_tag),
};

pub(super) const SNOOZE: ToolDef = ToolDef {
    name: "snooze",
    title: "Snooze messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Snooze conversations: they leave the folder and come back as unread at the given time.",
    schema: || {
        uids_schema(
            json!({ "until": { "type": "string", "description": "When they come back, RFC 3339 with offset, e.g. 2027-01-04T08:00:00+01:00" } }),
            &["until"],
        )
    },
    run: run!(snooze),
};

pub(super) const UNSNOOZE: ToolDef = ToolDef {
    name: "unsnooze",
    title: "Unsnooze messages",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Bring snoozed conversations back now, as Unsnooze in Rave does: they go back to the folder they were \
snoozed from (the inbox for one put in Snoozed by hand). folder is the Snoozed folder (list_folders), uids its messages.",
    schema: || uids_schema(json!({}), &[]),
    run: run!(unsnooze),
};

pub(super) const MUTE: ToolDef = ToolDef {
    name: "mute",
    title: "Mute conversations",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Mute the conversations of these messages, as Mute in Rave does: new replies skip the inbox and go \
straight to the archive. Muted in the inbox, the conversation's messages there are archived now too. The user's own \
folders only (not a shared mailbox's). unmute undoes it.",
    schema: || uids_schema(json!({}), &[]),
    run: run!(mute, true),
};

pub(super) const UNMUTE: ToolDef = ToolDef {
    name: "unmute",
    title: "Unmute conversations",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Unmute the conversations of these messages: new replies come to the inbox again. Messages mute \
archived stay in the archive (move brings them back).",
    schema: || uids_schema(json!({}), &[]),
    run: run!(mute, false),
};

pub(super) const MARK_FOLDER_READ: ToolDef = ToolDef {
    name: "mark_folder_read",
    title: "Mark a folder read",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "Mark every message of a folder read, as Mark all as read in Rave does (set_flags marks some \
messages). Without folder: every folder the unread count of Mail counts (subscribed, not spam, trash, drafts or sent), \
as the command palette's Mark all mail as read does; the user's own folders only.",
    schema: || {
        json!({
            "type": "object",
            "properties": { "folder": { "type": "string", "description": "Folder name as list_folders gives it; leave out for all the mail Rave counts as unread" } }
        })
    },
    run: run!(mark_folder_read),
};

#[derive(Deserialize)]
struct MoveArgs {
    folder: String,
    uids: Vec<u32>,
    to_folder: String,
}

pub(super) async fn bulk_move(ctx: &ToolCtx, from: &str, to: &str, uids: Vec<u32>) -> Result<Value, ToolError> {
    let n = uids.len();
    outcome(crate::messages::move_messages(&ctx.session, &ctx.services, from, to, uids).await).await?;
    Ok(json!({ "moved": n, "from": from, "to": to }))
}

async fn move_messages(ctx: &ToolCtx, a: MoveArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    if a.folder == a.to_folder {
        return Err("The messages are in that folder already".into());
    }
    require_folder(ctx, &a.to_folder).await?;
    let n = a.uids.len();
    let done = bulk_move(ctx, &a.folder, &a.to_folder, a.uids).await?;
    Ok(ToolOutput { text: done.to_string(), count: Some(n as i64), detail: None })
}

#[derive(Deserialize)]
struct UidsArgs {
    folder: String,
    uids: Vec<u32>,
}

async fn archive(ctx: &ToolCtx, a: UidsArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    // A shared mailbox's mail goes to its own Archive (as in the web), the
    // user's to theirs.
    let archive = match crate::shared_mailbox::root_of(&a.folder) {
        Some(root) => {
            let theirs = root.special(crate::shared_mailbox::Kind::Archive);
            if !folders(ctx).await?.iter().any(|f| f.name == theirs) {
                return Err("The shared mailbox has no archive folder".into());
            }
            theirs
        }
        None => {
            let all_mail = user_db(ctx, |c| Ok(crate::db::folders::all_mail_takes_moves(c))).await?;
            crate::tag_jobs::find_archive(&personal_folders(ctx).await?, all_mail).ok_or_else(|| ToolError::from("The user has no archive folder"))?
        }
    };
    if archive == a.folder {
        return Err("The messages are in the archive already".into());
    }
    let n = a.uids.len();
    let done = bulk_move(ctx, &a.folder, &archive, a.uids).await?;
    Ok(ToolOutput { text: done.to_string(), count: Some(n as i64), detail: None })
}

#[derive(Deserialize)]
struct FlagArgs {
    folder: String,
    uids: Vec<u32>,
    read: Option<bool>,
    starred: Option<bool>,
}

async fn set_flags(ctx: &ToolCtx, a: FlagArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    if a.read.is_none() && a.starred.is_none() {
        return Err("Give read and/or starred".into());
    }
    for (flag, add) in [("\\Seen", a.read), ("\\Flagged", a.starred)] {
        let Some(add) = add else { continue };
        outcome(crate::messages::set_flags(&ctx.session, &ctx.services, &a.folder, a.uids.clone(), vec![flag.to_string()], add).await).await?;
    }
    let n = a.uids.len();
    Ok(ToolOutput { text: json!({ "updated": n, "read": a.read, "starred": a.starred }).to_string(), count: Some(n as i64), detail: None })
}

#[derive(Deserialize)]
struct TagArgs {
    folder: String,
    uids: Vec<u32>,
    tags: Vec<String>,
    #[serde(default)]
    create_missing: bool,
}

async fn tags(ctx: &ToolCtx, a: TagArgs, add: bool) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    if a.tags.is_empty() || a.tags.len() > 10 {
        return Err("Give one to ten tag names".into());
    }
    if a.create_missing && !add {
        return Err("create_missing is for add_tags only".into());
    }
    let all = user_db(ctx, |c| db::tags::list_tags(c).map_err(String::from)).await?;
    let mut ids = Vec::new();
    let mut missing = Vec::new();
    for name in &a.tags {
        match all.iter().find(|t| t.name.eq_ignore_ascii_case(name.trim())) {
            Some(t) => ids.push(t.id.clone()),
            None if a.create_missing => missing.push(agent_tag_name(name)?),
            None => {
                let names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
                return Err(format!("No tag named \"{name}\"; the tags are: {}", names.join(", ")).into());
            }
        }
    }
    // Every name is checked before any tag is made.
    let mut created = Vec::new();
    for name in missing {
        let (tag, new) = make_tag(ctx, name, crate::tag_keywords::DEFAULT_TAG_COLOR).await?;
        if new {
            created.push(tag.name.clone());
        }
        ids.push(tag.id);
    }
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let s = &ctx.services;
    let messages = |uids: &[u32]| uids.iter().map(|uid| (*uid, a.folder.clone())).collect::<Vec<_>>();
    for id in ids {
        // Removed one message at a time, as the web removes a tag.
        let batches: Vec<&[u32]> = if add { vec![&a.uids] } else { a.uids.chunks(1).collect() };
        for uids in batches {
            outcome(crate::tags::tag_messages(&ctx.session, &s.config, s.imap_client.as_ref(), &s.db_pool_manager, &id, messages(uids), add).await).await?;
        }
    }
    let n = a.uids.len();
    let verb = if add { "tagged" } else { "untagged" };
    let mut answer = json!({ verb: n, "tags": a.tags });
    let mut detail = None;
    if !created.is_empty() {
        answer["created_tags"] = json!(created);
        detail = Some(json!({ "created_tags": created }));
    }
    Ok(ToolOutput { text: answer.to_string(), count: Some(n as i64), detail })
}

/// Longest tag name an agent may give (in characters).
pub(super) const MAX_TAG_NAME_CHARS: usize = 60;

/// A new tag's name from an agent: as the web takes it ([`crate::tags::new_tag_name`]),
/// with runs of spaces as one, at most [`MAX_TAG_NAME_CHARS`], no control
/// characters, and `/` only between parts of a nested tag.
fn agent_tag_name(raw: &str) -> Result<String, ToolError> {
    let name = crate::tags::new_tag_name(raw).ok_or("A tag needs a name")?.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > MAX_TAG_NAME_CHARS {
        return Err(format!("A tag name has at most {MAX_TAG_NAME_CHARS} characters").into());
    }
    if name.chars().any(char::is_control) {
        return Err("A tag name cannot hold control characters".into());
    }
    if name.split('/').any(|part| part.trim().is_empty()) {
        return Err("\"/\" in a tag name only goes between parts of a nested tag (\"Bills/Power\")".into());
    }
    Ok(name)
}

/// The tag named `name` (folded), or a new one an agent made, within the
/// agents' limits. Returns it and whether it is new.
async fn make_tag(ctx: &ToolCtx, name: String, color: &'static str) -> Result<(db::tags::MessageTag, bool), ToolError> {
    let limits = &ctx.services.mcp.limits;
    let caps = db::tags::AgentTagCaps { per_token_day: limits.tags_per_day, total: limits.agent_tags };
    let token = ctx.token.id.clone();
    let now = chrono::Utc::now().timestamp();
    let made = user_db(ctx, move |c| Ok(db::tags::create_tag_by_agent(c, &name, color, &token, now, caps))).await?;
    made.map_err(|e| match e {
        db::tags::AgentTagError::DayCap => ToolError::from(format!(
            "This token has made {} new tags in the last 24 hours, the most it may; use existing tags (list_tags) or try tomorrow.",
            caps.per_token_day
        )),
        db::tags::AgentTagError::TotalCap => ToolError::from(format!(
            "Agents have made {} tags that still exist, the most they may; use existing tags (list_tags). The user can delete tags in Rave's settings.",
            caps.total
        )),
        db::tags::AgentTagError::Db(e) => {
            tracing::warn!(error = %e, "MCP create_tag: database error");
            ToolError::from("Rave could not make the tag")
        }
    })
}

#[derive(Deserialize)]
struct CreateTagArgs {
    name: String,
    color: Option<String>,
}

async fn create_tag(ctx: &ToolCtx, a: CreateTagArgs) -> Result<ToolOutput, ToolError> {
    let name = agent_tag_name(&a.name)?;
    let color = match a.color.as_deref() {
        None => crate::tag_keywords::DEFAULT_TAG_COLOR,
        Some(c) => crate::tag_keywords::palette_color(c).ok_or_else(|| {
            let names: Vec<&str> = crate::tag_keywords::TAG_PALETTE.iter().map(|(n, _)| *n).collect();
            ToolError::from(format!("Unknown colour; the colours are: {}", names.join(", ")))
        })?,
    };
    let (tag, new) = make_tag(ctx, name, color).await?;
    let data = json!({ "name": tag.name, "color": tag.color, "existing": !new });
    let summary = if new { "Made the tag." } else { "A tag with this name exists already: nothing was made." };
    Ok(ToolOutput {
        text: user_configured(summary, &data),
        count: Some(i64::from(new)),
        detail: Some(json!({ "tag": tag.name, "created": new })),
    })
}

#[derive(Deserialize)]
struct SnoozeArgs {
    folder: String,
    uids: Vec<u32>,
    until: String,
}

async fn snooze(ctx: &ToolCtx, a: SnoozeArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    let wake = outcome(crate::snooze::check(&a.until, &a.uids)).await?;
    outcome(crate::snooze::snooze_messages(&ctx.session, &ctx.services, &a.folder, &a.uids, wake).await).await?;
    // Only what was asked: what snoozing returns names the messages by their
    // Message-IDs, which come from mail.
    let n = a.uids.len();
    Ok(ToolOutput { text: json!({ "snoozed": n, "folder": a.folder, "until": a.until }).to_string(), count: Some(n as i64), detail: None })
}

async fn unsnooze(ctx: &ToolCtx, a: UidsArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    let snoozed = user_db(ctx, |c| Ok(crate::snooze::find_folder(c))).await?;
    if snoozed.as_deref() != Some(a.folder.as_str()) {
        return Err(match snoozed {
            Some(f) => format!("Snoozed messages are in the folder \"{f}\"; give that folder and its uids"),
            None => "The user has no snoozed messages (no Snoozed folder)".to_string(),
        }
        .into());
    }
    let s = &ctx.services;
    let body = crate::routes::snooze::UnsnoozeRequest { uids: a.uids.clone(), message_ids: Vec::new() };
    let done = answer(
        crate::routes::snooze::unsnooze_messages(
            Extension(ctx.session.clone()),
            Extension(s.imap_client.clone()),
            Extension(s.db_pool_manager.clone()),
            Extension(s.search_engine.clone()),
            Extension(s.event_bus.clone()),
            Json(body),
        )
        .await,
    )
    .await?;
    let moved = done["moved"].as_i64().unwrap_or(0);
    Ok(ToolOutput { text: json!({ "unsnoozed": moved }).to_string(), count: Some(moved), detail: None })
}

async fn mute(ctx: &ToolCtx, a: UidsArgs, on: bool) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    if crate::shared_mailbox::is_shared(&a.folder) {
        return Err("Conversations are muted in the user's own folders only, not a shared mailbox's".into());
    }
    require_folder(ctx, &a.folder).await?;
    let s = &ctx.services;
    let n = a.uids.len() as i64;
    if on {
        let body = crate::routes::mute::MuteRequest { folder_id: fid(ctx, &a.folder), uids: a.uids };
        let done = answer(
            crate::routes::mute::mute_conversations(
                Extension(ctx.session.clone()),
                Extension(s.imap_client.clone()),
                Extension(s.db_pool_manager.clone()),
                Extension(s.search_engine.clone()),
                Extension(s.event_bus.clone()),
                Json(body),
            )
            .await,
        )
        .await?;
        // Counts only: the answer's Message-IDs come from mail.
        let muted = done["thread_ids"].as_array().map_or(0, Vec::len);
        let archived = done["archived_message_ids"].as_array().map_or(0, Vec::len);
        Ok(ToolOutput { text: json!({ "muted_conversations": muted, "archived": archived }).to_string(), count: Some(n), detail: None })
    } else {
        let body = crate::routes::mute::UnmuteRequest { thread_ids: Vec::new(), folder_id: Some(fid(ctx, &a.folder)), uids: a.uids, restore_message_ids: Vec::new() };
        let done = answer(
            crate::routes::mute::unmute_conversations(
                Extension(ctx.session.clone()),
                Extension(s.imap_client.clone()),
                Extension(s.db_pool_manager.clone()),
                Extension(s.event_bus.clone()),
                Json(body),
            )
            .await,
        )
        .await?;
        Ok(ToolOutput { text: json!({ "unmuted_conversations": done["unmuted"] }).to_string(), count: Some(n), detail: None })
    }
}

#[derive(Deserialize)]
struct MarkReadArgs {
    folder: Option<String>,
}

async fn mark_folder_read(ctx: &ToolCtx, a: MarkReadArgs) -> Result<ToolOutput, ToolError> {
    let s = &ctx.services;
    match a.folder {
        Some(folder) => {
            require_folder(ctx, &folder).await?;
            answer(
                crate::routes::messages::mark_all_read(
                    Extension(ctx.session.clone()),
                    Extension(s.imap_client.clone()),
                    Extension(s.db_pool_manager.clone()),
                    Path(fid(ctx, &folder)),
                )
                .await,
            )
            .await?;
            Ok(ToolOutput { text: json!({ "marked_read": folder }).to_string(), count: Some(1), detail: None })
        }
        None => {
            // The web's Mark all mail as read goes through every folder the
            // badge counts; an agent's session may also hold shared
            // mailboxes' folders, so the user's own are marked here one by one.
            let own: Vec<String> = user_db(ctx, |c| {
                db::folders::refresh_unread_counts(c)?;
                Ok(db::folders::get_all_folders(c)?
                    .into_iter()
                    .filter(|f| f.unread_count > 0 && crate::unread_badge::counts(f) && !crate::shared_mailbox::is_shared(&f.name))
                    .map(|f| f.name)
                    .collect())
            })
            .await?;
            let (mut done, mut failed) = (0i64, 0i64);
            for folder in own {
                let r = crate::routes::messages::mark_all_read(
                    Extension(ctx.session.clone()),
                    Extension(s.imap_client.clone()),
                    Extension(s.db_pool_manager.clone()),
                    Path(fid(ctx, &folder)),
                )
                .await;
                if answer(r).await.is_ok() { done += 1 } else { failed += 1 }
            }
            if failed > 0 && done == 0 {
                return Err("The mail server refused to mark the folders read".into());
            }
            Ok(ToolOutput { text: json!({ "folders_marked_read": done, "failed": failed }).to_string(), count: Some(done), detail: None })
        }
    }
}
