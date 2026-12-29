//! The filter action *Notify a webhook* (`notify_webhook`): when a rule
//! matches new mail, the one webhook the rule names gets a `message.filtered`
//! event with the rule, where the message is, its sender, subject and date.
//!
//! - **Opt-in per rule**: the user picks with the rule's conditions which mail
//!   reaches the receiver (*mail from the alarm company*), so a receiver that
//!   only reacts (Home Assistant turning on a light) need not read the
//!   mailbox. Never the body, attachments or other headers: a receiver that
//!   needs more reads the message through MCP with a token of its own.
//! - **Which webhooks**: only one of the user's that takes `message.filtered`
//!   (ticked in its settings, which asks for the password as any new event
//!   does); checked when the rule is saved (`crate::filters`) and again
//!   when it runs. A hook turned off, deleted underneath (a server-side
//!   script names hooks Rave cannot hold back) or without the event gets
//!   nothing. A hook a rule names cannot be deleted (`routes::webhooks`).
//! - **Rave runs it**, as *Save attachments to Files*, whether or not the
//!   rules go to the mail server's Sieve: new mail in the inbox
//!   (`realtime::idle::process_new_messages`, after the rule's other
//!   actions, so `folder` and `uid` say where the mail went), and mail the
//!   server's Sieve filed into another folder or left in the inbox
//!   (`files::filter_save`, `folder_arrivals` and `script_inbox_arrivals`).
//!   Not *Apply to inbox* or *Also apply* (old mail is no news).
//! - **Once** per rule and stored message (its folder, UID validity and UID,
//!   with its Message-ID), for as long as the queue keeps delivered events
//!   (`db::webhooks::DONE_KEEP_SECS`): mail Rave filed itself and the sync
//!   then finds at that UID is matched there again. Not by Message-ID alone:
//!   alarm panels and other devices send every alert with one fixed
//!   Message-ID, and each is news. A move without a UID (a server without
//!   UIDPLUS) can be announced again when the sync finds the message.
//! - The same queue, signature, retries and delivery log as the other events.

use serde_json::{Value, json};

use super::{EVENT_FILTERED, MAX_NAME_FIELD_CHARS, MAX_SUBJECT_CHARS, Webhooks, clip, new_event_id, now, rfc3339};
use crate::db;
use crate::db::filters::FilterRule;

/// The action's type (in the rave-sieve crate, whose Sieve code leaves it to Rave).
pub use rave_sieve::rules::NOTIFY_WEBHOOK_ACTION as ACTION;

/// Whether a rule notifies a webhook.
pub fn notifies(rule: &FilterRule) -> bool {
    rule.actions.iter().any(|a| a.action_type == ACTION)
}

/// The webhooks a rule notifies (their ids, each once).
pub fn hooks_of(rule: &FilterRule) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for a in rule.actions.iter().filter(|a| a.action_type == ACTION) {
        if let Some(id) = a.action_value.as_deref().map(str::trim).filter(|v| !v.is_empty())
            && !ids.iter().any(|x| x == id)
        {
            ids.push(id.to_string());
        }
    }
    ids
}

/// What a `message.filtered` event says of the message.
#[derive(Debug, Clone)]
pub struct FilteredMeta {
    /// Where the message is now (IMAP name).
    pub folder: String,
    /// Its UID there; `None` when a move by the rule did not say (no UIDPLUS).
    pub uid: Option<u32>,
    pub subject: String,
    pub from_name: String,
    pub from_address: String,
    pub date_epoch: i64,
    /// For dedupe only; not sent.
    pub message_id: Option<String>,
}

impl FilteredMeta {
    /// A cached message, now at `uid` in `folder`.
    pub fn of(m: &db::messages::CachedMessage, folder: &str, uid: Option<u32>) -> Self {
        FilteredMeta {
            folder: folder.to_string(),
            uid,
            subject: m.subject.clone(),
            from_name: m.from_name.clone(),
            from_address: m.from_address.clone(),
            date_epoch: m.date_epoch,
            message_id: m.message_id.clone(),
        }
    }

    /// One event per rule and stored message (see the module's *Once*).
    fn dedupe_key(&self, rule_id: &str, uid_validity: u32) -> String {
        let at = format!("{}:{uid_validity}:{}", self.folder, self.uid.map_or(String::from("?"), |u| u.to_string()));
        match self.message_id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => format!("filtered:{rule_id}:{id}:{at}"),
            None => format!("filtered:{rule_id}:{at}"),
        }
    }
}

/// The event's body: the rule, where the message is, its sender, subject
/// and date. Never the body, attachments or other headers.
pub fn payload(id: &str, sent_at: i64, login: &str, hook: &str, rule: &FilterRule, uid_validity: u32, m: &FilteredMeta) -> Value {
    json!({
        "event": EVENT_FILTERED,
        "id": id,
        "sent_at": rfc3339(sent_at),
        "login": login,
        "rule": { "id": rule.id, "name": clip(&rule.name, MAX_NAME_FIELD_CHARS) },
        "folder": m.folder,
        "uid": m.uid,
        "uid_validity": uid_validity,
        "subject": clip(&m.subject, MAX_SUBJECT_CHARS),
        "from_name": clip(&m.from_name, MAX_NAME_FIELD_CHARS),
        "from_address": clip(&m.from_address, MAX_NAME_FIELD_CHARS * 3),
        "date_epoch": m.date_epoch,
        "hook": hook,
    })
}

