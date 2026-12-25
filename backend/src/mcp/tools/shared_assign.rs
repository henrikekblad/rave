//! A shared mailbox's assignments for agents (board #262,
//! `crate::shared_mailbox::assign`): who a conversation is assigned to and
//! who answered it (`mail.read`), and assigning it (`mail.organize`, which
//! already lets an agent change mail there for a member with *Can edit*).
//! Only in shared mailboxes the token reaches.

use serde::Deserialize;
use serde_json::{Value, json};

use super::mailbox::{check_uids, require_folder, uids_schema};
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, outcome, untrusted, user_db};
use crate::auth::app_tokens::{SCOPE_MAIL_ORGANIZE, SCOPE_MAIL_READ};
use crate::db;

pub(super) const GET_ASSIGNMENTS: ToolDef = ToolDef {
    name: "get_assignments",
    title: "Who handles shared mail",
    scope: SCOPE_MAIL_READ,
    needs_login: true,
    read_only: true,
    description: "In a shared mailbox (folders list_folders marks shared_mailbox): for these messages, which member \
their conversation is assigned to (and by whom), and which members answered it from Rave, newest first. Messages with \
neither are left out.",
    schema: || uids_schema(json!({}), &[]),
    run: run!(get_assignments),
};

pub(super) const ASSIGN: ToolDef = ToolDef {
    name: "assign_conversations",
    title: "Assign shared mail",
    scope: SCOPE_MAIL_ORGANIZE,
    needs_login: true,
    read_only: false,
    description: "In a shared mailbox where the user can edit: assign the conversations of these messages to a member \
(their login; members who can edit only), or to nobody (assignee null or left out). The member is notified when it is \
not the user. get_assignments shows the members' logins.",
    schema: || {
        uids_schema(
            json!({ "assignee": { "type": ["string", "null"], "description": "The member's login, or null for nobody" } }),
            &[],
        )
    },
    run: run!(assign),
};

#[derive(Deserialize)]
struct Args {
    folder: String,
    uids: Vec<u32>,
}

#[derive(Deserialize)]
struct AssignArgs {
    folder: String,
    uids: Vec<u32>,
    #[serde(default)]
    assignee: Option<String>,
}

fn only_shared(folder: &str) -> Result<i64, ToolError> {
    crate::shared_mailbox::root_of(folder)
        .map(|r| r.mailbox_id)
        .ok_or_else(|| ToolError::from("Assignments exist in shared mailboxes only (folders list_folders marks shared_mailbox)"))
}

async fn get_assignments(ctx: &ToolCtx, a: Args) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    let id = only_shared(&a.folder)?;
    require_folder(ctx, &a.folder).await?;
    outcome(crate::messages::access::may_read(&ctx.session, &a.folder)).await?;
    let (folder, uids) = (a.folder.clone(), a.uids.clone());
    let keys: Vec<(u32, String)> = user_db(ctx, move |c| {
        let mut out = Vec::new();
        for uid in uids {
            if let Some((thread, _)) = db::mute::thread_of(c, &folder, uid)? {
                out.push((uid, thread));
            }
        }
        Ok(out)
    })
    .await?;
    let mut threads: Vec<String> = keys.iter().map(|(_, t)| t.clone()).collect();
    threads.sort();
    threads.dedup();
    let found = outcome(crate::shared_mailbox::assign::conversations(&ctx.services.server_db, id, threads).await).await?;
    let rows: Vec<Value> = keys
        .iter()
        .filter_map(|(uid, thread)| {
            let c = found.iter().find(|c| c.thread == *thread)?;
            Some(json!({
                "uid": uid,
                "assigned_to": c.assigned.as_ref().map(|x| &x.assignee),
                "assigned_by": c.assigned.as_ref().map(|x| &x.assigned_by),
                "answered_by": c.answers.iter().map(|x| json!({ "member": x.member, "at": x.answered_at, "agent": x.agent })).collect::<Vec<_>>(),
            }))
        })
        .collect();
    let n = rows.len() as i64;
    // Logins and agents' token names only; no mail content.
    Ok(ToolOutput { text: untrusted("Assignments", &json!({ "folder": a.folder, "messages": rows })), count: Some(n), detail: None })
}

async fn assign(ctx: &ToolCtx, a: AssignArgs) -> Result<ToolOutput, ToolError> {
    check_uids(&a.uids)?;
    only_shared(&a.folder)?;
    require_folder(ctx, &a.folder).await?;
    let s = &ctx.services;
    let done = crate::shared_mailbox::assign::assign(&s.server_db, &s.db_pool_manager, &s.event_bus, &ctx.session, &a.folder, &a.uids, a.assignee.as_deref()).await;
    let done = outcome(done).await?;
    let n = done.threads.len() as i64;
    Ok(ToolOutput { text: json!({ "conversations": done.threads.len(), "assigned_to": done.assignee }).to_string(), count: Some(n), detail: None })
}
