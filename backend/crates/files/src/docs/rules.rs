//! Document rules: when a file is added (once its text is read), each
//! enabled rule whose conditions hold sets its fields, tags it or moves it,
//! in the rules' order. Conditions: the folder it is in (or below), words
//! in its name, words in its text, a regular expression on its text, the
//! sender of the mail it was saved from. Actions: a document type, a
//! correspondent, a tag, a folder to move to, a custom field's value, a
//! custom field's value from the text (a regular expression's capture
//! group), reading the payment details (`super::payment`).
//! A rule may stop the ones after it.

use regex::RegexBuilder;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::store::{self, DocChange, DocError, DocFieldChange, List, R, RegexWhy};
use crate::db as fdb;

pub const MAX_RULES: i64 = 200;
const MAX_PARTS: usize = 20;
const MAX_VALUE: usize = 500;
/// A regular expression's compiled size at most (bytes).
const REGEX_LIMIT: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRuleCondition {
    /// `folder` (in it or below), `name` (contains), `text` (contains),
    /// `regex` (on the text), `sender` (the mail's sender contains).
    pub kind: String,
    /// The words or expression (not for `folder`).
    #[serde(default)]
    pub value: String,
    /// `folder`: the folder's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub folder_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRuleAction {
    /// `type`, `correspondent`, `tag`, `move`, `field`, `field_text` (a
    /// field's value from the text), `payment` (read the payment details).
    pub kind: String,
    /// `type`: the type's id; `correspondent`: the correspondent's id;
    /// `move`: the folder's id (0: the top of My files); `field`, `field_text`:
    /// the field's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub id: Option<i64>,
    /// `tag`: the tag's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub tag_id: Option<String>,
    /// `field`: the value; `field_text`: the regular expression whose first
    /// capture group is the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    /// Every condition must hold (else any one).
    pub match_all: bool,
    /// Later rules do not run on a file this one matched.
    pub stop: bool,
    pub conditions: Vec<DocRuleCondition>,
    pub actions: Vec<DocRuleAction>,
    /// It names something that no longer exists (`dangles`): that part is
    /// skipped when it runs. Only in what the routes answer.
    pub missing: bool,
}

/// A rule as sent to create or replace one.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRuleBody {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub match_all: bool,
    #[serde(default)]
    pub stop: bool,
    pub conditions: Vec<DocRuleCondition>,
    pub actions: Vec<DocRuleAction>,
}

fn yes() -> bool {
    true
}

fn invalid(why: impl Into<String>) -> DocError {
    DocError::Invalid(why.into())
}

fn regex(value: &str) -> R<regex::Regex> {
    RegexBuilder::new(value).case_insensitive(true).size_limit(REGEX_LIMIT).build().map_err(|_| DocError::Regex(RegexWhy::Invalid))
}

/// *Set field from text*'s expression: one that compiles, with a capture
/// group for the value.
fn value_regex(value: &str) -> R<regex::Regex> {
    if value.trim().is_empty() || value.chars().count() > MAX_VALUE {
        return Err(DocError::Regex(RegexWhy::Invalid));
    }
    let r = regex(value)?;
    if r.captures_len() < 2 {
        return Err(DocError::Regex(RegexWhy::NoGroup));
    }
    Ok(r)
}

/// The value `re`'s first capture group finds in `text`, as `def` takes it:
/// a date in any way the document date is read (`31.12.2026`, `31 december
/// 2026`), an amount as typed (`1 234,50 kr`), the rest as found.
pub fn value_from_text(def: &store::DocFieldDef, re: &regex::Regex, text: &str, today: chrono::NaiveDate) -> Option<String> {
    let found = re.captures_iter(text).find_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()).filter(|v| !v.is_empty()))?;
    let value = match def.kind.as_str() {
        "date" => super::date::at_start(&found, today).map(|d| d.format("%Y-%m-%d").to_string())?,
        "monetary" => super::payment::text::amount_at_start(&found)
            .map(|a| if a.currency.is_empty() { format!("{:.2}", a.value) } else { format!("{} {:.2}", a.currency, a.value) })
            .or_else(|| store::parse_money(&found).map(|_| found.clone()))?,
        "string" => found.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => found,
    };
    store::clean_value(def, &value, None).ok().map(|_| value)
}

