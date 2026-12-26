//! Comment threads on the cards of shared boards (feature `matrix`; #241,
//! from the server's `matrix::board_comments`, which keeps what the board
//! worker does live and re-exports these at its old path): a card's thread
//! root, sending a comment, reading a card's comments and its history.

use rave_chat::handle::{ClientHandle, RoomHandle};
use serde_json::{json, Value};

use crate::matrix::rooms::{message_shown, MEDIA_TYPES};
use crate::matrix::UserClient;
use crate::db;
use crate::tasks::board::Board;
use crate::tasks::comments::{self, CardAt, Step};
use crate::tasks::shared;

/// Comments read per card at most (the newest).
pub const MAX_COMMENTS: usize = 500;
const PAGE: u32 = 100;
/// State events read back per chain for the history.
const MAX_HISTORY: usize = 40;

/// One root made at a time on this server (the check of the homeserver's
/// card and the send belong together).
static ROOT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The card's `thread` as the homeserver has it now (another member's Rave
/// may have made the root a moment ago).
async fn thread_on_server(client: &ClientHandle, room: &RoomHandle, card: &str) -> Option<String> {
    let content = client.state_event(&room.id(), shared::CARD_EVENT, card).await.ok()?;
    content["thread"].as_str().filter(|t| t.starts_with('$')).map(str::to_string)
}

/// The card's thread root: the one it has, else one made now (the notice
/// sent, the card changed to name it).
pub async fn ensure_root(c: &UserClient, room: &RoomHandle, pool: &db::pool::DbPoolManager, user: &str, at: &CardAt) -> Result<String, String> {
    let (list, card) = (at.list_id, at.card.clone());
    let roots = db::pool::with_user_db(pool, user, move |conn| comments::roots(conn, list, &card)).await?;
    if let Some(r) = roots.into_iter().next() {
        return Ok(r);
    }
    let _guard = ROOT_LOCK.lock().await;
    let card = at.card.clone();
    let root = match thread_on_server(&c.handle(), room, &card).await {
        Some(r) => r,
        None => {
            // Made here meanwhile (another window of the user's)?
            let card2 = card.clone();
            let again = db::pool::with_user_db(pool, user, move |conn| comments::roots(conn, list, &card2)).await?;
            if let Some(r) = again.into_iter().next() {
                return Ok(r);
            }
            let sent = room.send_message(comments::root_content(&card, &at.title)).await.map_err(|e| e.to_string())?;
            tracing::info!(list, "Boards: a card's comment thread started");
            sent
        }
    };
    let (r2, card2) = (root.clone(), card.clone());
    let queued = db::pool::with_user_db(pool, user, move |conn| {
        comments::note_root(conn, list, &r2, &card2)?;
        shared::set_card_thread(conn, list, &card2, &r2)
    })
    .await?;
    if queued {
        shared::wake(user);
    }
    Ok(root)
}

/// A comment as typed in the composer (as a chat message is sent).
pub struct NewComment {
    pub body: String,
    /// The composer's HTML (`body` its plain fallback).
    pub formatted: Option<String>,
    /// `body` as typed (no Markdown).
    pub plain: bool,
    pub mentions: Vec<String>,
    /// Written by an MCP agent for the user.
    pub agent: bool,
}

/// Send a comment into the card's thread; returns its event id.
pub async fn send_comment(room: &RoomHandle, root: &str, c: NewComment) -> Result<String, crate::error::AppError> {
    use crate::error::AppError;
    let b = crate::matrix::chat::send::SendBody {
        body: c.body,
        formatted: c.formatted,
        plain: c.plain,
        mentions: c.mentions,
        room_mention: false,
        reply_to: None,
        thread: Some(root.to_string()),
        also_in_room: false,
    };
    let mut v = room.thread_reply(root, b).await?;
    if c.agent {
        v[comments::VIA_KEY] = json!("agent");
    }
    room.send_message(v).await.map_err(|e| AppError::ServiceUnavailable(format!("The comment was not sent: {e}")))
}

/// The events of one thread (newest first), at most `max`; `false`: the
/// read failed part way.
async fn thread_events(room: &RoomHandle, root: &str, max: usize) -> (Vec<Value>, bool) {
    if !rave_chat::handle::valid_event_id(root) {
        return (Vec::new(), false);
    }
    let mut out = Vec::new();
    let mut whole = true;
    let mut from: Option<String> = None;
    loop {
        let (chunk, next) = match room.thread_page(root, from.clone(), PAGE).await {
            Ok(p) => p,
            Err(e) => {
                tracing::debug!(error = %e, "Boards: a card's comments not read");
                whole = false;
                break;
            }
        };
        let empty = chunk.is_empty();
        out.extend(chunk);
        from = next;
        if from.is_none() || empty || out.len() >= max {
            break;
        }
    }
    out.truncate(max);
    (out, whole)
}

