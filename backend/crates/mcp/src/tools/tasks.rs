//! Tasks (`tasks.read`, `tasks.write`): listing, reading, creating,
//! changing, claiming and deleting tasks in any kind of list (`crate::tasks`).

use serde::Deserialize;
use serde_json::{Value, json};

use super::user_zone;
use super::fid;
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, parse, cut, outcome, untrusted, user_db, AUDIT_NAME_CHARS, MAX_TASKS, MAX_TASK_CHANGES};
use crate::auth::app_tokens::{SCOPE_MAIL_READ, SCOPE_TASKS_READ, SCOPE_TASKS_WRITE};
use crate::db;
use crate::tasks::ops::{self, MailRef, TaskBody, TasksQuery};

pub(super) const LIST_TASKS: ToolDef = ToolDef {
    name: "list_tasks",
    title: "List tasks",
    scope: SCOPE_TASKS_READ,
    needs_login: false,
    read_only: true,
    description: "The user's task lists (Rave's own, CalDAV and Google Tasks) and their tasks: title, notes, due date \
(all-day YYYY-MM-DD, or a local time in due_zone), priority (1 high .. 9 low, 0 none), completed, parent (subtasks), and \
the mail a task was made from (folder and uid for get_message; only with the scope mail.read). Open tasks by default; filter by list or due range. \
A list shown as a board has its columns in order (id, name, and the status a card there gets; null: a column of its own, \
the task stays open); its tasks have their column, and their position in it (1 = top) or archived (taken off the board). \
assignees: who a task is assigned to (Matrix IDs on a shared board; \"me\", the user, on other lists), and assigned_to_me. \
Each task has its number on its list's board (number, shown as #12), its labels and its milestone (by name); each list its \
labels (name, colour) and milestones (name, date, state open or released). Filter by label, milestone (a name; none; open \
for any open milestone) or number, e.g. the cards of a release with milestone and status all. \
links: the task's links to other cards of its list (type blocks, blocked_by or related; card: the other card's number; \
done: whether that card is done), and blocked: blocked by a card that is not done. comment_count: the task's comments \
(read them with list_task_comments) and last_comment_at: when the newest was written (UTC; null: none). \
change (null: none): what someone else changed on the card since the user last looked (new, assigned to \
the user, moved_from: the column id it left, comments: new ones, edited; by: who, agent: an agent with the user's account; \
on a list that is not shared only agents' changes are noted, by empty). \
At most 200 tasks a call, ordered by list, card number and id; total counts all matches, and next_cursor (null on the \
last page) is the cursor for the next page. archived: include (default), exclude or only cards taken off the board. \
Notes are cut to their first 1000 characters here: a cut one has notes_truncated true and notes_chars, its full length; \
get_task gives them whole. Never write cut notes back with update_task (that would cut the stored notes).",
    schema: || {
        json!({ "type": "object", "properties": {
            "list_id": { "type": "integer", "description": "One list (ids from the lists in the result)" },
            "cursor": { "type": "string", "description": "next_cursor of the previous page" },
            "archived": { "type": "string", "enum": ["include", "exclude", "only"], "default": "include", "description": "Cards taken off the board: with the others, left out, or only them" },
            "status": { "type": "string", "enum": ["open", "completed", "all"], "default": "open" },
            "due_from": { "type": "string", "description": "YYYY-MM-DD: due on or after" },
            "due_to": { "type": "string", "description": "YYYY-MM-DD: due on or before" },
            "label": { "type": "string", "description": "Only tasks with this label (its name or id)" },
            "milestone": { "type": "string", "description": "Only tasks of this milestone (its name or id); none: without one; open: of any open milestone" },
            "number": { "type": "integer", "minimum": 1, "description": "The card with this number (#12) on its list's board" }
        } })
    },
    run: run!(list_tasks),
};

pub(super) const GET_TASK: ToolDef = ToolDef {
    name: "get_task",
    title: "Read a task",
    scope: SCOPE_TASKS_READ,
    needs_login: false,
    read_only: true,
    description: "One task by its id (task_id from list_tasks), with the same fields as list_tasks gives it but its \
notes whole (list_tasks cuts them to 1000 characters; a card holds up to 8000 on a shared board, 50000 on other lists): \
read a task here before changing its notes with update_task. comment_count and last_comment_at as in list_tasks; \
the comments themselves with list_task_comments.",
    schema: || json!({ "type": "object", "properties": { "task_id": { "type": "string" } }, "required": ["task_id"] }),
    run: run!(get_task),
};

pub(super) const CREATE_TASK: ToolDef = ToolDef {
    name: "create_task",
    title: "Create a task",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Add a task to one of the user's task lists (default: Rave's own default list). Optionally made from a \
