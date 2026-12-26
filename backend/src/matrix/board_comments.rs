//! Comments on the cards of shared boards, in the board's room (feature
//! `matrix`; the format and the parts without Matrix:
//! [`crate::tasks::comments`]; docs/tasks.md "Comments").
//!
//! - **The thread root**: at a card's first comment Rave sends the root
//!   notice ([`comments::root_content`]) and puts its event id into the card
//!   (`thread`). Before it does, it reads the card from the homeserver, so a
//!   root another member's Rave made meanwhile is taken instead.
//! - **Comments** are `m.thread` replies to the root (encrypted in the
//!   encrypted room), sent as the chat sends a thread message. Attachments
//!   go through the chat's own upload route with the root as the thread.
//! - **Reading**: the thread's events from `/relations` (decrypted by the
//!   SDK), every root of the card together, oldest first.
//! - **History**: the card's content and place events, read back one by one
//!   through `unsigned.replaces_state`.
//! - **Counts**: a comment seen live ([`index_live`]) or read goes into
//!   `board_comment_index` (event, card, time), a redaction takes it out;
//!   task lists count from there, never from the homeserver.
//! - **Live** ([`on_card_event`], [`on_message`], from the board worker):
//!   root notices are noted, a comment makes the browser read the card's
//!   comments again, and the user is notified (in Rave and by push) of a
//!   card assigned to them, a comment on their card and a mention of them;
//!   on a board at level `all` everyone else's changes also go into a
//!   bundle (`super::board_digest`).
//!
//! The roots, sending, reading and the history need no worker: they are
//! `rave_boards::threads` (#241).

pub use rave_boards::threads::{ensure_root, read_comments, read_history, send_comment, NewComment};

use rave_chat::handle::RoomHandle;
use serde_json::{json, Value};

use super::rooms::message_shown;
use crate::db;
use crate::realtime::events::{EventBus, MailEvent};
use crate::tasks::comments::{self, Reason};
use crate::tasks::shared;

/// An event that arrives older than this is not notified (the sync after
/// a long time away brings old ones).
const NOTIFY_RECENT_MS: i64 = 15 * 60 * 1000;
/// The longest comment preview in a notification.
const PREVIEW_CHARS: usize = 120;

/// A card's comments read again by the browser at most this often (a burst
/// of comments is one read at the end of it).
const REFETCH_GAP_MS: i64 = 2_000;
/// A member notifies the user of a board at most this often (in Rave and
/// by push); the rest of their burst is not told.
const NOTIFY_GAP_MS: i64 = 60_000;

static REFETCH: std::sync::LazyLock<std::sync::Mutex<comments::Debounce>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(comments::Debounce::new(REFETCH_GAP_MS)));
static NOTIFIED: std::sync::LazyLock<std::sync::Mutex<comments::Cooldown>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(comments::Cooldown::new(NOTIFY_GAP_MS)));

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Live: roots, comments and notifications
// ---------------------------------------------------------------------------

/// What the board worker passes along with a board room's event.
pub struct Live<'a> {
    pub room: &'a RoomHandle,
    pub pool: &'a std::sync::Arc<db::pool::DbPoolManager>,
    pub bus: &'a std::sync::Arc<EventBus>,
    pub user: &'a str,
    pub list: i64,
}

pub(super) async fn display_name(room: &RoomHandle, who: &str) -> String {
    let name = room.member_name(who).await;
    name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| who.to_string())
}

fn recent(v: &Value) -> bool {
    v["origin_server_ts"].as_i64().is_some_and(|ts| ts >= now_ms() - NOTIFY_RECENT_MS)
}

/// What [`notify`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Told.
    Yes,
    /// Held back by the per-member limit: a board at level `all` bundles it.
    Held,
    /// Not told (the board's notifications are off, or it was told before).
    No,
}