impl Webhooks {
    /// Rule `rule` matched a message: queue `message.filtered` for each
    /// webhook it names that is on and takes the event. Returns how many
    /// were queued (a repeat for the same rule and message is not).
    pub async fn mail_filtered(&self, user: &str, login: &str, rule: &FilterRule, meta: &FilteredMeta) -> usize {
        let wanted = hooks_of(rule);
        if wanted.is_empty() {
            return 0;
        }
        let (login, rule, meta) = (login.to_string(), rule.clone(), meta.clone());
        let res: Result<usize, String> = db::pool::with_user_db(&self.pool, user, move |c| {
            let uid_validity = db::folders::get_folder(c, &meta.folder)?.map_or(0, |f| f.uid_validity);
            let at = now();
            let id = new_event_id();
            let dedupe = meta.dedupe_key(&rule.id, uid_validity);
            let mut queued = 0;
            for hook_id in &wanted {
                let Some(h) = db::webhooks::get(c, hook_id)? else { continue };
                if !h.enabled || !h.has_event(EVENT_FILTERED) {
                    continue;
                }
                let body = payload(&id, at, &login, &h.id, &rule, uid_validity, &meta).to_string();
                let delivery = new_event_id();
                let e = db::webhooks::NewEvent {
                    hook_id: &h.id,
                    event_id: &id,
                    delivery_id: &delivery,
                    event_type: EVENT_FILTERED,
                    dedupe_key: &dedupe,
                    body: body.as_bytes(),
                    now: at,
                };
                if db::webhooks::enqueue(c, &e)? {
                    queued += 1;
                }
            }
            Ok(queued)
        })
        .await;
        match res {
            Ok(0) => 0,
            Ok(n) => {
                self.pending.lock().unwrap().insert(user.to_string());
                self.wake.notify_one();
                n
            }
            Err(e) => {
                tracing::warn!(error = %e, "Webhooks: could not queue a filter's notice");
                0
            }
        }
    }
}

/// Run rule `rule`'s *Notify a webhook* actions for message `m`, now at
/// `uid` in `folder` (nothing when webhooks are off).
pub async fn run_rule(user: &str, login: &str, rule: &FilterRule, m: &db::messages::CachedMessage, folder: &str, uid: Option<u32>) {
    if notifies(rule)
        && let Some(hooks) = super::global()
    {
        hooks.mail_filtered(user, login, rule, &FilteredMeta::of(m, folder, uid)).await;
    }
}

/// For tests of the paths that run the action: a user of the test service
/// (`webhooks::install_for_tests`) with a hook, and what was queued for them.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Arc;

    use super::super::{Webhooks, install_for_tests, new_hook_id, now};
    use crate::db;

    /// The test service's database pool: the user's mail and rules go there
    /// too, so the service finds the folders and the hook.
    pub fn pool() -> Arc<db::pool::DbPoolManager> {
        Arc::clone(&install_for_tests().pool)
    }

    /// A new user with an enabled hook taking `events` (space-separated); its id.
    pub async fn user_with_hook(events: &str) -> (String, String) {
        let svc: &Webhooks = install_for_tests();
        let user = format!("{:032x}", rand::random::<u128>());
        crate::auth::user_data::provision_user_data(super::super::TEST_DIR.get().unwrap(), &user).unwrap();
        let id = new_hook_id();
        let h = db::webhooks::Hook {
            id: id.clone(),
            name: "Home".into(),
            url_sealed: svc.seal_url(&user, &id, "http://127.0.0.1:9/hook"),
            url_display: "http://127.0.0.1:9".into(),
            secret_sealed: svc.seal_secret(&user, &id, "whsec_test"),
            prev_secret_sealed: None,
            prev_secret_until: None,
            scopes: "mail.read".into(),
            events: events.into(),
            options: "{}".into(),
            token_id: None,
            enabled: true,
            disabled_reason: None,
            fail_streak: 0,
            first_fail_at: None,
            last_success_at: None,
            last_error: None,
            last_attempt_at: None,
            created_at: now(),
            updated_at: now(),
        };
        db::pool::with_user_db(&svc.pool, &user, move |c| db::webhooks::insert(c, &h, super::super::MAX_PER_USER)).await.unwrap();
        (user, id)
    }

    /// The bodies of the user's queued `message.filtered` events, oldest first.
    pub async fn queued(user: &str) -> Vec<serde_json::Value> {
        let rows = db::pool::with_user_db(&install_for_tests().pool, user, |c| {
            let mut st = c.prepare("SELECT body FROM webhook_events WHERE event_type = 'message.filtered' ORDER BY id")?;
            let rows = st.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
            rows.collect::<Result<Vec<_>, _>>().map_err(db::DbError::from)
        })
        .await
        .unwrap();
        rows.iter().map(|b| serde_json::from_slice(b).unwrap()).collect()
    }
}