message (folder and uid; needs the scope mail.read as well): the task then links back to it, and its title defaults to \
the subject. due: YYYY-MM-DD for a day, \
or YYYY-MM-DDTHH:MM local in time_zone (not for Google lists, which keep the date only). column (an id or name from \
list_tasks) puts it in that column of the list's board, at position top or bottom (default), as moving the card there does: \
the task gets the column's status. assignees as in update_task, checked before the task is made; labels and milestone \
as in update_task, set once it is made.",
    schema: || {
        json!({ "type": "object", "properties": {
            "title": { "type": "string" },
            "notes": { "type": "string" },
            "due": { "type": "string" },
            "time_zone": { "type": "string", "description": "IANA zone of a due time; default: the user's calendar zone" },
            "priority": { "type": "integer", "minimum": 0, "maximum": 9 },
            "list_id": { "type": "integer" },
            "parent_id": { "type": "string", "description": "Make it a subtask of this task (same list)" },
            "folder": { "type": "string", "description": "The message it is made from (with uid)" },
            "uid": { "type": "integer", "minimum": 1 },
            "column": { "type": "string", "description": "A column of the list's board: its id, or its name (any case)" },
            "position": { "type": "string", "enum": ["top", "bottom"], "default": "bottom", "description": "Where in the column" },
            "assignees": { "type": "array", "items": { "type": "string" }, "maxItems": 20,
                "description": "Who it is assigned to: Matrix IDs of a shared board's members, or \"me\" (the only choice on a list that is not shared)" },
            "labels": { "type": "array", "items": { "type": "string" }, "maxItems": 20, "description": "Labels of the list's board (names or ids)" },
            "milestone": { "type": "string", "description": "A milestone of the list's board (its name or id)" }
        } })
    },
    run: run!(create_task),
};

pub(super) const COMPLETE_TASK: ToolDef = ToolDef {
    name: "complete_task",
    title: "Complete a task",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Mark a task done (or, with completed false, not done again). Synced tasks are changed on their server too.",
    schema: || {
        json!({ "type": "object", "properties": {
            "task_id": { "type": "string" },
            "completed": { "type": "boolean", "default": true }
        }, "required": ["task_id"] })
    },
    run: run!(complete_task),
};