/// Tell the user (once per event, when the board's notifications are on):
/// a `TaskNotify` for the open Rave, and a push.
async fn notify(l: &Live<'_>, event: &str, task: &str, title: &str, reason: Reason, by: &str, preview: Option<String>) -> Told {
    let (list, ev) = (l.list, event.to_string());
    let ok: Result<_, String> = db::pool::with_user_db(l.pool, l.user, move |conn| Ok(comments::notify_enabled(conn, list)? && comments::first_notice(conn, &ev, now_ms())?)).await;
    if !matches!(ok, Ok(true)) {
        return Told::No;
    }
    // One per member per board a minute: a burst is not a burst of pushes.
    let key = format!("{}:{}:{by}", l.user, l.list);
    if !NOTIFIED.lock().unwrap_or_else(|e| e.into_inner()).allow(&key, now_ms()) {
        tracing::debug!(list = l.list, "Boards: a notification held back (the member's last one was a moment ago)");
        return Told::Held;
    }
    let name = display_name(l.room, by).await;
    let preview = preview.map(|p| crate::calendar::ics::clip_chars(p.trim(), PREVIEW_CHARS)).filter(|p| !p.is_empty());
    tracing::info!(user = %&l.user[..l.user.len().min(8)], list, reason = reason.as_str(), "Boards: the user notified");
    l.bus
        .publish(
            l.user,
            MailEvent::TaskNotify { list_id: l.list, task_id: task.to_string(), reason: reason.as_str().to_string(), by: name.clone(), title: title.to_string(), preview: preview.clone(), summary: None },
        )
        .await;
    if let Some(push) = crate::web_push::global() {
        use crate::push_text::BoardNotice;
        let card = crate::calendar::ics::clip_chars(title.trim(), 80);
        let preview = preview.unwrap_or_default();
        let notice = match reason {
            Reason::Assigned => BoardNotice::Assigned { by: &name, card: &card },
            Reason::Comment => BoardNotice::Commented { by: &name, card: &card, preview: &preview },
            Reason::Mention => BoardNotice::Mentioned { by: &name, card: &card, preview: &preview },
        };
        if let Err(e) = push.push_task(l.user, l.list, task, &notice).await {
            tracing::warn!(error = %e, "Boards: task push failed");
        }
    }
    Told::Yes
}

/// What Rave held of a card before one of its events went into the
/// projection ([`held`]).
pub struct Held {
    /// The user's Matrix ID on the board.
    me: String,
    /// Who the card was assigned to.
    assignees: Vec<String>,
    /// The card's content and place as held (`{}`: none).
    content: Value,
    place: Value,
    /// The board is at level `all`.
    all: bool,
}

/// Before a card's content or place event goes into the projection: what
/// the user is to be told about needs the card as it was. `None` when
/// nothing can come of it (the user's own change, not an agent's, or the
/// board's notifications off).
pub async fn held(l: &Live<'_>, v: &Value, own: bool) -> Option<Held> {
    let card = v["state_key"].as_str()?.to_string();
    let agent = crate::tasks::digest::by_agent(&v["content"]);
    if own && !agent {
        return None;
    }
    let list = l.list;
    db::pool::with_user_db(l.pool, l.user, move |conn| {
        use rusqlite::OptionalExtension;
        let level = comments::notify_level(conn, list)?;
        if level == comments::Level::Off || (own && level != comments::Level::All) {
            return Ok::<_, String>(None);
        }
        let me = shared::room(conn, list)?.map(|r| r.user_id).unwrap_or_default();
        let row: Option<(String, String)> = conn
            .query_row("SELECT content_json, place_json FROM board_cards WHERE list_id = ?1 AND card_id = ?2", rusqlite::params![list, card], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(|e| e.to_string())?;
        let (content, place) = row.unwrap_or_default();
        let read = |s: &str| serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({}));
        let content = read(&content);
        let assignees = match shared::read_card(&content) {
            shared::CardRead::Card(f) => f.assignees,
            _ => Vec::new(),
        };
        Ok(Some(Held { me, assignees, place: read(&place), content, all: level == comments::Level::All }))
    })
    .await
    .ok()
    .flatten()
}

