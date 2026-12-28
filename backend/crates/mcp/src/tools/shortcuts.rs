//! `list_shortcuts` (`settings.read`, board card #251, issue #168): the
//! user's keyboard shortcuts in Rave, the actions of their shortcut set and
//! the command palette's commands, each with its keys as the web resolves
//! them (the set's own keys, the user's own on top, Gmail's advanced keys
//! off when the user turned them off; none with the set Off), and the MCP
//! tool that does the same where there is one this token may use. An agent
//! can then do the thing or tell the user which key does it.
//!
//! The sets live in the frontend (`frontend/src/lib/shortcuts/presets.ts`);
//! the server's `backend/src/mcp/shortcuts.json` is that table written out
//! by `frontend/src/lib/shortcuts/shortcutTable.ts`, and a frontend test
//! fails when the two differ (the file stays where that test reads it).

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{ToolCtx, ToolDef, ToolError, ToolOutput, user_configured, user_db};
use crate::auth::app_tokens::SCOPE_SETTINGS_READ;
use crate::db;

pub(super) const LIST_SHORTCUTS: ToolDef = ToolDef {
    name: "list_shortcuts",
    title: "List keyboard shortcuts",
    scope: SCOPE_SETTINGS_READ,
    needs_login: false,
    read_only: true,
    description: "The user's keyboard shortcuts in Rave: their shortcut set (gmail, outlook, thunderbird or off) and \
every action with its keys as they work now (the set's own keys with the user's own changes on top), its group, \
own (true: the user changed its keys), and tool: the MCP tool that does the same, where there is one this token may use. \
The command palette's commands (group commands) are included. Keys: \"Mod\" is Ctrl (⌘ on a Mac), \"+\" joins keys \
pressed together, a space separates keys pressed one after another (\"g i\"). An action with no keys has none in this \
set. Read only: the user changes keys in Rave's Settings → Keyboard shortcuts.",
    schema: || json!({ "type": "object", "properties": {} }),
    run: run!(list_shortcuts, no_args),
};