pub(super) const UPDATE_TASK: ToolDef = ToolDef {
    name: "update_task",
    title: "Change a task",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Change the fields given of a task (only those; others stay as they are, also what other apps wrote). \
due null removes the due date. Synced tasks are changed on their server too; if someone changed the same field there \
meanwhile, the change is refused as a conflict and the task's current version is kept: read it again with list_tasks. \
column moves the card to that column of its list's board (an id or name from list_tasks), position to the top or bottom \
of it (default bottom; position alone: within its column), as the user's drag does: a column with a status sets the task's \
status (done ticks it off), a column of its own keeps it open; an archived card comes back on the board. \
archived true archives the card (takes it off its board, as Archive in Rave does; it keeps its column and status), false \
brings it back to its column; with column, the card is moved first. \
assignees sets who it is assigned to: Matrix IDs of a shared board's members, or \"me\" (the user; the only choice on a \
list that is not shared); [] or null unassigns it. To take a task without overwriting someone else's, use claim_task. \
labels sets all of its labels (names or ids of its list's labels, from list_tasks; [] or null: none) and milestone its \
milestone (a name or id; null: none). On Rave's own and CalDAV lists labels are the task's categories (other apps see them); \
milestones and Google lists' labels are kept in Rave. \
links sets all of its links to other cards of the same list ([{type, card}]: type blocks, blocked_by or related, card the \
other card's number from list_tasks; [] or null: none); a link the other card holds is changed there. \
notes_append adds text to the notes as they are when the change is written, on a line of its own (a blank line after \
notes already there), without reading them first; not with notes. Notes that would then be too long are refused, not \
cut (a shared board's card holds 8000 characters). notes replaces all of the notes: list_tasks shows only their first \
1000 characters (notes_truncated), so read them whole with get_task first; notes that are just that cut part of longer \
notes are refused.",
    schema: update_task_schema,
    run: run!(update_task),
};

pub(super) const UPDATE_TASKS: ToolDef = ToolDef {
    name: "update_tasks",
    title: "Change several tasks",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Several update_task changes in one call (at most 50; it counts as one call against the token's \
rate limit): changes is a list of update_task's arguments, each with its task_id. They are made in order, each as \
update_task makes it; one that fails does not stop the others. As there, notes replaces the whole notes, which \
list_tasks cuts to 1000 characters: read them with get_task first (or use notes_append). Returns, per change in order, ok and the task (id, number, \
title, completed, column, position, archived, milestone) or the error.",
    schema: || {
        json!({ "type": "object", "properties": {
            "changes": { "type": "array", "minItems": 1, "maxItems": MAX_TASK_CHANGES, "items": update_task_schema() }
        }, "required": ["changes"] })
    },
    run: run!(update_tasks),
};

pub(super) const CLAIM_TASK: ToolDef = ToolDef {
    name: "claim_task",
    title: "Claim a task",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Take a task for the user this token belongs to, before working on it: it is assigned to them only \
if no one has it yet (or they have it already); otherwise nothing changes and the answer says who has it (status taken). \
Two claims at the same moment on this Rave server: one wins, the other gets taken. On a shared board a claim made at the \
same moment through another Matrix server shows only once the homeserver confirms the change: Rave waits for that (up \
to about ten seconds), then reads the card from the homeserver and answers taken if the other came first, or \
unconfirmed if the confirmation is still out or the card could not be read (check again with list_tasks). Even a \
claimed card can still go to a claim that had not yet reached the user's homeserver: check with list_tasks before long \
work. start true moves the card to its board's in-progress column (status IN-PROCESS) once the claim \
holds; column moves it to that column instead (an id or name from list_tasks).",
    schema: || {
        json!({ "type": "object", "properties": {
            "task_id": { "type": "string" },
            "start": { "type": "boolean", "default": false, "description": "Also move the card to the in-progress column" },
            "column": { "type": "string", "description": "Also move the card to this column of the list's board" }
        }, "required": ["task_id"] })
    },
    run: run!(claim_task),
};

pub(super) const DELETE_TASK: ToolDef = ToolDef {
    name: "delete_task",
    title: "Delete a task",
    scope: SCOPE_TASKS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Delete a task (and its subtasks), as Rave's task list does. Synced tasks are deleted on their server \
too. Only when the user has asked for it; completing a task is usually what they want.",
    schema: || json!({ "type": "object", "properties": { "task_id": { "type": "string" } }, "required": ["task_id"] }),
    run: run!(delete_task),
};

/// update_task's arguments (also each change of update_tasks).
fn update_task_schema() -> Value {
    json!({ "type": "object", "properties": {
        "task_id": { "type": "string" },
        "title": { "type": "string" },
        "notes": { "type": "string" },
        "notes_append": { "type": "string", "description": "Added to the notes as they are then, on a line of its own; not with notes" },
        "due": { "type": ["string", "null"] },
        "time_zone": { "type": "string" },
        "priority": { "type": "integer", "minimum": 0, "maximum": 9 },
        "completed": { "type": "boolean" },
        "column": { "type": "string", "description": "A column of the list's board: its id, or its name (any case)" },
        "position": { "type": "string", "enum": ["top", "bottom"], "description": "Where in the column (default bottom)" },
        "archived": { "type": "boolean", "description": "true: archive the card (off the board); false: bring it back" },
        "assignees": { "type": ["array", "null"], "items": { "type": "string" }, "maxItems": 20,
            "description": "Matrix IDs of a shared board's members, or \"me\"; [] or null: no one" },
        "labels": { "type": ["array", "null"], "items": { "type": "string" }, "maxItems": 20, "description": "All its labels (names or ids); [] or null: none" },
        "milestone": { "type": ["string", "null"], "description": "Its milestone (a name or id); null: none" },
        "links": { "type": ["array", "null"], "maxItems": 50, "description": "All its links to other cards of its list; [] or null: none",
            "items": { "type": "object", "properties": {
                "type": { "type": "string", "enum": ["blocks", "blocked_by", "related"] },
                "card": { "type": "integer", "minimum": 1, "description": "The other card's number (#12)" }
            }, "required": ["type", "card"] } }
    }, "required": ["task_id"] })
}

/// The most characters of a task's notes `list_tasks` (and the answers of
/// the task writes) show; `get_task` gives them whole.
pub const LIST_NOTES_CHARS: usize = 1000;

/// A task as agents see it (notes cut to [`LIST_NOTES_CHARS`], marked
/// `notes_truncated` with their full length `notes_chars` when cut). The
/// mail it was made from (folder, uid, Message-ID) only for a token that may
/// read mail: a `tasks.*`-only token learns nothing about the mailbox
/// through tasks.
pub(super) fn task_row(ctx: &ToolCtx, t: &Value) -> Value {
    task_row_with(ctx, t, Some(LIST_NOTES_CHARS))
}

/// [`task_row`] with the notes cut to `max` characters (`None`: whole).
fn task_row_with(ctx: &ToolCtx, t: &Value, max: Option<usize>) -> Value {
    let mail = if crate::auth::app_tokens::has_scope(&ctx.token.scope, SCOPE_MAIL_READ) { t["mail"].clone() } else { Value::Null };
    let full = t["notes"].as_str().unwrap_or("");
    let (notes, notes_cut) = match max {
        Some(max) => cut(full, max),
        None => (full.to_string(), false),
    };
    let mut row = json!({
        "id": t["id"],
        "list_id": t["list_id"],
        "title": t["title"],
        "notes": notes,
        "due": t["due"],
        "due_all_day": t["due_all_day"],
        "due_zone": t["due_zone"],
        "priority": t["priority"],
        "completed": t["completed"],
        "completed_at": t["completed_at"],
        "parent_id": t["parent_id"],
        "mail": mail,
        "assignees": t["assignees"],
        "assigned_to_me": t["assigned_to_me"],
        "number": t["number"],
        "links": link_rows(t),
        "blocked": t["blocked"],
        "comment_count": t["comment_count"],
        "last_comment_at": t["last_comment_at"],
        // What someone else (or an agent) changed on the card since the user last looked.
        "change": t["change"],
    });
    if notes_cut {
        // Never written back as the notes: get_task has them whole.
        row["notes_truncated"] = json!(true);
        row["notes_chars"] = json!(full.chars().count());
    }
    row
}

/// Whether `notes` is what [`task_row`] shows of `stored` when it cuts them
/// (the first [`LIST_NOTES_CHARS`] characters, maybe with trailing space
/// trimmed or a cut marker after them): written back, they would lose the
/// rest of the notes.
fn is_cut_notes(notes: &str, stored: &str) -> bool {
    let (shown, was_cut) = cut(stored, LIST_NOTES_CHARS);
    if !was_cut {
        return false;
    }
    let mut given = notes.trim_end();
    for marker in ["[...]", "[…]", "...", "…"] {
        if let Some(rest) = given.strip_suffix(marker) {
            given = rest.trim_end();
            break;
        }
    }
    !given.is_empty() && given == shown.trim_end()
}

/// A task's links as agents see them: the other card's number, not its
/// title (`list_tasks` has that card).
fn link_rows(t: &Value) -> Value {
    t["links"].as_array().into_iter().flatten().map(|l| json!({ "type": l["type"], "card": l["card"], "done": l["done"] })).collect()
}

#[derive(Deserialize)]
struct ListTasksArgs {
    list_id: Option<i64>,
    status: Option<String>,
    due_from: Option<String>,
    due_to: Option<String>,
    label: Option<String>,
    milestone: Option<String>,
    number: Option<i64>,
    archived: Option<String>,
    cursor: Option<String>,
}

/// Where a task is in list_tasks' order (list, card number, id; no number
/// last), none of which a change moves: a page starts after the cursor's.
type TaskKey = (i64, i64, String);

fn task_key(t: &Value) -> TaskKey {
    (t["list_id"].as_i64().unwrap_or(0), t["number"].as_i64().unwrap_or(i64::MAX), t["id"].as_str().unwrap_or("").to_string())
}

fn cursor_of(k: &TaskKey) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json!([k.0, k.1, k.2]).to_string())
}

