//! Mail filters: Rave's own rules (pushed to ManageSieve when the server
//! has one) or, in server-side Sieve mode, the rules of the user's Sieve
//! script. Creating, changing and deleting a rule is here for the web
//! (`routes::filters`) and AI agents (`crate::mcp`, which may only file and
//! tag, and only change or delete the filters agents made: [`Writer`]).

use std::collections::HashSet;
use std::sync::Arc;

use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::db::filters::{CreateFilterRule, FilterAction, FilterRule, UpdateFilterRule};
use crate::error::AppError;
use crate::imap::client::{ImapClient, ImapCredentials};
use crate::sieve::script::{RuleData, RuleEdit};
use crate::sieve::{ServerScript, server_mode};
use crate::smtp::client::SendableMessage;
use crate::smtp::types::FILTER_FORWARD_HEADER;

fn demo_refused(message: &str) -> AppError {
    AppError::Status { status: axum::http::StatusCode::FORBIDDEN, code: crate::demo::DEMO_MODE, message: message.into() }
}

/// DEMO_MODE: rules that forward are refused (see [`ForwardGuard`]).
fn refuse_forward_in_demo(config: &AppConfig, actions: Option<&[FilterAction]>) -> Result<(), AppError> {
    if config.demo.mode && actions.is_some_and(|a| a.iter().any(|a| a.action_type == "forward")) {
        return Err(demo_refused("Forwarding is not available in the demo"));
    }
    Ok(())
}

pub(crate) use crate::db::folders::trash_folder;

/// Spawn a background task to push the given filter set to ManageSieve.
/// No-op if sieve_host is not configured. A failure is logged; until a push
/// succeeds, Rave runs every rule on new mail itself (`crate::sieve::pushed`),
/// and pushes again when new mail comes. Pushes run in the order they were
/// asked for: an older rule set never overwrites a newer one.
pub(crate) async fn push_sieve_async(
    config: &Arc<AppConfig>,
    session: &SessionState,
    db_pool_manager: &db::pool::DbPoolManager,
    rules: Vec<db::filters::FilterRule>,
) {
    if config.sieve_host.is_none() {
        return;
    }
    let ticket = crate::sieve::push_ticket(&session.email);
    let trash = db::pool::with_user_db(db_pool_manager, &session.user_hash, |conn| Ok(trash_folder(conn)))
        .await
        .unwrap_or_else(|_: String| "Trash".to_string());
    let config = Arc::clone(config);
    let email = session.email.clone();
    let password = session.password.clone();
    let imap = session.imap_endpoint();
    tokio::spawn(async move {
        let _ = crate::sieve::push_filters(&config, &imap, &email, &password, &rules, &trash, Some(ticket)).await;
    });
}

/// Create body: the rule fields, or (server-side Sieve mode) raw Sieve text.
#[derive(Deserialize)]
pub struct CreateBody {
    #[serde(flatten)]
    pub(crate) rule: CreateFilterRule,
    #[serde(default)]
    pub(crate) raw: Option<String>,
    /// Run the rule before every other one (a rule made from a search or a
    /// message, #88): first in the list, or at the top of the Sieve script
    /// (after the junk senders' rule). Otherwise it goes last. Not for agents.
    #[serde(default)]
    pub(crate) first: bool,
}

/// Update body: changed rule fields, or (server-side Sieve mode) raw Sieve text.
#[derive(Deserialize)]
pub struct UpdateBody {
    #[serde(flatten)]
    pub(crate) rule: UpdateFilterRule,
    #[serde(default)]
    pub(crate) raw: Option<String>,
    /// Server-side Sieve mode: the rule's `version` as listed; refused
    /// (`FILTER_CHANGED`) when the rule at that place is another one now.
    #[serde(default)]
    pub(crate) version: Option<String>,
}

/// Refuse a change to a server script's rule the client listed as another
/// version: its id (a place in the script) now names another rule.
fn check_version(current: &FilterRule, expected: Option<&str>) -> Result<(), AppError> {
    match (expected, current.version.as_deref()) {
        (Some(want), Some(have)) if want != have => Err(AppError::Status {
            status: axum::http::StatusCode::CONFLICT,
            code: crate::error::codes::FILTER_CHANGED,
            message: "The filters on the mail server have changed since they were listed; reload them and try again".into(),
        }
        .with_code(crate::error::codes::FILTER_CHANGED)),
        _ => Ok(()),
    }
}

