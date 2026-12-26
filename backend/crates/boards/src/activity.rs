//! A shared board's activity log from its room (feature `matrix`; the
//! entries themselves: [`crate::tasks::activity`]; docs/tasks.md
//! "Activity").
//!
//! The room's timeline is read backwards with `/messages`, only the card
//! events and messages (comments) asked for; each card event is compared
//! with the content it replaced (`unsigned.prev_content`, else that event
//! fetched). A call reads pages of about as many events as entries asked
//! for until it has them (after the filters) or has made [`MAX_REQUESTS`]
//! requests, and returns the token to read on from: a long history comes a
//! page at a time.

use std::collections::HashMap;

use rave_chat::handle::RoomHandle;
use serde_json::{json, Value};

use crate::matrix::rooms::message_shown;
use crate::matrix::UserClient;
use crate::db;
use crate::tasks::activity::{self, Cards, Filter};
use crate::tasks::shared::{CARD_EVENT, PLACE_EVENT};

/// `/messages` requests per call at most (a filter that matches little
/// stops here, with a token to read on).
const MAX_REQUESTS: usize = 10;
/// Replaced events fetched per call at most (when the homeserver does not
/// send `prev_content`).
const MAX_FETCHES: usize = 100;
/// One `/messages` request at most this long (the SDK retries a server
/// error with growing waits; a token the server cannot read is one).
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// The longest page token taken.
const MAX_TOKEN: usize = 512;

/// The most entries a call is asked for (and events read per request).
pub const MAX_LIMIT: usize = 100;

/// One page of the log, newest first; `next`: the token for older entries
/// (`None`: the room's history read to its start).
pub struct ActivityPage {
    pub entries: Vec<Value>,
    pub next: Option<String>,
}

/// What a call asks for: the filter, where to read on from (a token from an
/// earlier page, `None`: the newest) and about how many entries.
pub struct Ask {
    pub filter: Filter,
    pub from: Option<String>,
    pub limit: usize,
}

/// Why the log could not be read.
pub enum ActivityError {
    /// `from` is not a token of this room.
    BadToken,
    Failed(String),
}

/// The content a state event replaced: as the homeserver sent it, or that
/// event fetched (`fetches` counts down).
async fn prev_of(room: &RoomHandle, v: &Value, fetches: &mut usize, seen: &HashMap<String, Value>) -> Option<Value> {
    if let Some(p) = activity::prev_content(v) {
        return Some(p.clone());
    }
    let id = activity::replaces(v)?;
    if let Some(c) = seen.get(id) {
        return Some(c.clone());
    }
    if *fetches == 0 {
        return None;
    }
    *fetches -= 1;
    if !rave_chat::handle::valid_event_id(id) {
        return None;
    }
    let v = room.load_or_fetch(id).await.ok()?;
    Some(v["content"].clone())
}

/// Read the board's log from `ask.from` until `ask.limit` entries pass the
/// filter (a page of events is read whole, so a few more may come).
pub async fn read_activity(c: &UserClient, room: &RoomHandle, pool: &db::pool::DbPoolManager, user: &str, list: i64, ask: Ask) -> Result<ActivityPage, ActivityError> {
    let Ask { filter, from, limit } = ask;
    if from.as_deref().is_some_and(|f| f.len() > MAX_TOKEN || !f.bytes().all(|b| b.is_ascii_graphic())) {
        return Err(ActivityError::BadToken);
    }
    let ((board, me), cards) = db::pool::with_user_db(pool, user, move |conn| Ok((activity::board_of(conn, list)?, Cards::read(conn, list)?))).await.map_err(ActivityError::Failed)?;
    let types = vec![CARD_EVENT.to_string(), PLACE_EVENT.to_string(), "m.room.message".to_string(), "m.room.encrypted".to_string()];
    let mut token = from;
    let mut out = Vec::new();
    let page_size = limit.clamp(1, MAX_LIMIT) as u64;
    let mut fetches = MAX_FETCHES;
    // Card contents of this call by event id: an older event's replaced
    // content is often on the same pages.
    let mut seen: HashMap<String, Value> = HashMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for i in 0..MAX_REQUESTS {
        // The caller's token (one of ours after that).
        let theirs = i == 0 && token.is_some();
        let (events, end) = match tokio::time::timeout(REQUEST_TIMEOUT, room.messages_back(token.clone(), page_size, types.clone())).await {
            Ok(Ok(p)) => p,
            // Most likely a token the server cannot read (it answers 500).
            Err(_) if theirs => return Err(ActivityError::BadToken),
            Err(_) => return Err(ActivityError::Failed("timed out".into())),
            Ok(Err(e)) => {
                let bad = theirs && e.bad_request;
                return Err(if bad { ActivityError::BadToken } else { ActivityError::Failed(e.text) });
            }
        };
        for v in &events {
            if v["type"] == CARD_EVENT
                && let Some(id) = v["event_id"].as_str()
            {
                seen.insert(id.to_string(), v["content"].clone());
            }
        }
        for mut v in events {
            if !activity::wanted(&v) {
                continue;
            }
            let is_state = v["type"] == CARD_EVENT || v["type"] == PLACE_EVENT;
            let prev = if is_state { prev_of(room, &v, &mut fetches, &seen).await } else { None };
            if !is_state {
                let sender = v["sender"].as_str().unwrap_or_default().to_string();
                c.meta.vet_content(&sender, &mut v["content"]);
            }
            for mut e in activity::entries(&v, prev.as_ref(), &cards, &board, &me) {
                if !filter.keeps(&e) {
                    continue;
                }
                if e["action"] == "comment"
                    && e["utd"] != true
                    && let Some(s) = message_shown(&v["content"])
                {
                    let text = if s.kind == "media" { s.filename.or(s.body) } else { s.body };
                    e["body"] = json!(text.map(|b| crate::calendar::ics::clip_chars(b.trim(), activity::PREVIEW_CHARS)));
                    e["msgtype"] = json!(s.msgtype);
                }
                let s = e["sender"].as_str().unwrap_or_default().to_string();
                if !names.contains_key(&s) {
                    let n = c.sender_name(room, &s).await;
                    names.insert(s.clone(), n);
                }
                e["sender_name"] = json!(names.get(&s));
                out.push(e);
            }
        }
        // No more: no end token, or the same token again.
        let next = end.filter(|end| Some(end) != token.as_ref());
        token = next;
        if token.is_none() || out.len() >= limit {
            break;
        }
    }
    Ok(ActivityPage { entries: out, next: token })
}