fn key_of_cursor(c: &str) -> Option<TaskKey> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(c.trim()).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    Some((v[0].as_i64()?, v[1].as_i64()?, v[2].as_str()?.to_string()))
}

/// A task as the web's routes answer it, for the rows built from it.
fn task_json(t: crate::tasks::store::TaskView) -> Value {
    serde_json::to_value(t).unwrap_or(Value::Null)
}

async fn list_tasks(ctx: &ToolCtx, a: ListTasksArgs) -> Result<ToolOutput, ToolError> {
    let archived = a.archived.as_deref().unwrap_or("include");
    if !matches!(archived, "include" | "exclude" | "only") {
        return Err("archived is include, exclude or only".into());
    }
    let after = match a.cursor.as_deref().filter(|c| !c.trim().is_empty()) {
        Some(c) => Some(key_of_cursor(c).ok_or("Invalid cursor: pass next_cursor of the previous page")?),
        None => None,
    };
    let pool = &ctx.services.db_pool_manager;
    let lists = outcome(ops::lists(pool, &ctx.session.user_hash).await).await?;
    let q = TasksQuery {
        list_id: a.list_id,
        status: Some(a.status.unwrap_or_else(|| "open".to_string())),
        due_from: a.due_from,
        due_to: a.due_to,
        q: None,
        label: a.label,
        milestone: a.milestone,
        number: a.number,
    };
    let tasks = outcome(ops::list(pool, &ctx.session.user_hash, q).await).await?;
    // Read as the routes answer them (the rows are made from that).
    let mut all: Vec<Value> = tasks.into_iter().map(|t| serde_json::to_value(t).unwrap_or(Value::Null)).collect();
    let lists: Vec<Value> = lists.into_iter().map(|l| serde_json::to_value(l).unwrap_or(Value::Null)).collect();
    // The boards of the lists asked for: their columns, where each card is.
    let wanted: Vec<(i64, String)> = lists
        .iter()
        .filter_map(|l| Some((l["id"].as_i64()?, l["view"].as_str().unwrap_or("list").to_string())))
        .filter(|(id, _)| a.list_id.is_none_or(|w| w == *id))
        .collect();
    let ids: Vec<i64> = wanted.iter().map(|(id, _)| *id).collect();
    let boards = super::board::boards(ctx, wanted).await?;
    let defs = super::marks::of_lists(ctx, ids).await?;
    if archived != "include" {
        let only = archived == "only";
        all.retain(|t| t["id"].as_str().is_some_and(|id| t["list_id"].as_i64().and_then(|l| boards.get(&l)).is_some_and(|b| b.archived(id)) == only));
    }
    let total = all.len();
    all.sort_by_cached_key(task_key);
    let skip = after.map_or(0, |k| all.partition_point(|t| task_key(t) <= k));
    let page = &all[skip..];
    let next_cursor = (page.len() > MAX_TASKS).then(|| cursor_of(&task_key(&page[MAX_TASKS - 1])));
    let rows: Vec<Value> = page
        .iter()
        .take(MAX_TASKS)
        .map(|t| {
            let mut row = task_row(ctx, t);
            if let Some(b) = t["list_id"].as_i64().and_then(|l| boards.get(&l)) {
                b.mark(&mut row);
            }
            super::marks::mark(&mut row, t, t["list_id"].as_i64().and_then(|l| defs.get(&l)));
            row
        })
        .collect();
    let lists: Vec<Value> = lists
        .iter()
        .map(|l| {
            let mut row = json!({ "id": l["id"], "name": l["name"], "kind": l["kind"], "account": l["account"], "can_write": l["can_write"], "open": l["open"] });
            if let Some(b) = l["id"].as_i64().and_then(|id| boards.get(&id)) {
                row["columns"] = b.columns_json();
            }
            if let Some(m) = l["id"].as_i64().and_then(|id| defs.get(&id)) {
                super::marks::list_json(&mut row, m);
            }
            row
        })
        .collect();
    let count = rows.len();
    let data = json!({ "lists": lists, "total": total, "tasks": rows, "next_cursor": next_cursor });
    let summary = match (&next_cursor, skip) {
        (Some(_), _) => format!("{count} of {total} tasks; more with cursor next_cursor."),
        (None, 0) => format!("{count} tasks."),
        (None, _) => format!("The last {count} of {total} tasks."),
    };
    Ok(ToolOutput { text: untrusted(&summary, &data), count: Some(count as i64), detail: None })
}