/// A card's comments (every root's thread), oldest first, in the shape of
/// the chat's timeline messages plus `mentions`, `via` and `root`; `false`:
/// a thread could not be read whole.
pub async fn read_comments(c: &UserClient, room: &RoomHandle, roots: &[String]) -> (Vec<Value>, bool) {
    let own = room.own_user_id();
    let mut events = Vec::new();
    let mut whole = true;
    for r in roots {
        let (got, ok) = thread_events(room, r, MAX_COMMENTS).await;
        whole &= ok;
        for v in got {
            events.push((r.clone(), v));
        }
    }
    events.sort_by_key(|(_, v)| v["origin_server_ts"].as_i64().unwrap_or(0));
    if events.len() > MAX_COMMENTS {
        events.drain(..events.len() - MAX_COMMENTS);
    }
    let mut names: std::collections::HashMap<String, (String, Option<String>)> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(events.len());
    for (root, v) in events {
        let sender = v["sender"].as_str().unwrap_or_default().to_string();
        if !names.contains_key(&sender) {
            let n = c.sender_name(room, &sender).await;
            let a = c.sender_avatar(room, &sender).await;
            names.insert(sender.clone(), (n, a));
        }
        let (name, avatar) = names.get(&sender).cloned().unwrap_or_default();
        out.push(comment_json(c, &v, &root, &sender, name, avatar, sender == own));
    }
    (out, whole)
}

fn comment_json(c: &UserClient, v: &Value, root: &str, sender: &str, name: String, avatar: Option<String>, own: bool) -> Value {
    let kind_of = v["type"].as_str().unwrap_or_default();
    let mut content = v["content"].clone();
    c.meta.vet_content(sender, &mut content);
    let (shown, media) = if kind_of == "m.room.encrypted" {
        (json!({ "kind": "utd" }), Value::Null)
    } else {
        match message_shown(&content) {
            Some(s) => {
                let media = s.msgtype.as_deref().filter(|t| MEDIA_TYPES.contains(t)).and_then(|t| crate::matrix::media::media_info(t, &content)).unwrap_or_default();
                (s.to_json(), media)
            }
            None => (json!({ "kind": "redacted" }), Value::Null),
        }
    };
    json!({
        "event_id": v["event_id"],
        "sender": sender,
        "sender_name": name,
        "sender_avatar": avatar,
        "own": own,
        "ts": v["origin_server_ts"],
        "kind": shown["kind"],
        "body": shown["body"],
        "formatted": shown["formatted"],
        "msgtype": shown["msgtype"],
        "filename": shown["filename"],
        "media": media,
        "mentions": comments::mentions(&content),
        "via": content[comments::VIA_KEY].as_str().filter(|v| *v == "agent"),
        "root": root,
    })
}

/// One chain of a card's state events, newest event `newest` first read,
/// returned oldest first; `true` when it reaches the first event.
async fn chain(room: &RoomHandle, newest: Option<String>) -> (Vec<Step>, bool) {
    let mut steps = Vec::new();
    let mut next = newest;
    let mut complete = false;
    while let Some(id) = next.take() {
        if steps.len() >= MAX_HISTORY {
            break;
        }
        if !rave_chat::handle::valid_event_id(&id) {
            break;
        }
        let v = match room.load_or_fetch(&id).await {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!(error = %e, "Boards: a card's history cut short");
                break;
            }
        };
        steps.push(Step {
            event_id: id,
            sender: v["sender"].as_str().unwrap_or_default().to_string(),
            ts: v["origin_server_ts"].as_i64().unwrap_or(0),
            content: v["content"].clone(),
        });
        next = v["unsigned"]["replaces_state"].as_str().map(str::to_string);
        if next.is_none() {
            complete = true;
        }
    }
    steps.reverse();
    (steps, complete)
}

/// What happened to a card, oldest first ([`comments::history`]), with
/// the senders' names.
pub async fn read_history(c: &UserClient, room: &RoomHandle, pool: &db::pool::DbPoolManager, user: &str, at: &CardAt) -> Result<Vec<Value>, String> {
    let (list, card) = (at.list_id, at.card.clone());
    let (content_event, place_event, board): (Option<String>, Option<String>, Option<String>) = db::pool::with_user_db(pool, user, move |conn| {
        conn.query_row(
            "SELECT c.content_event, c.place_event, l.board FROM board_cards c JOIN task_lists l ON l.id = c.list_id WHERE c.list_id = ?1 AND c.card_id = ?2",
            rusqlite::params![list, card],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())
    })
    .await?;
    let (content, complete) = chain(room, content_event).await;
    let (place, _) = chain(room, place_event).await;
    let mut out = comments::history(&content, complete, &place, &Board::read(board.as_deref()));
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for e in &mut out {
        let s = e["sender"].as_str().unwrap_or_default().to_string();
        if !names.contains_key(&s) {
            names.insert(s.clone(), c.sender_name(room, &s).await);
        }
        e["sender_name"] = json!(names.get(&s));
    }
    Ok(out)
}
