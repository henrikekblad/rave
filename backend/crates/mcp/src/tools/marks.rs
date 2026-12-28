//! Labels, milestones and card numbers in the task tools (docs/tasks.md
//! "Labels, milestones and numbers"): `list_tasks` shows a task's number,
//! labels and milestone by name and the lists' definitions, and filters by
//! them; `create_task` and `update_task` set them; `set_board_labels`,
//! `set_board_milestones` and `release_board` change the definitions (and
//! release archives the Done cards) as the web's own routes do
//! (`crate::tasks::marks`), so a shared board's go to its room, for managers
//! only. Names come from the board (on a shared board, from other members):
//! they reach the agent only inside the untrusted block.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{ToolCtx, ToolDef, ToolError, ToolOutput, outcome, untrusted, user_db};
use crate::auth::app_tokens::SCOPE_TASKS_WRITE;
use crate::tasks::marks::{self, LabelInput, Marks, MilestoneInput};
use crate::tasks::ops::def_error;
use crate::tasks::Backends;

pub(super) const SET_BOARD_LABELS: ToolDef = ToolDef {
    name: "set_board_labels",
    title: "Set a board's labels",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Set the labels of a task list's board, as Labels in Rave does: give all of them, in order. Keep an \
existing label by its id (from list_tasks), rename or recolour it; a label without an id is new; one left out is removed \
from the board (cards lose it). color: gray, blue, red, green, yellow, purple, pink, orange or teal. At most 50, names up \
to 60 characters, each name once. On Rave's own and CalDAV lists a label is the tasks' category of that name (renaming one \
renames the category in its tasks). On a shared board only its managers can change labels.",
    schema: || {
        json!({ "type": "object", "properties": {
            "list_id": { "type": "integer" },
            "labels": { "type": "array", "maxItems": 50, "items": { "type": "object", "properties": {
                "id": { "type": "string", "description": "An existing label's id; omit for a new label" },
                "name": { "type": "string" },
                "color": { "type": "string", "enum": ["gray", "blue", "red", "green", "yellow", "purple", "pink", "orange", "teal"] }
            }, "required": ["name"] } }
        }, "required": ["list_id", "labels"] })
    },
    run: run!(set_board_labels),
};

pub(super) const SET_BOARD_MILESTONES: ToolDef = ToolDef {
    name: "set_board_milestones",
    title: "Set a board's milestones",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Set the milestones (releases) of a task list's board, as Milestones in Rave does: give all of them. \
Keep an existing milestone by its id (from list_tasks); one without an id is new; one left out is removed (cards lose it). \
date: YYYY-MM-DD (planned, or released on); released: true once it is out. At most 50, names up to 60 characters, each \
name once. Milestones are kept in Rave (on a shared board in its room, for everyone on it); on a shared board only its \
managers can change them.",
    schema: || {
        json!({ "type": "object", "properties": {
            "list_id": { "type": "integer" },
            "milestones": { "type": "array", "maxItems": 200, "items": { "type": "object", "properties": {
                "id": { "type": "string", "description": "An existing milestone's id; omit for a new one" },
                "name": { "type": "string" },
                "date": { "type": ["string", "null"], "description": "YYYY-MM-DD" },
                "released": { "type": "boolean", "default": false }
            }, "required": ["name"] } }
        }, "required": ["list_id", "milestones"] })
    },
    run: run!(set_board_milestones),
};

pub(super) const RELEASE_BOARD: ToolDef = ToolDef {
    name: "release_board",
    title: "Archive a board's done cards as a release",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Archive the done cards of a task list's board as a release, as Archive done as release in Rave does: \
every card in the board's Done column (not already archived) that has this milestone or none gets the milestone and is \
archived, and the milestone is marked released; cards in Done with another milestone stay there, as they are. milestone: a milestone's id or name (from list_tasks); a name the board does not have makes a new one. \
date: YYYY-MM-DD, when it was released (default: the milestone's own date, else today). Returns how many cards were \
archived and the milestone (id, name, released: its date). Archived cards stay in list_tasks with archived; find them by \
milestone with status all. On a shared board only its managers can do this.",
    schema: || {
        json!({ "type": "object", "properties": {
            "list_id": { "type": "integer" },
            "milestone": { "type": "string", "description": "A milestone's id or name; a new name makes one" },
            "date": { "type": "string", "description": "YYYY-MM-DD: released on (default: its date, else today)" }
        }, "required": ["list_id", "milestone"] })
    },
    run: run!(release_board),
};

