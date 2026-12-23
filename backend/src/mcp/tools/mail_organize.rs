//! Organising mail (`mail.organize`): moving, archiving, read/starred,
//! tags (and making new ones) and snoozing.

use serde::Deserialize;
use serde_json::{Value, json};

use super::mailbox::{check_uids, folders, personal_folders, require_folder, uids_schema};
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, outcome, user_configured, user_db};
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
        None => crate::tag_jobs::find_archive(&personal_folders(ctx).await?).ok_or_else(|| ToolError::from("The user has no archive folder"))?,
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
    let all = user_db(ctx, db::tags::list_tags).await?;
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