pub(crate) async fn open_script(config: &AppConfig, session: &SessionState) -> Result<ServerScript, AppError> {
    ServerScript::open(config, &session.imap_endpoint(), &session.email, &session.password)
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Could not read the Sieve script: {e}"))
                .with_code(crate::error::codes::SIEVE_UNAVAILABLE)
                .with_detail(e)
        })
}

/// A rule that cannot be saved as given; the reason goes along as the detail.
pub(crate) fn invalid_filter(reason: String) -> AppError {
    AppError::BadRequest(reason.clone()).with_code(crate::error::codes::FILTER_INVALID).with_detail(reason)
}

/// Write the script back; the server's validation message is shown to the user.
pub(crate) async fn save_script(s: ServerScript) -> Result<(), AppError> {
    s.save().await.map_err(|e| {
        AppError::BadRequest(format!("The server rejected the filters: {e}"))
            .with_code(crate::error::codes::SIEVE_REJECTED)
            .with_detail(e)
    })
}

/// Server-side Sieve rules tag with keywords; the editor works with tag ids.
/// Give each "tag" action the id of its keyword's tag. Filing into the trash
/// folder is the editor's Delete (which a server script holds as that, not
/// as `discard`: see [`actions_with_keywords`]).
pub(crate) async fn sieve_rules_with_tag_ids(
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    mut rules: Vec<FilterRule>,
) -> Result<Vec<FilterRule>, AppError> {
    if rules.iter().flat_map(|r| r.actions.iter()).any(|a| a.action_type == "move") {
        let trash = db::pool::with_user_db(db_pool_manager, user_hash, |conn| Ok(trash_folder(conn)))
            .await
            .map_err(AppError::InternalError)?;
        for a in rules.iter_mut().flat_map(|r| r.actions.iter_mut()) {
            if a.action_type == "move" && a.action_value.as_deref() == Some(trash.as_str()) {
                *a = FilterAction { action_type: "delete".into(), action_value: None };
            }
        }
    }
    let keywords: Vec<String> = rules
        .iter()
        .flat_map(|r| r.actions.iter())
        .filter(|a| a.action_type == "tag")
        .filter_map(|a| a.action_value.clone())
        .collect();
    if keywords.is_empty() {
        return Ok(rules);
    }
    let ids = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        db::tags::tag_ids_for_keywords(conn, keywords.iter().map(String::as_str))
    })
    .await
    .map_err(AppError::from)?;
    for a in rules.iter_mut().flat_map(|r| r.actions.iter_mut()).filter(|a| a.action_type == "tag") {
        if let Some(id) = a.action_value.as_ref().and_then(|kw| ids.get(&kw.to_ascii_lowercase())) {
            a.action_value = Some(id.clone());
        }
    }
    Ok(rules)
}

/// *Save attachments to Files* in a server-side script (a comment there,
/// `sieve::script::SAVE_FILES_MARK`): its options checked as for Rave's own
/// rules, and written as one line of JSON.
fn checked_save_files(actions: Vec<FilterAction>) -> Result<Vec<FilterAction>, AppError> {
    actions
        .into_iter()
        .map(|mut a| {
            if a.action_type == crate::files::filter_save::ACTION {
                let options = crate::files::filter_save::SaveFilesOptions::parse(a.action_value.as_deref()).map_err(|e| invalid_filter(e.to_string()))?;
                a.action_value = Some(serde_json::to_string(&options).map_err(|e| AppError::InternalError(e.to_string()))?);
            }
            Ok(a)
        })
        .collect()
}