/// After a card's content or place event went in (`held`: [`held`]
/// before): the user is told when someone else assigned the card to them,
/// and on a board at level `all` the change goes into its bundle.
pub async fn on_card_event(l: &Live<'_>, v: &Value, held: Held) {
    let (Some(card), Some(event), Some(sender), Some(kind)) = (v["state_key"].as_str(), v["event_id"].as_str(), v["sender"].as_str(), v["type"].as_str()) else { return };
    if !recent(v) {
        return;
    }
    // Assigned to the user: told on its own; the bundle has it only when
    // the per-member limit held that back.
    let mut told = None;
    if let (shared::CARD_EVENT, shared::CardRead::Card(after)) = (kind, shared::read_card(&v["content"]))
        && comments::newly_assigned(&held.me, sender, &held.assignees, &after.assignees)
    {
        let (list, card) = (l.list, card.to_string());
        if let Ok(Some(task)) = db::pool::with_user_db(l.pool, l.user, move |conn| Ok::<_, String>(comments::card_people(conn, list, &card)?.map(|h| h.task_id))).await {
            told = Some(notify(l, event, &task, &after.title, Reason::Assigned, sender, None).await);
        }
    }
    if held.all && matches!(told, None | Some(Told::Held)) {
        let Some(change) = crate::tasks::digest::card_change(kind, &held.content, &held.place, &v["content"]) else { return };
        let label = super::board_digest::label_of(&v["content"], &held.content);
        super::board_digest::note(l, event, sender, crate::tasks::digest::by_agent(&v["content"]), change, card, label).await;
    }
}

/// A comment in a board room (also one not decrypted yet: its thread
/// relation is in the clear) goes into the card's count.
pub async fn index_live(l: &Live<'_>, v: &Value) {
    let (Some(event), Some(root), Some(ts)) = (v["event_id"].as_str(), comments::thread_of(&v["content"]), v["origin_server_ts"].as_i64()) else { return };
    let (list, event) = (l.list, event.to_string());
    let r = db::pool::with_user_db(l.pool, l.user, move |conn| match comments::card_of_root(conn, list, &root)? {
        Some(card) => comments::index_reply(conn, list, &card, Some(&root), &event, ts),
        None => Ok(()),
    })
    .await;
    if let Err(e) = r {
        tracing::debug!(error = %e, "Boards: a comment not counted");
    }
}

/// A message in a board room: a root notice is noted, a comment makes the
/// browser read the card's comments again and may notify the user.
pub async fn on_message(l: &Live<'_>, v: &Value, own: bool) {
    let content = &v["content"];
    let Some(event) = v["event_id"].as_str() else { return };
    if let Some(card) = comments::root_card(content) {
        // Only a member's notice for a card the board has, not one inside a
        // thread (or any other relation); a card keeps few roots.
        let in_thread = content.get("m.relates_to").is_some();
        let sender = v["sender"].as_str().unwrap_or_default();
        let level = super::boards::member_level(l.room, sender).await;
        let (list, root) = (l.list, event.to_string());
        let _ = db::pool::with_user_db(l.pool, l.user, move |conn| comments::accept_root(conn, list, &root, &card, level, in_thread)).await;
        return;
    }
    let Some(root) = comments::thread_of(content) else { return };
    index_live(l, v).await;
    let (list, root2) = (l.list, root.clone());
    let found: Result<_, String> = db::pool::with_user_db(l.pool, l.user, move |conn| {
        let Some(card) = comments::card_of_root(conn, list, &root2)? else { return Ok(None) };
        let me = shared::room(conn, list)?.map(|r| r.user_id).unwrap_or_default();
        Ok(comments::card_people(conn, list, &card)?.map(|p| (me, card.clone(), p)))
    })
    .await;
    let Ok(Some((me, card_id, card))) = found else { return };
    refetch_comments(l, &card.task_id).await;
    let sender = v["sender"].as_str().unwrap_or_default();
    if content["m.relates_to"]["rel_type"] != "m.replace" {
        note_comment(l, v, &root, sender).await;
    }
    // The user's own comments are never told; their agent's go into a
    // bundle (board at level `all`).
    let agent = crate::tasks::digest::by_agent(content);
    if (own && !agent) || !recent(v) || content["m.relates_to"]["rel_type"] == "m.replace" {
        return;
    }
    let mut told = None;
    if let Some(reason) = comments::comment_reason(&me, sender, &comments::mentions(content), &card.assignees, card.created_by.as_deref()) {
        let preview = message_shown(content).and_then(|s| match s.kind {
            "media" => s.filename.or(s.body),
            _ => s.body,
        });
        told = Some(notify(l, event, &card.task_id, &card.title, reason, sender, preview).await);
    }
    if matches!(told, None | Some(Told::Held)) {
        super::board_digest::note(l, event, sender, agent, crate::tasks::digest::Change::Commented, &card_id, String::new()).await;
    }
}