/// A condition as kept, or why it cannot be used (a folder that is gone).
fn check_condition(conn: &Connection, c: &DocRuleCondition) -> R<DocRuleCondition> {
    let value = c.value.trim().to_string();
    match c.kind.as_str() {
        "folder" => {
            let id = c.folder_id.ok_or_else(|| invalid("Choose a folder"))?;
            let f = fdb::get_live(conn, id).map_err(|_| invalid("No such folder"))?;
            if !f.is_folder() {
                return Err(invalid("No such folder"));
            }
            return Ok(DocRuleCondition { kind: c.kind.clone(), value: String::new(), folder_id: Some(id) });
        }
        "name" | "text" | "sender" | "regex" => {
            if value.is_empty() || value.chars().count() > MAX_VALUE {
                return Err(invalid(format!("A condition's value is 1 to {MAX_VALUE} characters")));
            }
            if c.kind == "regex" {
                regex(&value)?;
            }
        }
        _ => return Err(invalid("A condition is folder, name, text, regex or sender")),
    }
    Ok(DocRuleCondition { kind: c.kind.clone(), value, folder_id: None })
}

/// Whether an action can be done: what it names exists.
fn check_action(conn: &Connection, a: &DocRuleAction) -> R<()> {
    let need_id = || a.id.ok_or_else(|| invalid("Choose what the action sets"));
    match a.kind.as_str() {
        "type" => {
            if !store::exists(conn, List::Types, need_id()?)? {
                return Err(invalid("No such document type"));
            }
        }
        "correspondent" => {
            if !store::exists(conn, List::Correspondents, need_id()?)? {
                return Err(invalid("No such correspondent"));
            }
        }
        "tag" => {
            let tag = a.tag_id.as_deref().ok_or_else(|| invalid("Choose a tag"))?;
            let exists: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM tags WHERE id = ?1)", [tag], |r| r.get(0))?;
            if !exists {
                return Err(invalid("No such tag"));
            }
        }
        "move" => {
            let id = need_id()?;
            if id != 0 && !fdb::get_live(conn, id).is_ok_and(|f| f.is_folder()) {
                return Err(invalid("No such folder"));
            }
        }
        "field" => {
            let def = store::field_def(conn, need_id()?).map_err(|_| invalid("No such field"))?;
            store::clean_value(&def, a.value.as_deref().unwrap_or_default(), None)?;
        }
        "field_text" => {
            store::field_def(conn, need_id()?).map_err(|_| invalid("No such field"))?;
            value_regex(a.value.as_deref().unwrap_or_default())?;
        }
        "payment" => {}
        _ => return Err(invalid("An action is type, correspondent, tag, move, field, field_text or payment")),
    }
    Ok(())
}

/// Check a rule against the user's lists (what it names must exist).
pub fn check(conn: &Connection, body: &DocRuleBody) -> R<DocRuleBody> {
    let name = store::clean_name(&body.name)?;
    if body.conditions.is_empty() || body.actions.is_empty() {
        return Err(invalid("A rule needs a condition and an action"));
    }
    if body.conditions.len() > MAX_PARTS || body.actions.len() > MAX_PARTS {
        return Err(invalid(format!("At most {MAX_PARTS} conditions and {MAX_PARTS} actions")));
    }
    let conditions = body.conditions.iter().map(|c| check_condition(conn, c)).collect::<R<Vec<_>>>()?;
    for a in &body.actions {
        check_action(conn, a)?;
    }
    Ok(DocRuleBody { name, enabled: body.enabled, match_all: body.match_all, stop: body.stop, conditions, actions: body.actions.clone() })
}