/// *Notify a webhook*: each names one of the user's webhooks that takes mail
/// from filter rules (`message.filtered`, ticked in the hook's settings, which
/// asks for the password). A hook turned off still counts (the rule waits for
/// it); one deleted or unticked later is skipped when the rule runs
/// (`webhooks::filtered`).
async fn check_webhook_actions(db_pool_manager: &db::pool::DbPoolManager, user_hash: &str, actions: &[FilterAction]) -> Result<(), AppError> {
    let ids: Vec<String> = actions
        .iter()
        .filter(|a| a.action_type == crate::webhooks::filtered::ACTION)
        .map(|a| a.action_value.as_deref().unwrap_or("").trim().to_string())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let missing = || {
        AppError::BadRequest("Choose a webhook that takes mail from filter rules (Settings → Apps & access → Webhooks)".into())
            .with_code(crate::error::codes::FILTER_WEBHOOK_MISSING)
    };
    if crate::webhooks::global().is_none() {
        return Err(missing());
    }
    let hooks = db::pool::with_user_db(db_pool_manager, user_hash, db::webhooks::list).await.map_err(AppError::from)?;
    if ids.iter().all(|id| hooks.iter().any(|h| h.id == *id && h.has_event(crate::webhooks::EVENT_FILTERED))) {
        Ok(())
    } else {
        Err(missing())
    }
}

/// The editor's tag ids in "tag" actions as the keywords a Sieve script sets,
/// and Delete as filing into the trash folder: mail a filter deletes goes to
/// the Trash, as with Rave's own filters and "Also apply", not discarded for
/// good at delivery.
async fn actions_with_keywords(
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    actions: Vec<FilterAction>,
) -> Result<Vec<FilterAction>, AppError> {
    let actions = checked_save_files(actions)?;
    if !actions.iter().any(|a| a.action_type == "tag" || a.action_type == "delete") {
        return Ok(actions);
    }
    db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        actions
            .into_iter()
            .map(|mut a| {
                if a.action_type == "tag" {
                    let value = a.action_value.as_deref().filter(|v| !v.is_empty()).ok_or("Choose a tag for the Tag action")?;
                    a.action_value = Some(db::tags::keyword_for_tag_value(conn, value)?);
                } else if a.action_type == "delete" {
                    a = FilterAction { action_type: "move".into(), action_value: Some(trash_folder(conn)) };
                }
                Ok(a)
            })
            .collect()
    })
    .await
    .map_err(invalid_filter)
}

/// The rule with `id` from a server script's rules, tag actions as tag ids.
async fn sieve_rule(
    db_pool_manager: &db::pool::DbPoolManager,
    user_hash: &str,
    rules: Vec<FilterRule>,
    id: &str,
) -> Result<Option<FilterRule>, AppError> {
    let rule: Vec<FilterRule> = rules.into_iter().filter(|r| r.id == id).collect();
    Ok(sieve_rules_with_tag_ids(db_pool_manager, user_hash, rule).await?.into_iter().next())
}

/// The user's rules as the editor lists them: Rave's own, or those of the
/// server's Sieve script (tag actions as tag ids).
pub(crate) async fn current_rules(
    config: &AppConfig,
    session: &SessionState,
    db_pool_manager: &db::pool::DbPoolManager,
) -> Result<Vec<FilterRule>, AppError> {
    if server_mode(config) {
        let s = open_script(config, session).await?;
        let rules = s.script.rules();
        s.close().await;
        return sieve_rules_with_tag_ids(db_pool_manager, &session.user_hash, rules).await;
    }
    db::pool::with_user_db(db_pool_manager, &session.user_hash, db::filters::list_filters)
        .await
        .map_err(AppError::from)
}

/// Who writes a filter: the user (the web), or an AI agent (MCP
/// `filters.write`, `crate::mcp`), which may only file and tag and only
/// change or delete filters agents made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Writer {
    User,
    Agent,
}

/// Most filters agents may have made at once (per user).
pub(crate) const MAX_AGENT_FILTERS: usize = 50;

/// What an agent's filter may do: file and tag. Never forward, discard or
/// anything else that sends mail out or destroys it.
pub(crate) const AGENT_ACTIONS: &[&str] = &["tag", "mark_read", "mark_starred", "move"];

/// An agent's request refused by Rave's own rules (the agent gets the text).
fn agent_refused(message: impl Into<String>) -> AppError {
    AppError::Status { status: axum::http::StatusCode::FORBIDDEN, code: crate::error::codes::MCP_REFUSED, message: message.into() }
}