#[derive(Deserialize)]
struct GetTaskArgs {
    task_id: String,
}

/// One task with its notes whole (list_tasks cuts them), where it is on its
/// list's board, its labels and milestone, as list_tasks shows them.
async fn get_task(ctx: &ToolCtx, a: GetTaskArgs) -> Result<ToolOutput, ToolError> {
    let id = a.task_id.clone();
    // Only a task of a list the Tasks view shows, as list_tasks.
    let found = user_db(ctx, move |c| {
        let Some(t) = crate::tasks::store::task(c, &id)? else { return Ok(None) };
        let shown = crate::tasks::store::lists(c)?.iter().any(|l| l.id == t.list_id);
        Ok(shown.then_some(t))
    })
    .await?;
    let t = found.ok_or("No such task")?;
    let v = serde_json::to_value(&t).map_err(|_| ToolError::from("Rave could not read the task"))?;
    let mut row = task_row_with(ctx, &v, None);
    super::board::mark_row(ctx, &mut row).await?;
    super::marks::mark_one(ctx, &mut row, &v).await?;
    Ok(ToolOutput { text: untrusted("The task:", &row), count: Some(1), detail: Some(json!({ "task_id": a.task_id })) })
}

/// A due value for the task routes: a day, or a local time with a zone.
async fn task_due(ctx: &ToolCtx, due: &str, zone: Option<&str>) -> Result<(String, bool, Option<String>), ToolError> {
    let due = due.trim();
    if chrono::NaiveDate::parse_from_str(due, "%Y-%m-%d").is_ok() {
        return Ok((due.to_string(), true, None));
    }
    let ok = chrono::NaiveDateTime::parse_from_str(due, "%Y-%m-%dT%H:%M:%S").or_else(|_| chrono::NaiveDateTime::parse_from_str(due, "%Y-%m-%dT%H:%M"));
    let t = ok.map_err(|_| ToolError::from(format!("Not a date (YYYY-MM-DD) or local time (YYYY-MM-DDTHH:MM): {due}")))?;
    let z = user_zone(ctx, zone).await?;
    Ok((t.format("%Y-%m-%dT%H:%M:%S").to_string(), false, Some(z.name().to_string())))
}

#[derive(Deserialize)]
struct CreateTaskArgs {
    title: Option<String>,
    notes: Option<String>,
    due: Option<String>,
    time_zone: Option<String>,
    priority: Option<i64>,
    list_id: Option<i64>,
    parent_id: Option<String>,
    folder: Option<String>,
    uid: Option<u32>,
    column: Option<String>,
    position: Option<String>,
    assignees: Option<Vec<String>>,
    labels: Option<Vec<String>>,
    milestone: Option<String>,
}

async fn create_task(ctx: &ToolCtx, a: CreateTaskArgs) -> Result<ToolOutput, ToolError> {
    // A task made from a message reads it (its subject, its Message-ID):
    // that is reading mail, so it needs mail.read as well.
    if (a.folder.is_some() || a.uid.is_some()) && !crate::auth::app_tokens::has_scope(&ctx.token.scope, SCOPE_MAIL_READ) {
        return Err("A task made from a message (folder and uid) reads that message, which needs the scope mail.read as well \
(this token does not have it). Leave folder and uid out, or create a token with mail.read."
            .into());
    }
    let mail = match (&a.folder, a.uid) {
        (Some(f), Some(uid)) => Some(MailRef { folder_id: fid(ctx, f), uid }),
        (None, None) => None,
        _ => return Err("Give both folder and uid of the message, or neither".into()),
    };
    let mut title = a.title.unwrap_or_default().trim().to_string();
    if title.is_empty()
        && let (Some(f), Some(uid)) = (a.folder.clone(), a.uid)
    {
        let msg = user_db(ctx, move |c| db::messages::get_single_message(c, &f, uid).map_err(String::from)).await?;
        title = msg.map(|m| m.subject).unwrap_or_default().trim().to_string();
    }
    if title.is_empty() {
        return Err("Give a title (or a message to take the subject from)".into());
    }
    // A column is checked on the list's board before the task is made.
    let target = super::board::Target::of(a.column, a.position)?;
    let column = match &target {
        Some(t) => {
            let list = match a.list_id {
                Some(l) => l,
                None => user_db(ctx, |c| Ok(crate::tasks::store::ensure_default_list(c)?)).await?,
            };
            t.resolve(ctx, list).await?
        }
        None => None,
    };
    let (due, due_all_day, due_zone) = match a.due.as_deref() {
        Some(d) => {
            let (v, all_day, z) = task_due(ctx, d, a.time_zone.as_deref()).await?;
            (Some(Some(v)), Some(all_day), Some(z))
        }
        None => (None, None, None),
    };
    let body = TaskBody {
        list_id: a.list_id,
        title: Some(title),
        notes: a.notes,
        due,
        due_all_day,
        due_zone,
        priority: a.priority,
        parent_id: a.parent_id.map(Some),
        mail,
        assignees: a.assignees.map(Some),
        labels: a.labels.map(Some),
        milestone: a.milestone.map(Some),
        ..Default::default()
    };
    let v = task_json(outcome(ops::create(&ctx.services.db_pool_manager, &ctx.session, body).await).await?);
    let mut data = task_row(ctx, &v);
    if let (Some(t), Some(id)) = (&target, v["id"].as_str()) {
        data = super::board::place(ctx, id, column, t).await.map_err(|e| ToolError { message: format!("The task was made ({id}), but not moved on the board: {}", e.message), ..e })?;
    } else {
        super::board::mark_row(ctx, &mut data).await?;
    }
    super::marks::mark_one(ctx, &mut data, &v).await?;
    Ok(ToolOutput { text: untrusted("Task created.", &data), count: Some(1), detail: Some(json!({ "task_id": v["id"], "list_id": v["list_id"] })) })
}