/// Whether the rule names something that is gone (a deleted folder, type,
/// correspondent, tag or field, or a field's option taken away): that
/// part is skipped when it runs.
pub fn dangles(conn: &Connection, rule: &DocRule) -> bool {
    rule.conditions.iter().any(|c| c.kind == "folder" && check_condition(conn, c).is_err()) || rule.actions.iter().any(|a| check_action(conn, a).is_err())
}

fn rule_row(r: &rusqlite::Row) -> rusqlite::Result<DocRule> {
    let (c, a): (String, String) = (r.get(5)?, r.get(6)?);
    Ok(DocRule {
        id: r.get(0)?,
        name: r.get(1)?,
        enabled: r.get(2)?,
        match_all: r.get(3)?,
        stop: r.get(4)?,
        conditions: serde_json::from_str(&c).unwrap_or_default(),
        actions: serde_json::from_str(&a).unwrap_or_default(),
        missing: false,
    })
}

/// The rules in their order, as they run (`missing` not looked at).
fn rows(conn: &Connection) -> R<Vec<DocRule>> {
    let mut st = conn.prepare("SELECT id, name, enabled, match_all, stop, conditions, actions FROM doc_rules ORDER BY position, id")?;
    let rows = st.query_map([], rule_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn marked(conn: &Connection, mut rule: DocRule) -> DocRule {
    rule.missing = dangles(conn, &rule);
    rule
}

/// The rules in their order, each marked when it names something gone.
pub fn list(conn: &Connection) -> R<Vec<DocRule>> {
    Ok(rows(conn)?.into_iter().map(|r| marked(conn, r)).collect())
}

pub fn get(conn: &Connection, id: i64) -> R<DocRule> {
    let rule = conn
        .query_row("SELECT id, name, enabled, match_all, stop, conditions, actions FROM doc_rules WHERE id = ?1", [id], rule_row)
        .optional()?
        .ok_or(DocError::NotFound)?;
    Ok(marked(conn, rule))
}

pub fn create(conn: &Connection, body: &DocRuleBody, now: i64) -> R<DocRule> {
    let b = check(conn, body)?;
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM doc_rules", [], |r| r.get(0))?;
    if n >= MAX_RULES {
        return Err(invalid(format!("At most {MAX_RULES} rules")));
    }
    let position: i64 = conn.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM doc_rules", [], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO doc_rules (name, enabled, position, match_all, conditions, actions, stop, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            b.name,
            b.enabled,
            position,
            b.match_all,
            serde_json::to_string(&b.conditions).unwrap_or_default(),
            serde_json::to_string(&b.actions).unwrap_or_default(),
            b.stop,
            now
        ],
    )?;
    get(conn, conn.last_insert_rowid())
}

/// Replace a rule. Its conditions and actions are checked only when they
/// change: a rule naming something deleted since can still be renamed,
/// switched off or on (what is gone is skipped when it runs).
pub fn update(conn: &Connection, id: i64, body: &DocRuleBody, now: i64) -> R<DocRule> {
    let old = get(conn, id)?;
    let b = if body.conditions == old.conditions && body.actions == old.actions {
        DocRuleBody { name: store::clean_name(&body.name)?, ..body.clone() }
    } else {
        check(conn, body)?
    };
    conn.execute(
        "UPDATE doc_rules SET name = ?2, enabled = ?3, match_all = ?4, conditions = ?5, actions = ?6, stop = ?7, updated_at = ?8 WHERE id = ?1",
        params![
            id,
            b.name,
            b.enabled,
            b.match_all,
            serde_json::to_string(&b.conditions).unwrap_or_default(),
            serde_json::to_string(&b.actions).unwrap_or_default(),
            b.stop,
            now
        ],
    )?;
    get(conn, id)
}

pub fn delete(conn: &Connection, id: i64) -> R<()> {
    match conn.execute("DELETE FROM doc_rules WHERE id = ?1", [id])? {
        0 => Err(DocError::NotFound),
        _ => Ok(()),
    }
}