/// An agent may write only filing and tagging actions, never raw Sieve.
fn agent_actions_allowed(raw: bool, actions: &[FilterAction]) -> Result<(), AppError> {
    if raw {
        return Err(agent_refused("Agents cannot write Sieve text"));
    }
    if let Some(a) = actions.iter().find(|a| !AGENT_ACTIONS.contains(&a.action_type.as_str())) {
        return Err(agent_refused(format!(
            "Agents' filters can only file and tag (move to a folder, tag, mark read, star); \"{}\" is not allowed",
            a.action_type
        )));
    }
    Ok(())
}

/// An agent may change or delete only a filter an agent made, and change it
/// only while it still just files and tags (the user may have added more).
fn agent_may_touch(rule: &FilterRule, changing: bool) -> Result<(), AppError> {
    if !rule.agent {
        return Err(agent_refused("This filter is the user's own; agents can change or delete only filters an agent made"));
    }
    if changing && (rule.raw.is_some() || !rule.actions.iter().all(|a| AGENT_ACTIONS.contains(&a.action_type.as_str()))) {
        return Err(agent_refused("The user has changed this filter to do more than file and tag; agents can no longer change it"));
    }
    Ok(())
}

fn agent_limit() -> AppError {
    agent_refused(format!("Agents have made {MAX_AGENT_FILTERS} filters already, the most allowed; change or delete one of them first"))
}

/// Create a filter; an agent's is marked as such and goes last. The new
/// rule as listed (`None` only if a server script lost it on the way).
pub(crate) async fn create_filter(
    session: &SessionState,
    config: &Arc<AppConfig>,
    db_pool_manager: &db::pool::DbPoolManager,
    CreateBody { rule: mut body, raw, first }: CreateBody,
    writer: Writer,
) -> Result<Option<FilterRule>, AppError> {
    let agent = writer == Writer::Agent;
    // Agents' rules always go last: the user's run first.
    let first = first && !agent;
    if agent {
        agent_actions_allowed(raw.is_some(), &body.actions)?;
    }
    refuse_forward_in_demo(config, Some(&body.actions))?;
    check_webhook_actions(db_pool_manager, &session.user_hash, &body.actions).await?;
    if config.demo.mode && raw.is_some() {
        return Err(demo_refused("Not available in the demo"));
    }
    if server_mode(config) {
        let edit = match raw {
            Some(text) => RuleEdit::Raw { name: body.name, text },
            None => RuleEdit::Structured {
                name: body.name,
                data: RuleData {
                    enabled: body.enabled,
                    match_mode: body.match_mode,
                    conditions: body.conditions,
                    actions: actions_with_keywords(db_pool_manager, &session.user_hash, body.actions).await?,
                    stop_processing: body.stop_processing,
                },
            },
        };
        let mut s = open_script(config, session).await?;
        if agent && s.script.rules().iter().filter(|r| r.agent).count() >= MAX_AGENT_FILTERS {
            s.close().await;
            return Err(agent_limit());
        }
        let id = if first { s.script.add_first(edit, Some(JUNK_SENDERS_RULE)) } else { s.script.add(edit) }.map_err(invalid_filter)?;
        if agent {
            s.script.mark_agent(&id).map_err(invalid_filter)?;
        }
        let rules = s.script.rules();
        let rule = sieve_rule(db_pool_manager, &session.user_hash, rules, &id).await?;
        save_script(s).await?;
        return Ok(rule);
    }
    let created = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
        if agent {
            let rules = db::filters::list_filters(conn)?;
            if rules.iter().filter(|r| r.agent).count() >= MAX_AGENT_FILTERS {
                return Ok(None);
            }
            // After every other filter: the user's run first.
            body.priority = rules.iter().map(|r| r.priority).max().map_or(0, |p| p + 1);
        } else if first {
            body.priority = db::filters::list_filters(conn)?.iter().map(|r| r.priority).min().map_or(0, |p| p - 1);
        }
        let rule = db::filters::create_filter_by(conn, &body, agent)?;
        let rules = db::filters::list_filters(conn).unwrap_or_default();
        Ok(Some((rule, rules)))
    })
    .await
    .map_err(invalid_filter)?;
    let (rule, rules) = created.ok_or_else(agent_limit)?;
    push_sieve_async(config, session, db_pool_manager, rules).await;
    Ok(Some(rule))
}