#[derive(Deserialize)]
struct CompleteArgs {
    task_id: String,
    completed: Option<bool>,
}

async fn complete_task(ctx: &ToolCtx, a: CompleteArgs) -> Result<ToolOutput, ToolError> {
    let body = TaskBody { completed: Some(a.completed.unwrap_or(true)), ..Default::default() };
    let v = task_json(outcome(ops::update(&ctx.services.db_pool_manager, &ctx.session, &a.task_id, body).await).await?);
    let done = v["completed"].as_bool().unwrap_or(false);
    Ok(ToolOutput {
        text: json!({ "status": if done { "completed" } else { "open" }, "task_id": v["id"] }).to_string(),
        count: Some(1),
        detail: Some(json!({ "task_id": a.task_id, "completed": done })),
    })
}

#[derive(Deserialize)]
struct UpdateTaskArgs {
    task_id: String,
    title: Option<String>,
    notes: Option<String>,
    notes_append: Option<String>,
    #[serde(default, deserialize_with = "some_value")]
    due: Option<Option<String>>,
    time_zone: Option<String>,
    priority: Option<i64>,
    completed: Option<bool>,
    column: Option<String>,
    position: Option<String>,
    #[serde(default, deserialize_with = "some_list")]
    assignees: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "some_list")]
    labels: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "some_value")]
    milestone: Option<Option<String>>,
    #[serde(default, deserialize_with = "some_links")]
    links: Option<Option<Vec<crate::tasks::links::LinkInput>>>,
    archived: Option<bool>,
}

fn some_links<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Vec<crate::tasks::links::LinkInput>>>, D::Error> {
    Option::<Vec<crate::tasks::links::LinkInput>>::deserialize(d).map(Some)
}

fn some_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Vec<String>>>, D::Error> {
    Option::<Vec<String>>::deserialize(d).map(Some)
}

fn some_value<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

async fn update_task(ctx: &ToolCtx, a: UpdateTaskArgs) -> Result<ToolOutput, ToolError> {
    let (said, row, detail) = change_task(ctx, a).await?;
    Ok(ToolOutput { text: untrusted(said, &row), count: Some(1), detail: Some(detail) })
}