/// The table the frontend writes out (`shortcuts.json`).
#[derive(Deserialize)]
pub(crate) struct Table {
    pub default_set: String,
    pub sets: Vec<String>,
    pub advanced: Vec<String>,
    pub actions: Vec<Action>,
    pub bindings: HashMap<String, BTreeMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
pub(crate) struct Action {
    pub id: String,
    pub group: String,
    pub name: String,
    #[serde(default)]
    pub notes_only: bool,
}

pub(crate) static TABLE: LazyLock<Table> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../../src/mcp/shortcuts.json")).expect("src/mcp/shortcuts.json is the frontend's shortcut table"));

/// The MCP tool that does what an action does, for the actions an agent can
/// do too. Navigation, selection and the like are the web's own.
pub(crate) const ACTION_TOOLS: &[(&str, &str)] = &[
    ("compose", "create_draft"),
    ("reply", "draft_reply"),
    ("replyAll", "draft_reply"),
    ("send", "send_draft"),
    ("search", "search_mail"),
    ("archive", "archive"),
    ("delete", "move"),
    ("spam", "move"),
    ("star", "set_flags"),
    ("markRead", "set_flags"),
    ("markUnread", "set_flags"),
    ("toggleRead", "set_flags"),
    ("moveTo", "move"),
    ("label", "add_tags"),
    ("snooze", "snooze"),
    ("mute", "mute"),
    ("assign", "assign_conversations"),
    ("makeTask", "create_task"),
    ("noteJump", "search_notes"),
    ("newEvent", "create_event"),
    ("newTask", "create_task"),
    ("newContact", "create_contact"),
    ("newChat", "chat_open_direct"),
    ("newNote", "create_note"),
    ("todaysNote", "get_day_note"),
    ("markAllMailRead", "mark_folder_read"),
];

/// The keys of every action, as the web resolves them (`resolveBindings`
/// and `withoutAdvanced` in presets.ts): none with the set Off (or one this
/// table does not know), else the set's own keys with the user's on top
/// (an empty list: no key), without Gmail's advanced keys when they are off.
pub(crate) fn resolve(set: &str, advanced: bool, own: Option<&BTreeMap<String, Vec<String>>>) -> BTreeMap<String, Vec<String>> {
    let t = &*TABLE;
    let Some(base) = t.bindings.get(set) else { return BTreeMap::new() };
    let mut out = base.clone();
    for (action, keys) in own.into_iter().flatten() {
        // As parseShortcutOverrides: actions this table knows, keys with text.
        if t.actions.iter().any(|a| &a.id == action) {
            out.insert(action.clone(), keys.iter().filter(|k| !k.trim().is_empty()).cloned().collect());
        }
    }
    if set == "gmail" && !advanced {
        out.retain(|a, _| !t.advanced.contains(a));
    }
    out
}

async fn list_shortcuts(ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    let prefs = user_db(ctx, |c| db::display_preferences::get_preferences(c).map_err(String::from)).await?;
    let t = &*TABLE;
    let set = if t.sets.contains(&prefs.keyboard_shortcuts) { prefs.keyboard_shortcuts.clone() } else { t.default_set.clone() };
    let own = prefs.keyboard_shortcut_overrides.get(&set);
    let keys = resolve(&set, prefs.keyboard_advanced, own);
    let usable = |name: &str| {
        super::find(name).is_some_and(|d| crate::auth::app_tokens::has_scope(&ctx.token.scope, d.scope) && super::offered(d, &ctx.services.config))
    };
    let actions: Vec<Value> = t
        .actions
        .iter()
        .map(|a| {
            let tool = ACTION_TOOLS.iter().find(|(id, _)| *id == a.id).map(|(_, tool)| *tool).filter(|tool| usable(tool));
            let mut v = json!({
                "action": a.id,
                "name": a.name,
                "group": a.group,
                "keys": keys.get(&a.id).cloned().unwrap_or_default(),
                "own": set != "off" && own.is_some_and(|o| o.contains_key(&a.id)),
                "tool": tool,
            });
            if a.notes_only {
                v["where"] = json!("notes");
            }
            v
        })
        .collect();
    let data = json!({
        "set": set,
        "advanced_keys": prefs.keyboard_advanced,
        "actions": actions,
    });
    let with_keys = keys.values().filter(|k| !k.is_empty()).count();
    let summary = if set == "off" {
        "Keyboard shortcuts are off for this user.".to_string()
    } else {
        format!("The user's shortcut set is {set}; {with_keys} actions have keys.")
    };
    Ok(ToolOutput { text: user_configured(&summary, &data), count: Some(actions.len() as i64), detail: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads_and_its_tools_exist() {
        let t = &*TABLE;
        assert_eq!(t.default_set, crate::db::display_preferences::DEFAULT_KEYBOARD_SHORTCUTS);
        assert_eq!(t.sets, crate::db::display_preferences::KEYBOARD_SHORTCUT_SETS);
        assert!(t.actions.iter().all(|a| !a.name.is_empty() && !a.group.is_empty()));
        for (action, tool) in ACTION_TOOLS {
            assert!(t.actions.iter().any(|a| a.id == *action), "{action} is not an action");
            #[cfg(not(feature = "matrix"))]
            if tool.starts_with("chat_") {
                continue;
            }
            assert!(super::super::ORDER.contains(tool), "{tool} is not a tool");
        }
    }

    #[test]
    fn resolves_as_the_web_does() {
        // The same cases as frontend/src/lib/shortcuts/__tests__/shortcutTable.test.ts.
        let gmail = resolve("gmail", true, None);
        assert_eq!(gmail["archive"], vec!["e"]);
        assert_eq!(gmail["archivePrev"], vec!["}"]);
        let own: BTreeMap<String, Vec<String>> =
            [("archive", vec!["y"]), ("spam", vec![]), ("unknownAction", vec!["q"])].into_iter().map(|(a, k)| (a.to_string(), k.into_iter().map(String::from).collect())).collect();
        let mine = resolve("gmail", false, Some(&own));
        assert_eq!(mine["archive"], vec!["y"]);
        assert!(mine["spam"].is_empty(), "[]: no key");
        assert!(!mine.contains_key("unknownAction"));
        assert!(!mine.contains_key("archivePrev"), "advanced keys off");
        assert_eq!(resolve("outlook", false, None)["compose"], vec!["n"], "advanced is Gmail's only");
        assert!(resolve("off", true, Some(&own)).is_empty());
        assert!(resolve("emacs", true, None).is_empty());
    }
}