/// Change a filter; an agent only one an agent made (checked
/// while the script is open or in the same database call, so a filter cannot
/// change hands in between).
pub(crate) async fn update_filter(
    session: &SessionState,
    config: &Arc<AppConfig>,
    db_pool_manager: &db::pool::DbPoolManager,
    id: String,
    UpdateBody { rule: body, raw, version }: UpdateBody,
    writer: Writer,
) -> Result<Option<FilterRule>, AppError> {
    let agent = writer == Writer::Agent;
    if agent {
        agent_actions_allowed(raw.is_some(), body.actions.as_deref().unwrap_or_default())?;
        if body.priority.is_some() {
            return Err(agent_refused("Agents cannot reorder filters"));
        }
    }
    refuse_forward_in_demo(config, body.actions.as_deref())?;
    check_webhook_actions(db_pool_manager, &session.user_hash, body.actions.as_deref().unwrap_or_default()).await?;
    if config.demo.mode && raw.is_some() {
        return Err(demo_refused("Not available in the demo"));
    }
    if server_mode(config) {
        let mut s = open_script(config, session).await?;
        let current = s
            .script
            .rules()
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| AppError::NotFound("Filter rule not found".to_string()))?;
        check_version(&current, version.as_deref())?;
        if agent {
            agent_may_touch(&current, true)?;
        }
        let name = body.name.unwrap_or(current.name);
        let edit = match (raw, current.raw) {
            (Some(text), _) => RuleEdit::Raw { name, text },
            // A raw rule renamed or toggled without new text: keep its text.
            (None, Some(text)) if body.conditions.is_none() && body.actions.is_none() => RuleEdit::Raw { name, text },
            _ => RuleEdit::Structured {
                name,
                data: RuleData {
                    enabled: body.enabled.unwrap_or(current.enabled),
                    match_mode: body.match_mode.unwrap_or(current.match_mode),
                    conditions: body.conditions.unwrap_or(current.conditions),
                    actions: match body.actions {
                        Some(actions) => actions_with_keywords(db_pool_manager, &session.user_hash, actions).await?,
                        None => current.actions,
                    },
                    stop_processing: body.stop_processing.unwrap_or(current.stop_processing),
                },
            },
        };
        s.script.update(&id, edit).map_err(invalid_filter)?;
        let rules = s.script.rules();
        let rule = sieve_rule(db_pool_manager, &session.user_hash, rules, &id).await?;
        save_script(s).await?;
        return Ok(rule);
    }
    let changed = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
        if agent {
            match db::filters::get_filter(conn, &id)? {
                None => return Ok(Ok(None)),
                Some(current) => {
                    if let Err(e) = agent_may_touch(&current, true) {
                        return Ok(Err(e));
                    }
                }
            }
        }
        let rule = db::filters::update_filter(conn, &id, &body)?;
        let rules = db::filters::list_filters(conn).unwrap_or_default();
        Ok(Ok(rule.map(|rule| (rule, rules))))
    })
    .await
    .map_err(invalid_filter)??;
    let (rule, rules) = changed.ok_or_else(|| AppError::NotFound("Filter rule not found".to_string()))?;
    push_sieve_async(config, session, db_pool_manager, rules).await;
    Ok(Some(rule))
}

/// Delete a filter; an agent only one an agent made.
pub(crate) async fn delete_filter(
    session: &SessionState,
    config: &Arc<AppConfig>,
    db_pool_manager: &db::pool::DbPoolManager,
    id: String,
    version: Option<String>,
    writer: Writer,
) -> Result<(), AppError> {
    let agent = writer == Writer::Agent;
    if server_mode(config) {
        let mut s = open_script(config, session).await?;
        let current = s.script.rules().into_iter().find(|r| r.id == id).ok_or_else(|| AppError::NotFound("Filter rule not found".to_string()))?;
        check_version(&current, version.as_deref())?;
        if agent {
            agent_may_touch(&current, false)?;
        }
        s.script.delete(&id).map_err(AppError::NotFound)?;
        save_script(s).await?;
        return Ok(());
    }
    let deleted = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
        if agent
            && let Some(current) = db::filters::get_filter(conn, &id)?
            && let Err(e) = agent_may_touch(&current, false)
        {
            return Ok(Err(e));
        }
        let deleted = db::filters::delete_filter(conn, &id)?;
        let rules = db::filters::list_filters(conn).unwrap_or_default();
        Ok(Ok((deleted, rules)))
    })
    .await
    .map_err(AppError::InternalError)??;
    let (deleted, rules) = deleted;
    if !deleted {
        return Err(AppError::NotFound("Filter rule not found".to_string()));
    }
    push_sieve_async(config, session, db_pool_manager, rules).await;
    Ok(())
}