/// The labels and milestones of the lists `ids`.
pub(super) async fn of_lists(ctx: &ToolCtx, ids: Vec<i64>) -> Result<HashMap<i64, Marks>, ToolError> {
    user_db(ctx, move |c| {
        let mut out = HashMap::new();
        for id in ids {
            out.insert(id, marks::of_list(c, id)?);
        }
        Ok(out)
    })
    .await
}

/// A list's labels and milestones as agents see them (none: left out).
pub(super) fn list_json(row: &mut Value, m: &Marks) {
    if !m.labels.is_empty() {
        row["labels"] = m.labels.iter().map(|l| json!({ "id": l.id, "name": l.name, "color": l.color })).collect();
    }
    if !m.milestones.is_empty() {
        row["milestones"] = m.milestones.iter().map(|x| json!({ "id": x.id, "name": x.name, "date": x.date, "state": x.state })).collect();
    }
}

/// Add a task's number, labels and milestone (by name) to its row; labels
/// the board does not define are left out.
pub(super) fn mark(row: &mut Value, t: &Value, m: Option<&Marks>) {
    if let Some(n) = t["number"].as_i64() {
        row["number"] = json!(n);
    }
    let Some(m) = m else { return };
    let labels: Vec<&str> = t["labels"].as_array().into_iter().flatten().filter_map(|id| m.label(id.as_str()?)).map(|l| l.name.as_str()).collect();
    if !labels.is_empty() {
        row["labels"] = json!(labels);
    }
    if let Some(ms) = t["milestone"].as_str().and_then(|id| m.milestone(id)) {
        row["milestone"] = json!(ms.name);
    }
}

/// [`mark`] for one task row (its list's definitions read for it).
pub(super) async fn mark_one(ctx: &ToolCtx, row: &mut Value, t: &Value) -> Result<(), ToolError> {
    let Some(list) = t["list_id"].as_i64() else { return Ok(()) };
    let m = of_lists(ctx, vec![list]).await?;
    mark(row, t, m.get(&list));
    Ok(())
}

