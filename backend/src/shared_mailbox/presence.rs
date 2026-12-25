//! Who has a conversation of a shared mailbox open, or is writing a reply
//! there, right now (board #262): so that two members do not answer the
//! same mail. In memory only, never written anywhere: each open window of a
//! member says so every [`HEARTBEAT_SECS`] (`routes::shared_conversations`),
//! and an entry not heard from for [`TTL_SECS`] is gone. Every change goes
//! to the mailbox's members over the WebSocket ([`MailEvent::SharedPresence`]).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::realtime::events::{EventBus, MailEvent};

/// How often a window says it is still there (the web app's interval).
pub const HEARTBEAT_SECS: u64 = 15;
/// Not heard from for this long: gone (a closed tab, a lost connection).
pub const TTL_SECS: u64 = 45;
/// Most windows tracked per mailbox (20 members with a few windows each).
const MAX_PER_MAILBOX: usize = 200;
/// Longest client id and thread key taken.
const MAX_CLIENT: usize = 64;
const MAX_THREAD: usize = 998;

/// What a member is doing with the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It is open (the reading pane or the full view).
    Viewing,
    /// A reply or forward to it is being written.
    Replying,
}

/// Someone present, as the members see it: one per member and
/// conversation (writing beats reading when they have several windows).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Present {
    pub login: String,
    pub thread: String,
    pub state: State,
}

#[derive(Debug, Clone)]
struct Entry {
    login: String,
    thread: String,
    state: State,
    until: Instant,
}

/// Mailbox id → (window id → what it shows).
static PRESENCE: LazyLock<Mutex<HashMap<i64, HashMap<String, Entry>>>> = LazyLock::new(Default::default);