/// Name of the Sieve rule that holds senders marked "always junk".
pub(crate) const JUNK_SENDERS_RULE: &str = "Spam senders";

/// Whether a filter's "forward" action may forward a message (mail loops):
/// never in DEMO_MODE (its sink delivers to the demo's own inbox), never a
/// message from the account's own address or one of its identities (a
/// forward to oneself would come back and match again), and never one that
/// carries [`FILTER_FORWARD_HEADER`] (a filter forwarded it already, here or
/// on another Rave). Loads what it needs on first use.
pub(crate) struct ForwardGuard<'a> {
    demo: bool,
    login: &'a str,
    user_hash: &'a str,
    own: Option<Vec<String>>,
    forwarded: Option<HashSet<u32>>,
}

impl<'a> ForwardGuard<'a> {
    pub(crate) fn new(config: &AppConfig, login: &'a str, user_hash: &'a str) -> Self {
        Self { demo: config.demo.mode, login, user_hash, own: None, forwarded: None }
    }

    /// Whether the INBOX message `uid` from `from` may be forwarded.
    pub(crate) async fn allows(
        &mut self,
        db_pool_manager: &db::pool::DbPoolManager,
        imap_client: &dyn ImapClient,
        creds: &ImapCredentials,
        uid: u32,
        from: &str,
    ) -> bool {
        if self.demo {
            return false;
        }
        if self.own.is_none() {
            let identities = db::pool::with_user_db(db_pool_manager, self.user_hash, db::identities::list_identities).await;
            let mut own: Vec<String> = identities.unwrap_or_default().into_iter().map(|i| i.email.to_ascii_lowercase()).collect();
            own.push(self.login.to_ascii_lowercase());
            self.own = Some(own);
        }
        if own_address(from, self.own.as_deref().unwrap_or_default()) {
            return false;
        }
        if self.forwarded.is_none() {
            // An IMAP error counts as "forwarded": better a missed forward than a loop.
            match imap_client.find_uids_by_header(creds, "INBOX", FILTER_FORWARD_HEADER, "yes").await {
                Ok(uids) => self.forwarded = Some(uids.into_iter().collect()),
                Err(e) => {
                    tracing::warn!(error = %e, "filter forward: could not check for earlier forwards");
                    return false;
                }
            }
        }
        !self.forwarded.as_ref().is_some_and(|f| f.contains(&uid))
    }
}

/// Whether `from` (an address, perhaps with a display name) is one of `own`
/// (lower case), or empty.
fn own_address(from: &str, own: &[String]) -> bool {
    let addr = from.rsplit_once('<').map(|(_, a)| a.trim_end_matches('>')).unwrap_or(from).trim().to_ascii_lowercase();
    addr.is_empty() || own.contains(&addr)
}