/// Someone else's comment (or an agent's with the user's account) marks its
/// card as changed since the user last looked (`crate::tasks::seen`); the
/// board's counts load again.
async fn note_comment(l: &Live<'_>, v: &Value, root: &str, sender: &str) {
    let (Some(event), Some(ts)) = (v["event_id"].as_str(), v["origin_server_ts"].as_i64()) else { return };
    let agent = v["content"][comments::VIA_KEY].as_str() == Some("agent");
    let (list, root, event, sender, live) = (l.list, root.to_string(), event.to_string(), sender.to_string(), recent(v));
    let noted = db::pool::with_user_db(l.pool, l.user, move |conn| {
        let Some(card) = comments::card_of_root(conn, list, &root)? else { return Ok(false) };
        crate::tasks::seen::note_comment(conn, list, &card, crate::tasks::seen::Comment { event_id: &event, sender: &sender, agent, ts, live })
    })
    .await;
    if matches!(noted, Ok(true)) {
        let ev = MailEvent::BoardUpdate { list_id: l.list, kind: "changed".into(), cards: Vec::new(), by: None, column: None, title: None, joined: false };
        l.bus.publish(l.user, ev).await;
    }
}

/// Make the browser read a card's comments again: at once, or (in a burst)
/// once at the end of [`REFETCH_GAP_MS`].
async fn refetch_comments(l: &Live<'_>, task: &str) {
    let key = format!("{}:{task}", l.user);
    let event = || MailEvent::BoardUpdate { list_id: l.list, kind: "comments".into(), cards: vec![task.to_string()], by: None, column: None, title: None, joined: false };
    let gate = REFETCH.lock().unwrap_or_else(|e| e.into_inner()).admit(&key, now_ms());
    match gate {
        comments::Gate::Now => l.bus.publish(l.user, event()).await,
        comments::Gate::Later(ms) => {
            let (bus, user, ev) = (l.bus.clone(), l.user.to_string(), event());
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms.max(0) as u64)).await;
                REFETCH.lock().unwrap_or_else(|e| e.into_inner()).fired(&key, now_ms());
                bus.publish(&user, ev).await;
            });
        }
        comments::Gate::Skip => {}
    }
}

/// Tries to decrypt a comment that came encrypted (its room key had not
/// arrived yet) a few times over a minute, and handles it as
/// [`on_message`] once it is.
pub fn retry_encrypted(room: RoomHandle, pool: std::sync::Arc<db::pool::DbPoolManager>, bus: std::sync::Arc<EventBus>, user: String, list: i64, v: Value, own: bool) {
    let Some(id) = v["event_id"].as_str().filter(|e| rave_chat::handle::valid_event_id(e)).map(str::to_string) else { return };
    tokio::spawn(async move {
        for wait in [2u64, 5, 15, 40] {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            let Ok(dec) = room.event(&id).await else { continue };
            if dec["type"] == "m.room.message" {
                let l = Live { room: &room, pool: &pool, bus: &bus, user: &user, list };
                on_message(&l, &dec, own).await;
                return;
            }
        }
        tracing::debug!(list, "Boards: a comment stayed undecryptable");
    });
}