/// Put the rules in this order (ids not listed keep theirs, after).
pub fn reorder(conn: &Connection, ids: &[i64]) -> R<()> {
    for (i, id) in ids.iter().enumerate() {
        conn.execute("UPDATE doc_rules SET position = ?2 WHERE id = ?1", params![id, i as i64 + 1])?;
    }
    Ok(())
}

/// What a rule looks at in a file.
#[derive(Clone, Copy)]
pub struct Facts<'a> {
    pub name: &'a str,
    /// The folders it is in, from the top.
    pub folders: &'a [i64],
    pub text: &'a str,
    /// The sender of the mail it was saved from (name and address).
    pub sender: Option<&'a str>,
}

/// The facts in lower case, once per run: the text is up to 1 MB, and
/// every `text` condition of every rule looks at it (lowered when the
/// first one does).
struct Lowered<'a> {
    name: String,
    folders: &'a [i64],
    /// As it is, for regular expressions (case-insensitive themselves).
    raw: &'a str,
    text: std::cell::OnceCell<String>,
    sender: Option<String>,
}

impl Lowered<'_> {
    fn text(&self) -> &str {
        self.text.get_or_init(|| self.raw.to_lowercase())
    }
}

impl<'a> Facts<'a> {
    fn lowered(&self) -> Lowered<'a> {
        Lowered {
            name: self.name.to_lowercase(),
            folders: self.folders,
            raw: self.text,
            text: std::cell::OnceCell::new(),
            sender: self.sender.map(str::to_lowercase),
        }
    }
}

fn holds(c: &DocRuleCondition, f: &Lowered) -> bool {
    let has = |hay: &str| hay.contains(&c.value.to_lowercase());
    match c.kind.as_str() {
        "folder" => c.folder_id.is_some_and(|id| f.folders.contains(&id)),
        "name" => has(&f.name),
        "text" => has(f.text()),
        "sender" => f.sender.as_deref().is_some_and(has),
        "regex" => regex(&c.value).is_ok_and(|r| r.is_match(f.raw)),
        _ => false,
    }
}

fn matches(rule: &DocRule, f: &Lowered) -> bool {
    if !rule.enabled || rule.conditions.is_empty() {
        return false;
    }
    if rule.match_all { rule.conditions.iter().all(|c| holds(c, f)) } else { rule.conditions.iter().any(|c| holds(c, f)) }
}

/// What running the rules on a file did.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    /// Rules that matched (ids).
    pub rules: Vec<i64>,
    /// The folder it was moved from (to publish both).
    pub moved_from: Option<i64>,
    /// A rule asked for the payment details to be read (`payment`).
    pub payment: bool,
    /// Actions that could not be done.
    pub skipped: Vec<Skipped>,
}

/// An action of a matching rule that could not be done (what it names was
/// deleted, a value no longer fits its field): shown in the Activity log.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    pub rule_id: i64,
    pub rule: String,
    /// The action's kind (`type`, `correspondent`, `tag`, `move`, `field`).
    pub action: String,
    /// Why, in Rave's words.
    pub why: String,
}

fn why(e: &DocError) -> String {
    match e {
        DocError::Invalid(why) => why.clone(),
        DocError::NotFound => "It no longer exists".into(),
        DocError::Regex(_) => "The regular expression cannot be used".into(),
        DocError::Taken(_) | DocError::AsnTaken(_) => "Already taken".into(),
        DocError::Db(_) => "It could not be saved".into(),
    }
}

/// Run the enabled rules on file `id` (in a transaction with the caller's).
/// An action that no longer fits (a deleted folder, tag or field) is
/// skipped (listed in `Applied::skipped`); the others still run.
pub fn run(conn: &Connection, id: i64, facts: &Facts, now: i64) -> R<Applied> {
    run_rules(conn, id, facts, None, now)
}