/// The message a filter's "forward" action sends: the original's sender,
/// subject and snippet, marked with [`FILTER_FORWARD_HEADER`].
pub(crate) fn forward_message(login: &str, to: &str, msg: &db::messages::CachedMessage) -> SendableMessage {
    SendableMessage {
        from: login.to_string(),
        to: vec![to.to_string()],
        cc: vec![],
        bcc: vec![],
        subject: format!("Fwd: {}", msg.subject),
        text_body: format!(
            "---------- Forwarded message ----------\nFrom: {}\nSubject: {}\n\n{}",
            msg.from_address, msg.subject, msg.snippet
        ),
        html_body: None,
        in_reply_to: None,
        reply_to: None,
        references: None,
        attachments: vec![],
        auto_submitted: false,
        filter_forward: true,
        pgp: None,
        calendar: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a server-side script the action's options are checked as for
    /// Rave's own rules and written on one line (a Sieve comment).
    #[test]
    fn save_files_in_a_script_is_checked_and_one_line() {
        let action = |v: Option<&str>| FilterAction { action_type: "save_files".into(), action_value: v.map(str::to_string) };
        let out = checked_save_files(vec![action(Some("{\n  \"kinds\": \"all\",\n  \"folder_id\": 5\n}")), action(None)]).unwrap();
        assert_eq!(out[0].action_value.as_deref(), Some(r#"{"folder_id":5,"kinds":"all"}"#));
        assert_eq!(out[1].action_value.as_deref(), Some(r#"{"kinds":"pdf"}"#));
        assert!(checked_save_files(vec![action(Some(r#"{"kinds":"everything"}"#))]).is_err());
        assert!(checked_save_files(vec![action(Some(r#"{"folder_id":-1}"#))]).is_err());
        // Agents still may not.
        assert!(agent_actions_allowed(false, &[action(None)]).is_err());
    }

    #[test]
    fn a_stale_version_is_refused() {
        let rule = |version: Option<&str>| FilterRule {
            id: "s3".into(), name: "R".into(), enabled: true, priority: 0, conditions: vec![], match_mode: "all".into(),
            actions: vec![], stop_processing: false, created_at: String::new(), updated_at: String::new(), raw: None, agent: false,
            version: version.map(str::to_string),
        };
        assert!(check_version(&rule(Some("a")), Some("a")).is_ok());
        assert!(check_version(&rule(Some("a")), None).is_ok(), "an agent or older client sends none");
        assert!(check_version(&rule(None), Some("a")).is_ok(), "Rave's own rules have stable ids");
        let err = check_version(&rule(Some("b")), Some("a")).unwrap_err();
        assert!(format!("{err:?}").contains("FILTER_CHANGED"), "{err:?}");
    }

    #[test]
    fn own_addresses_are_recognised() {
        let own = vec!["alex@example.com".to_string(), "info@example.org".to_string()];
        assert!(own_address("alex@example.com", &own));
        assert!(own_address("Alex Morgan <ALEX@example.com>", &own));
        assert!(own_address("info@example.org", &own));
        assert!(own_address("", &own), "no sender: never forwarded");
        assert!(!own_address("sam@example.com", &own));
    }

    #[test]
    fn a_filter_forward_is_marked() {
        let msg = db::messages::CachedMessage {
            uid: 1,
            folder: "INBOX".into(),
            message_id: None,
            in_reply_to: None,
            references_header: None,
            subject: "Hello".into(),
            from_address: "sam@example.com".into(),
            from_name: String::new(),
            to_addresses: String::new(),
            cc_addresses: String::new(),
            date: String::new(),
            flags: String::new(),
            size: 1,
            has_attachments: false,
            snippet: "Hi".into(),
            reaction: None,
            date_epoch: 0,
            fetched_from: None,
        };
        let fwd = forward_message("alex@example.com", "kim@example.net", &msg);
        assert!(fwd.filter_forward && fwd.subject == "Fwd: Hello");
        let bytes = crate::send::build_rfc822_bytes(&fwd, "<a@example.com>").unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("X-Rave-Forwarded: yes\r\n"));
    }

    #[tokio::test]
    async fn the_forward_guard_stops_loops() {
        let data = tempfile::TempDir::new().unwrap();
        let pool = db::pool::DbPoolManager::new(data.path().to_str().unwrap().into(), 1, std::time::Duration::from_secs(60), 10);
        let imap = crate::imap::client::mock::MockImapClient::new();
        let creds = ImapCredentials { host: "imap.example.com".into(), port: 993, tls: true, email: "alex@example.com".into(), password: "x".into() };
        let mut config = crate::config::AppConfig::test_defaults();
        let mut guard = ForwardGuard::new(&config, "alex@example.com", "h");
        guard.own = Some(vec!["alex@example.com".into()]);
        guard.forwarded = Some([7].into_iter().collect());
        assert!(guard.allows(&pool, &imap, &creds, 8, "sam@example.com").await);
        assert!(!guard.allows(&pool, &imap, &creds, 7, "sam@example.com").await, "forwarded by a filter already");
        assert!(!guard.allows(&pool, &imap, &creds, 8, "Alex <alex@example.com>").await, "from the account itself");
        config.demo.mode = true;
        let mut demo = ForwardGuard::new(&config, "alex@example.com", "h");
        assert!(!demo.allows(&pool, &imap, &creds, 8, "sam@example.com").await, "never in the demo");
    }
}