/// A client's window id: what the web app makes up per tab.
pub fn valid_client(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_CLIENT && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_thread(key: &str) -> bool {
    let key = key.trim();
    !key.is_empty() && key.len() <= MAX_THREAD && !key.chars().any(char::is_control)
}

/// The window id of `login`'s window (two members never share one).
fn window(login: &str, client: &str) -> String {
    format!("{}\n{client}", login.to_lowercase())
}

fn snapshot_of(windows: &HashMap<String, Entry>) -> Vec<Present> {
    let mut best: HashMap<(String, String), State> = HashMap::new();
    for e in windows.values() {
        let s = best.entry((e.login.clone(), e.thread.clone())).or_insert(e.state);
        *s = (*s).max(e.state);
    }
    let mut out: Vec<Present> = best.into_iter().map(|((login, thread), state)| Present { login, thread, state }).collect();
    out.sort_by(|a, b| (&a.thread, &a.login).cmp(&(&b.thread, &b.login)));
    out
}

/// Drop what expired by `now`; whether anything did.
fn expire(windows: &mut HashMap<String, Entry>, now: Instant) -> bool {
    let before = windows.len();
    windows.retain(|_, e| e.until > now);
    windows.len() != before
}

/// `login`'s window `client` shows `thread` (`state`) as of `now`. The new
/// snapshot when what the members see changed (not for a heartbeat that
/// only keeps it), else None.
pub fn heartbeat_at(mailbox_id: i64, login: &str, client: &str, thread: &str, state: State, now: Instant) -> Option<Vec<Present>> {
    let mut all = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
    let windows = all.entry(mailbox_id).or_default();
    let expired = expire(windows, now);
    let before = snapshot_of(windows);
    let key = window(login, client);
    if !windows.contains_key(&key) && windows.len() >= MAX_PER_MAILBOX {
        return expired.then_some(before);
    }
    windows.insert(key, Entry { login: login.to_lowercase(), thread: thread.trim().to_string(), state, until: now + Duration::from_secs(TTL_SECS) });
    let after = snapshot_of(windows);
    (after != before || expired).then_some(after)
}

/// The window closed the conversation (or the page went away).
pub fn leave(mailbox_id: i64, login: &str, client: &str) -> Option<Vec<Present>> {
    let mut all = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
    let windows = all.get_mut(&mailbox_id)?;
    let before = snapshot_of(windows);
    windows.remove(&window(login, client));
    let after = snapshot_of(windows);
    if windows.is_empty() {
        all.remove(&mailbox_id);
    }
    (after != before).then_some(after)
}

/// Who is present in the mailbox now.
pub fn snapshot(mailbox_id: i64) -> Vec<Present> {
    let mut all = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(windows) = all.get_mut(&mailbox_id) else { return Vec::new() };
    expire(windows, Instant::now());
    snapshot_of(windows)
}

/// A member left the mailbox: their windows go. The new snapshot when that changed it.
pub fn forget_member(mailbox_id: i64, login: &str) -> Option<Vec<Present>> {
    let mut all = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
    let windows = all.get_mut(&mailbox_id)?;
    let before = windows.len();
    let login = login.to_lowercase();
    windows.retain(|_, e| e.login != login);
    (windows.len() != before).then(|| snapshot_of(windows))
}

/// The mailboxes whose presence changed because entries expired by `now`,
/// with their snapshots (the sweeper tells their members).
pub fn sweep_at(now: Instant) -> Vec<(i64, Vec<Present>)> {
    let mut all = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
    let mut changed = Vec::new();
    for (id, windows) in all.iter_mut() {
        if expire(windows, now) {
            changed.push((*id, snapshot_of(windows)));
        }
    }
    all.retain(|_, w| !w.is_empty());
    changed
}

/// Tell the mailbox's members who is present (`hashes`: their data dirs).
pub async fn announce(bus: &EventBus, hashes: &[String], mailbox_id: i64, people: Vec<Present>) {
    for hash in hashes {
        bus.publish(hash, MailEvent::SharedPresence { mailbox_id, people: people.clone() }).await;
    }
}

/// Every few seconds: what expired is told to the members (started with
/// the shared mailboxes, `super::start`).
pub(super) fn spawn_sweeper(ctx: super::Ctx) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            if crate::shutdown::is_requested() {
                return;
            }
            for (id, people) in sweep_at(Instant::now()) {
                let hashes = super::assign::member_hashes(&ctx.users.server_db, id).await;
                announce(&ctx.users.event_bus, &hashes, id, people).await;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeats_tell_only_changes_and_expire() {
        let id = 9_262_001;
        let t0 = Instant::now();
        let snap = heartbeat_at(id, "Alice@example.com", "tab1", "<t@example.com>", State::Viewing, t0).expect("new: a change");
        assert_eq!(snap, vec![Present { login: "alice@example.com".into(), thread: "<t@example.com>".into(), state: State::Viewing }]);
        // The same again: kept, nothing to tell.
        assert!(heartbeat_at(id, "alice@example.com", "tab1", "<t@example.com>", State::Viewing, t0 + Duration::from_secs(10)).is_none());
        // Another window of hers writing a reply: writing wins.
        let snap = heartbeat_at(id, "alice@example.com", "tab2", "<t@example.com>", State::Replying, t0 + Duration::from_secs(11)).unwrap();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].state, State::Replying);
        // Bob opens it too.
        let snap = heartbeat_at(id, "bob@example.com", "tab1", "<t@example.com>", State::Viewing, t0 + Duration::from_secs(12)).unwrap();
        assert_eq!(snap.iter().map(|p| p.login.as_str()).collect::<Vec<_>>(), ["alice@example.com", "bob@example.com"]);
        // Alice's reply window closes: she is still reading in tab1.
        let snap = leave(id, "alice@example.com", "tab2").unwrap();
        assert!(snap.iter().any(|p| p.login == "alice@example.com" && p.state == State::Viewing));
        // Nothing heard from tab1 for TTL: gone at the sweep; Bob (later) stays.
        let swept = sweep_at(t0 + Duration::from_secs(10 + TTL_SECS + 1));
        let (_, people) = swept.into_iter().find(|(m, _)| *m == id).expect("changed");
        assert_eq!(people.iter().map(|p| p.login.as_str()).collect::<Vec<_>>(), ["bob@example.com"]);
        // Bob removed from the mailbox: his windows go.
        assert_eq!(forget_member(id, "BOB@example.com"), Some(vec![]));
        assert!(snapshot(id).is_empty());
    }

    #[test]
    fn ids_and_keys_are_checked() {
        assert!(valid_client("a1-B_2"));
        assert!(!valid_client("") && !valid_client("a b") && !valid_client(&"x".repeat(65)));
        assert!(valid_thread("<t@example.com>"));
        assert!(!valid_thread(" ") && !valid_thread("a\nb") && !valid_thread(&"x".repeat(999)));
    }
}