/// update_task's change: what to say, the task's row and the audit detail.
async fn change_task(ctx: &ToolCtx, a: UpdateTaskArgs) -> Result<(&'static str, Value, Value), ToolError> {
    if a.notes.is_some() && a.notes_append.is_some() {
        return Err("notes_append goes without notes".into());
    }
    if let Some(notes) = &a.notes {
        // The cut notes list_tasks shows, written back, would drop the rest.
        let id = a.task_id.clone();
        let stored = user_db(ctx, move |c| Ok(crate::tasks::store::task(c, &id)?)).await?.map(|t| t.notes).unwrap_or_default();
        if is_cut_notes(notes, &stored) {
            return Err(format!(
                "Refused: these notes are the first {LIST_NOTES_CHARS} characters list_tasks shows of this task's notes, which are \
longer ({} characters); writing them back would cut the rest. Read the whole notes with get_task and give them all, \
or add text with notes_append.",
                stored.chars().count()
            )
            .into());
        }
    }
    // A column is checked on the task's board before anything is changed.
    let target = super::board::Target::of(a.column, a.position)?;
    let column = match &target {
        Some(t) => t.resolve(ctx, super::board::list_of(ctx, &a.task_id).await?).await?,
        None => None,
    };
    let fields = a.title.is_some()
        || a.notes.is_some()
        || a.notes_append.is_some()
        || a.due.is_some()
        || a.priority.is_some()
        || a.completed.is_some()
        || a.assignees.is_some()
        || a.labels.is_some()
        || a.milestone.is_some()
        || a.links.is_some();
    // A move brings an archived card back, so archived false then has nothing left to do.
    let archive = a.archived.filter(|&x| x || target.is_none());
    if !fields && (target.is_some() || archive.is_some()) {
        let mut row = Value::Null;
        if let Some(t) = &target {
            row = super::board::place(ctx, &a.task_id, column, t).await?;
        }
        if let Some(x) = archive {
            row = super::board::set_archived(ctx, &a.task_id, x).await?;
        }
        let said = match archive {
            Some(true) => "Task archived.",
            Some(false) => "Task back on the board.",
            None => "Task moved.",
        };
        return Ok((said, row, json!({ "task_id": a.task_id, "archived": archive })));
    }
    let mut body = TaskBody {
        title: a.title,
        notes: a.notes,
        notes_append: a.notes_append,
        priority: a.priority,
        completed: a.completed,
        assignees: a.assignees,
        labels: a.labels,
        milestone: a.milestone,
        links: a.links,
        ..Default::default()
    };
    match &a.due {
        Some(Some(d)) => {
            let (v, all_day, z) = task_due(ctx, d, a.time_zone.as_deref()).await?;
            body.due = Some(Some(v));
            body.due_all_day = Some(all_day);
            body.due_zone = Some(z);
        }
        Some(None) => body.due = Some(None),
        None => {}
    }
    let v = task_json(outcome(ops::update(&ctx.services.db_pool_manager, &ctx.session, &a.task_id, body).await).await?);
    let mut row = match &target {
        Some(t) => super::board::place(ctx, &a.task_id, column, t).await.map_err(|e| ToolError { message: format!("The task was changed, but not moved on the board: {}", e.message), ..e })?,
        None => {
            // Where it is on its board, as list_tasks shows it.
            let mut row = task_row(ctx, &v);
            super::board::mark_row(ctx, &mut row).await?;
            row
        }
    };
    if let Some(x) = archive {
        row = super::board::set_archived(ctx, &a.task_id, x)
            .await
            .map_err(|e| ToolError { message: format!("The task was changed, but not {} on the board: {}", if x { "archived" } else { "brought back" }, e.message), ..e })?;
    }
    super::marks::mark_one(ctx, &mut row, &v).await?;
    Ok(("Task changed.", row, json!({ "task_id": a.task_id })))
}

#[derive(Deserialize)]
struct UpdateTasksArgs {
    changes: Vec<Value>,
}

/// Several update_task changes, in order, each on its own (one failing
/// stops none of the others). One tool call, so one against the rate limit
/// and one audit row (how many, which tasks, which failed).
async fn update_tasks(ctx: &ToolCtx, a: UpdateTasksArgs) -> Result<ToolOutput, ToolError> {
    if a.changes.is_empty() || a.changes.len() > MAX_TASK_CHANGES {
        return Err(format!("changes: 1 to {MAX_TASK_CHANGES} changes").into());
    }
    let n = a.changes.len();
    let (mut results, mut ids, mut failed) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::new());
    for change in &a.changes {
        let task_id = change["task_id"].as_str().map(|t| cut(t, 100).0);
        let outcome = match parse::<UpdateTaskArgs>(change) {
            Ok(args) => change_task(ctx, args).await,
            Err(e) => Err(e),
        };
        ids.push(task_id.clone());
        results.push(match outcome {
            Ok((_, row, _)) => {
                let mut task = json!({});
                for k in ["id", "number", "title", "completed", "column", "position", "archived", "milestone"] {
                    if let Some(v) = row.get(k).filter(|v| !v.is_null()) {
                        task[k] = v.clone();
                    }
                }
                json!({ "task_id": task_id, "ok": true, "task": task })
            }
            Err(e) => {
                failed.push(task_id.clone());
                let mut r = json!({ "task_id": task_id, "ok": false, "error": e.message });
                if let Some(d) = e.data {
                    r["error_data"] = d;
                }
                r
            }
        });
    }
    let ok = n - failed.len();
    let summary = match failed.len() {
        0 => format!("All {n} changes made."),
        f => format!("{ok} of {n} changes made, {f} failed (see each change's error)."),
    };
    let data = json!({ "changed": ok, "failed": failed.len(), "results": results });
    Ok(ToolOutput { text: untrusted(&summary, &data), count: Some(ok as i64), detail: Some(json!({ "changes": n, "ok": ok, "failed": failed, "task_ids": ids })) })
}

#[derive(Deserialize)]
struct ClaimArgs {
    task_id: String,
    start: Option<bool>,
    column: Option<String>,
}

/// How long a claim on a shared board waits for the homeserver's echo.
const CLAIM_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