/// A label as an agent sets it: `id` keeps an existing one, none makes a
/// new one.
#[derive(Deserialize)]
pub(super) struct LabelArg {
    id: Option<String>,
    #[serde(default)]
    name: String,
    color: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct MilestoneArg {
    id: Option<String>,
    #[serde(default)]
    name: String,
    date: Option<String>,
    released: Option<bool>,
}

fn defs(v: &Value, list_id: i64) -> Value {
    let mut out = json!({ "list_id": list_id });
    let labels: Vec<Value> = v["labels"].as_array().cloned().unwrap_or_default();
    let milestones: Vec<Value> = v["milestones"].as_array().cloned().unwrap_or_default();
    out["labels"] = labels.iter().map(|l| json!({ "id": l["id"], "name": l["name"], "color": l["color"] })).collect();
    out["milestones"] = milestones.iter().map(|m| json!({ "id": m["id"], "name": m["name"], "date": m["date"], "state": m["state"] })).collect();
    out
}

/// Set a list's labels, as the board's Labels editor does.
pub(super) async fn set_labels(ctx: &ToolCtx, list_id: i64, labels: Vec<LabelArg>) -> Result<Value, ToolError> {
    let input: Vec<LabelInput> = labels
        .iter()
        .map(|l| LabelInput {
            id: l.id.as_deref().map(str::trim).filter(|i| !i.is_empty()).map(str::to_string),
            name: l.name.clone(),
            color: l.color.as_deref().map(|c| c.trim().to_lowercase()),
        })
        .collect();
    let set = marks::set_labels(&Backends::global(), &ctx.services.db_pool_manager, &ctx.session.user_hash, list_id, input).await;
    let v = outcome(set.map_err(def_error))
        .await
        .map(|view| serde_json::to_value(view).unwrap_or(Value::Null))
        .map_err(|e| ToolError {
            message: format!(
                "{} (at most {} labels, names up to {} characters and different from each other, colours: {})",
                e.message,
                marks::MAX_LABELS,
                marks::MAX_NAME_CHARS,
                marks::LABEL_COLORS.join(", ")
            ),
            ..e
        })?;
    Ok(defs(&v, list_id))
}

/// Set a list's milestones, as the board's Milestones editor does.
pub(super) async fn set_milestones(ctx: &ToolCtx, list_id: i64, milestones: Vec<MilestoneArg>) -> Result<Value, ToolError> {
    let input: Vec<MilestoneInput> = milestones
        .iter()
        .map(|m| MilestoneInput {
            id: m.id.as_deref().map(str::trim).filter(|i| !i.is_empty()).map(str::to_string),
            name: m.name.clone(),
            date: m.date.clone(),
            state: Some((if m.released == Some(true) { marks::RELEASED } else { marks::OPEN }).to_string()),
        })
        .collect();
    let set = marks::set_milestones(&ctx.services.db_pool_manager, &ctx.session.user_hash, list_id, input).await;
    let v = outcome(set.map_err(def_error))
        .await
        .map(|view| serde_json::to_value(view).unwrap_or(Value::Null))
        .map_err(|e| ToolError {
            message: format!(
                "{} (at most {} milestones, {} of them open, names up to {} characters and different from each other, dates YYYY-MM-DD)",
                e.message,
                marks::MAX_MILESTONES,
                marks::MAX_OPEN_MILESTONES,
                marks::MAX_NAME_CHARS
            ),
            ..e
        })?;
    Ok(defs(&v, list_id))
}

/// *Archive done as release…* (the web's own route, so on a shared board
/// only managers, and its cards change in its room): every card in the
/// board's Done column gets the milestone (an id or name; a new name makes
/// one) and is archived (only cards with this milestone or none; others
/// stay in Done), and the milestone is marked released on `date`
/// (default: the one it has, else today). Returns how many cards were
/// archived and the milestone.
pub(super) async fn release(ctx: &ToolCtx, list_id: i64, milestone: &str, date: Option<String>) -> Result<Value, ToolError> {
    // As the web's route takes the date: blank is none.
    let date = date.as_deref().map(str::trim).filter(|d| !d.is_empty());
    let released = marks::release(&ctx.services.db_pool_manager, &ctx.session.user_hash, list_id, milestone, date).await;
    let v = outcome(released.map_err(def_error))
        .await
        .map(|(board, archived)| json!({ "board": board, "archived": archived }))
        .map_err(|e| ToolError { message: format!("{} (milestone: a name up to {} characters or an id, date YYYY-MM-DD)", e.message, marks::MAX_NAME_CHARS), ..e })?;
    let want = milestone.trim();
    let all = v["board"]["milestones"].as_array().cloned().unwrap_or_default();
    let found = all
        .iter()
        .find(|m| m["id"] == want)
        .or_else(|| all.iter().find(|m| m["name"].as_str().is_some_and(|n| n.to_lowercase() == want.to_lowercase())));
    Ok(json!({
        "list_id": list_id,
        "archived": v["archived"],
        "milestone": found.map(|m| json!({ "id": m["id"], "name": m["name"], "released": m["date"], "state": m["state"] })),
    }))
}

#[derive(Deserialize)]
struct SetLabelsArgs {
    list_id: i64,
    labels: Vec<LabelArg>,
}

async fn set_board_labels(ctx: &ToolCtx, a: SetLabelsArgs) -> Result<ToolOutput, ToolError> {
    let data = set_labels(ctx, a.list_id, a.labels).await?;
    Ok(ToolOutput { text: untrusted("The board's labels and milestones now:", &data), count: Some(1), detail: Some(json!({ "list_id": a.list_id })) })
}

#[derive(Deserialize)]
struct SetMilestonesArgs {
    list_id: i64,
    milestones: Vec<MilestoneArg>,
}

async fn set_board_milestones(ctx: &ToolCtx, a: SetMilestonesArgs) -> Result<ToolOutput, ToolError> {
    let data = set_milestones(ctx, a.list_id, a.milestones).await?;
    Ok(ToolOutput { text: untrusted("The board's labels and milestones now:", &data), count: Some(1), detail: Some(json!({ "list_id": a.list_id })) })
}

#[derive(Deserialize)]
struct ReleaseArgs {
    list_id: i64,
    milestone: String,
    date: Option<String>,
}

async fn release_board(ctx: &ToolCtx, a: ReleaseArgs) -> Result<ToolOutput, ToolError> {
    let data = release(ctx, a.list_id, &a.milestone, a.date).await?;
    let n = data["archived"].as_u64().unwrap_or(0);
    Ok(ToolOutput {
        text: untrusted("Done cards archived as a release:", &data),
        count: Some(n as i64),
        detail: Some(json!({ "list_id": a.list_id, "archived": n, "milestone": data["milestone"]["id"] })),
    })
}
