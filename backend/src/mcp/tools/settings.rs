//! Settings tools (`settings.read`): the vacation reply (`db::vacation`),
//! filters (`crate::filters`) and tags. Agents change only filters, and only
//! their own (`filters.write`, see `super::filters`); they make tags with
//! `mail.organize` (`super::mail_organize`).
//! They are the user's own configuration, but free text the user typed (and
//! filter values copied from mail), so they are wrapped as data with the
//! neutral header of [`user_configured`].

use std::collections::HashMap;

use serde_json::{Value, json};

use super::user_zone;
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, user_configured, user_db};
use crate::auth::app_tokens::SCOPE_SETTINGS_READ;
use crate::db;
use crate::db::filters::{FilterAction, FilterCondition};
use crate::error::AppError;

pub(super) const GET_VACATION: ToolDef = ToolDef {
    name: "get_vacation",
    title: "Read the vacation reply",
    scope: SCOPE_SETTINGS_READ,
    needs_login: false,
    read_only: true,
    description: "The user's vacation (automatic) reply: whether it is on, its first and last day, subject, text and \
how often one sender gets it. Read only: agents cannot turn it on or change it; the user does that in Rave's settings.",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(get_vacation, no_args),
};

pub(super) const LIST_FILTERS: ToolDef = ToolDef {
    name: "list_filters",
    title: "List filters",
    scope: SCOPE_SETTINGS_READ,
    needs_login: false,
    read_only: true,
    description: "The user's mail filters (Sieve rules) in a readable form, in the order they run: name, whether it \
is on, the conditions (all or any must match) and the actions (move to a folder, tag, mark read, forward, ...). Rules \
Rave's editor cannot show are given as their Sieve text. Each has its id and agent (true: an agent made it). With \
filters.write, agents can create filters that file and tag, and change or delete those an agent made.",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(list_filters, no_args),
};

pub(super) const LIST_TAGS: ToolDef = ToolDef {
    name: "list_tags",
    title: "List tags",
    scope: SCOPE_SETTINGS_READ,
    needs_login: false,
    read_only: true,
    description: "The user's tags with their colours, how many messages, files and notes (not in the trash) have each, and agent (true: an agent made \
it with create_tag). Agents with mail.organize can make tags (create_tag).",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(list_tags, no_args),
};

pub(super) async fn get_vacation(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    let read = db::pool::with_user_db(&ctx.services.db_pool_manager, &ctx.session.user_hash, db::vacation::get_vacation).await;
    let v = serde_json::to_value(outcome(read.map_err(AppError::from)).await?).unwrap_or(Value::Null);
    let zone = user_zone(ctx, None).await?;
    let today = chrono::Utc::now().with_timezone(&zone).format("%Y-%m-%d").to_string();
    let date = |k: &str| v[k].as_str().filter(|d| !d.is_empty()).map(str::to_string);
    let (start, end) = (date("start_date"), date("end_date"));
    let enabled = v["enabled"].as_bool().unwrap_or(false);
    // On, and today within its dates (dates are whole days, inclusive).
    let replying_now = enabled && start.as_deref().is_none_or(|s| s <= today.as_str()) && end.as_deref().is_none_or(|e| e >= today.as_str());
    let data = json!({
        "enabled": enabled,
        "replying_now": replying_now,
        "first_day": start,
        "last_day": end,
        "subject": v["subject"],
        "body": cut(v["body"].as_str().unwrap_or(""), 10_000).0,
        "reply_interval_hours": v["reply_interval_hours"],
    });
    let summary = if enabled { "The vacation reply is on." } else { "The vacation reply is off." };
    Ok(ToolOutput { text: user_configured(summary, &data), count: Some(1), detail: None })
}

/// A condition in words: `from contains "bob"`.
pub(super) fn condition_text(c: &FilterCondition) -> String {
    let op = c.op.replace('_', " ");
    let value = c.value.as_str();
    match c.field.as_str() {
        "has_attachment" => "has an attachment".to_string(),
        "is_reply" => "is a reply".to_string(),
        "marked_spam" => "is marked as spam by the spam scanner".to_string(),
        "size" => format!("size {op} {value} bytes"),
        field => format!("{} {op} {:?}", field.replace('_', " "), value),
    }
}