async fn claim_task(ctx: &ToolCtx, a: ClaimArgs) -> Result<ToolOutput, ToolError> {
    // The column is checked before anything is written.
    let list = super::board::list_of(ctx, &a.task_id).await?;
    let column = match a.column.filter(|c| !c.trim().is_empty()) {
        Some(c) => super::board::Target::of(Some(c), None)?.unwrap().resolve(ctx, list).await?,
        None if a.start == Some(true) => Some(super::board::in_progress_column(ctx, list).await?),
        None => None,
    };
    let pool = &ctx.services.db_pool_manager;
    let user = ctx.session.user_hash.clone();
    let (mut got, mut task) = match crate::tasks::claim(pool, &user, &a.task_id).await {
        Ok(x) => x,
        Err(e) => return Err(outcome::<()>(Err(ops::task_error(e))).await.err().unwrap_or_else(|| ToolError::from("The task was not claimed"))),
    };
    let id = task.id.clone();
    let shared = {
        let id = id.clone();
        user_db(ctx, move |c| Ok(crate::tasks::shared::is_card(c, &id)?)).await?
    };
    let mut confirmed = true;
    if shared && got == crate::tasks::shared::Claim::Claimed {
        // Another server's claim at the same moment shows at the echo.
        confirmed = false;
        let until = std::time::Instant::now() + CLAIM_WAIT;
        while std::time::Instant::now() < until {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let id = id.clone();
            if user_db(ctx, move |c| Ok(crate::tasks::shared::claim_settled(c, &id)?)).await? {
                confirmed = true;
                break;
            }
        }
        let tid = id.clone();
        task = user_db(ctx, move |c| Ok(crate::tasks::store::task(c, &tid)?)).await?.ok_or("The task is gone")?;
        if confirmed && !task.assigned_to_me {
            got = crate::tasks::shared::Claim::Taken(task.assignees.clone());
        } else if confirmed {
            // The echo says it went in; the homeserver's state now says
            // whether another server's claim got there first.
            match on_server(ctx, &id).await {
                Some((who, me)) if who.contains(&me) => {}
                Some((who, _)) if !who.is_empty() => got = crate::tasks::shared::Claim::Taken(who),
                _ => confirmed = false,
            }
        }
    }
    let row = |t: &crate::tasks::store::TaskView| serde_json::to_value(t).map(|v| task_row(ctx, &v)).unwrap_or(Value::Null);
    if let crate::tasks::shared::Claim::Taken(who) = &got {
        // Who has it comes from other members' cards: in the data only, never in the summary.
        let data = json!({ "status": "taken", "task_id": id, "assignees": who, "task": row(&task) });
        return Ok(ToolOutput {
            text: untrusted("Not claimed: someone else has this task (see assignees).", &data),
            count: Some(0),
            detail: Some(json!({ "task_id": id, "status": "taken" })),
        });
    }
    let status = match (&got, confirmed) {
        (crate::tasks::shared::Claim::Already, _) => "already_yours",
        (_, true) => "claimed",
        (_, false) => "unconfirmed",
    };
    let mut data = json!({ "status": status, "task_id": id, "task": row(&task) });
    super::board::mark_row(ctx, &mut data["task"]).await?;
    if let Some(col) = column {
        let target = super::board::Target::of(Some(col.clone()), None)?.unwrap();
        data["task"] = super::board::place(ctx, &id, Some(col), &target)
            .await
            .map_err(|e| ToolError { message: format!("The task was claimed, but not moved on the board: {}", e.message), ..e })?;
    }
    let summary = match status {
        "already_yours" => "The task was already assigned to the user.",
        "claimed" => "Task claimed: assigned to the user.",
        _ => "Task claimed here, but the chat server has not confirmed it yet: check with list_tasks that it is still assigned to the user.",
    };
    Ok(ToolOutput { text: untrusted(summary, &data), count: Some(1), detail: Some(json!({ "task_id": id, "status": status })) })
}

/// A shared card's assignees as the user's homeserver holds them now, and
/// the user's Matrix ID there (`None`: not read).
#[cfg(feature = "matrix")]
async fn on_server(ctx: &ToolCtx, task_id: &str) -> Option<(Vec<String>, String)> {
    let id = task_id.to_string();
    let (account, room, card, me) = user_db(ctx, move |c| Ok(crate::tasks::shared::card_ref(c, &id)?)).await.ok()??;
    let who = rave_boards::rooms::assignees_on_server(&ctx.session.user_hash, &account, &room, &card).await?;
    Some((who, me))
}

/// Without chat there is no homeserver to ask: the projection's answer stands.
#[cfg(not(feature = "matrix"))]
async fn on_server(ctx: &ToolCtx, task_id: &str) -> Option<(Vec<String>, String)> {
    let id = task_id.to_string();
    let (_, _, _, me) = user_db(ctx, move |c| Ok(crate::tasks::shared::card_ref(c, &id)?)).await.ok()??;
    let tid = task_id.to_string();
    let t = user_db(ctx, move |c| Ok(crate::tasks::store::task(c, &tid)?)).await.ok()??;
    Some((t.assignees, me))
}

#[derive(Deserialize)]
struct TaskIdArgs {
    task_id: String,
}

async fn delete_task(ctx: &ToolCtx, a: TaskIdArgs) -> Result<ToolOutput, ToolError> {
    let id = a.task_id.clone();
    let title = user_db(ctx, move |c| Ok(crate::tasks::store::task(c, &id)?)).await?.map(|t| t.title).unwrap_or_default();
    outcome(ops::delete(&ctx.services.db_pool_manager, &ctx.session.user_hash, &a.task_id).await).await?;
    Ok(ToolOutput {
        text: json!({ "status": "deleted", "task_id": a.task_id }).to_string(),
        count: Some(1),
        // The audit log names what was deleted (shortened), besides the id.
        detail: Some(json!({ "task_id": a.task_id, "title": cut(&title, AUDIT_NAME_CHARS).0 })),
    })
}