/// Run the rules on a file that was processed without text, now that its
/// text is read: only the rules the text makes match. Those that held
/// without it ran then (and the user may have changed what they set
/// since): they are not run again, but a *Stop here* among them still
/// keeps the later rules off the file.
pub fn run_after_text(conn: &Connection, id: i64, facts: &Facts, now: i64) -> R<Applied> {
    let without = Facts { text: "", ..*facts };
    run_rules(conn, id, facts, Some(&without), now)
}

fn run_rules(conn: &Connection, id: i64, facts: &Facts, before: Option<&Facts>, now: i64) -> R<Applied> {
    let mut out = Applied::default();
    let facts = facts.lowered();
    let before = before.map(Facts::lowered);
    for rule in rows(conn)? {
        if !matches(&rule, &facts) {
            continue;
        }
        if before.as_ref().is_some_and(|b| matches(&rule, b)) {
            if rule.stop {
                break;
            }
            continue;
        }
        out.rules.push(rule.id);
        for a in &rule.actions {
            let done = match a.kind.as_str() {
                "type" => store::apply(conn, id, &DocChange { type_id: Some(a.id), ..Default::default() }, now),
                "correspondent" => store::apply(conn, id, &DocChange { correspondent_id: Some(a.id), ..Default::default() }, now),
                "field" => store::apply(
                    conn,
                    id,
                    &DocChange {
                        fields: Some(vec![DocFieldChange { field_id: a.id.unwrap_or_default(), value: a.value.clone(), currency: None }]),
                        ..Default::default()
                    },
                    now,
                ),
                "field_text" => field_from_text(conn, id, a, facts.raw, now),
                "payment" => {
                    out.payment = true;
                    Ok(())
                }
                "tag" => fdb::set_tag(conn, id, a.tag_id.as_deref().unwrap_or_default(), true).map_err(DocError::from),
                "move" => move_to(conn, id, a.id.filter(|f| *f > 0), now).map(|from| {
                    if out.moved_from.is_none() {
                        out.moved_from = from;
                    }
                }),
                _ => Ok(()),
            };
            if let Err(e) = done {
                tracing::debug!(rule = rule.id, action = %a.kind, error = ?e, "Files: a document rule's action was skipped");
                out.skipped.push(Skipped { rule_id: rule.id, rule: rule.name.clone(), action: a.kind.clone(), why: why(&e) });
            }
        }
        if rule.stop {
            break;
        }
    }
    Ok(out)
}

/// *Set field from text*: the value the expression finds in the text, in
/// its field. Nothing found is no error (the rule's other actions run, no
/// Activity log line); a field that is gone, or an expression that no longer
/// compiles, is.
fn field_from_text(conn: &Connection, id: i64, a: &DocRuleAction, text: &str, now: i64) -> R<()> {
    let def = store::field_def(conn, a.id.unwrap_or_default()).map_err(|_| invalid("No such field"))?;
    let re = value_regex(a.value.as_deref().unwrap_or_default())?;
    let today = chrono::Utc::now().date_naive();
    let Some(value) = value_from_text(&def, &re, text, today) else { return Ok(()) };
    store::apply(conn, id, &DocChange { fields: Some(vec![DocFieldChange { field_id: def.id, value: Some(value), currency: None }]), ..Default::default() }, now)
}

/// Move the file into `folder` (a numbered name when its name is taken
/// there); the folder it was in, when it moved.
fn move_to(conn: &Connection, id: i64, folder: Option<i64>, now: i64) -> R<Option<i64>> {
    let f = fdb::get_live(conn, id)?;
    if f.parent_id == folder {
        return Ok(None);
    }
    fdb::live_folder(conn, folder).map_err(|_| invalid("No such folder"))?;
    let name = fdb::free_name(conn, folder, &f.name)?;
    let rename = (name != f.name).then_some(name.as_str());
    fdb::rename_move(conn, id, rename, Some(folder), now).map_err(|e| match e {
        fdb::FilesError::Retained(_) => invalid("A folder's retention lock keeps it where it is"),
        other => DocError::from(other),
    })?;
    Ok(Some(f.parent_id.unwrap_or(0)))
}