/// An action in words: `move to "Work"`, `tag "Receipts"`.
pub(super) fn action_text(a: &FilterAction, tags: &HashMap<String, String>) -> String {
    let value = a.action_value.as_deref().unwrap_or("");
    match a.action_type.as_str() {
        "move" => format!("move to {value:?}"),
        "tag" => format!("tag {:?}", tags.get(value).map_or(value, String::as_str)),
        "forward" => format!("forward to {value}"),
        "mark_read" => "mark read".to_string(),
        "mark_starred" => "mark starred".to_string(),
        "delete" => "delete".to_string(),
        "save_files" => "save attachments to Files".to_string(),
        // Sender, subject and date to one of the user's webhooks (`message.filtered`).
        "notify_webhook" => format!("notify the webhook {value:?} (sender and subject)"),
        other if value.is_empty() => other.replace('_', " "),
        other => format!("{} {value:?}", other.replace('_', " ")),
    }
}

pub(super) async fn list_filters(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    let s = &ctx.services;
    // Rules on the mail server (ManageSieve) are read with the mail login.
    if crate::sieve::server_mode(&s.config) && ctx.session.password.is_empty() {
        return Err(super::super::NO_LOGIN.into());
    }
    let mut rules = outcome(crate::filters::current_rules(&s.config, &ctx.session, &s.db_pool_manager).await).await?;
    let tags: HashMap<String, String> = user_db(ctx, |c| db::tags::list_tags(c).map_err(String::from)).await?.into_iter().map(|t| (t.id, t.name)).collect();
    // A rule's webhook by its name, as Settings shows it.
    let hooks: HashMap<String, String> = user_db(ctx, |c| db::webhooks::list(c).map_err(String::from)).await?.into_iter().map(|h| (h.id, h.name)).collect();
    let action = |a: &FilterAction| match a.action_value.as_deref().and_then(|v| hooks.get(v)) {
        Some(name) if a.action_type == crate::webhooks::filtered::ACTION => format!("notify the webhook {name:?} (sender and subject)"),
        _ => action_text(a, &tags),
    };
    rules.sort_by_key(|r| r.priority);
    let rows: Vec<Value> = rules
        .iter()
        .map(|r| {
            let mut row = json!({
                "id": r.id,
                "name": r.name,
                "enabled": r.enabled,
                "match": if r.match_mode == "any" { "any" } else { "all" },
                "conditions": r.conditions.iter().map(condition_text).collect::<Vec<_>>(),
                "actions": r.actions.iter().map(action).collect::<Vec<_>>(),
                "stop_after": r.stop_processing,
                "agent": r.agent,
            });
            if let Some(raw) = r.raw.as_deref() {
                row["sieve"] = json!(cut(raw, 4000).0);
                row["conditions"] = json!([]);
                row["actions"] = json!([]);
            }
            row
        })
        .collect();
    let count = rows.len();
    let data = json!({ "where": if crate::sieve::server_mode(&s.config) { "mail server (Sieve)" } else { "Rave" }, "filters": rows });
    Ok(ToolOutput { text: user_configured(&format!("{count} filters, in the order they run."), &data), count: Some(count as i64), detail: None })
}

pub(super) async fn list_tags(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    // Also makes tags of keywords other mail programs set, as the web's list does.
    let (tags, agent) = user_db(ctx, |c| Ok((db::tags::list_tags(c)?, db::tags::agent_tag_ids(c)?))).await?;
    let rows: Vec<Value> = tags
        .iter()
        .map(|t| {
            json!({ "name": t.name, "color": t.color, "messages": t.message_count, "unread": t.unread_count, "files": t.file_count, "notes": t.note_count, "agent": agent.contains(&t.id) })
        })
        .collect();
    let count = rows.len();
    Ok(ToolOutput { text: user_configured(&format!("{count} tags."), &json!({ "tags": rows })), count: Some(count as i64), detail: None })
}
