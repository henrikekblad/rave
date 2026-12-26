//! Sending a chat message (feature `matrix`): [`send_message`] sends what
//! the composer made ([`SendBody`]), as a reply or in a thread, for
//! `POST /api/chat/rooms/{id}/messages`, the agents' `chat_send_message` and
//! task card comments.

use matrix_sdk::room::reply::{EnforceThread, Reply};
use matrix_sdk::ruma::events::room::message::{AddMentions, ReplyWithinThread, RoomMessageEventContentWithoutRelation};
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk::Room;
use serde::Deserialize;

use crate::ChatError;
use crate::rooms::MAX_BODY;
use crate::UserClient;

/// Most users one message mentions.
const MAX_MENTIONS: usize = 100;
#[derive(Deserialize)]
pub struct SendBody {
    pub body: String,
    /// The composer's HTML; `body` is then its plain-text fallback.
    #[serde(default)]
    pub formatted: Option<String>,
    /// Send `body` as typed (no Markdown).
    #[serde(default)]
    pub plain: bool,
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(default)]
    pub room_mention: bool,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default)]
    pub also_in_room: bool,
}

fn event_id(id: &str) -> Result<OwnedEventId, ChatError> {
    OwnedEventId::try_from(id).map_err(|_| ChatError::BadRequest("bad event id".to_string()))
}

/// The message as typed, without a relation yet.
pub fn content(b: &SendBody) -> Result<RoomMessageEventContentWithoutRelation, ChatError> {
    if b.body.len() > MAX_BODY || b.formatted.as_ref().is_some_and(|f| f.len() > MAX_BODY) {
        return Err(ChatError::BadRequest("message too long".to_string()));
    }
    if b.mentions.len() > MAX_MENTIONS {
        return Err(ChatError::BadRequest("too many mentions".to_string()));
    }
    let users = b
        .mentions
        .iter()
        .map(|u| OwnedUserId::try_from(u.as_str()).map_err(|_| ChatError::BadRequest("bad user id".to_string())))
        .collect::<Result<Vec<_>, _>>()?;
    let mut content = match b.formatted.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(html) => RoomMessageEventContentWithoutRelation::text_html(b.body.as_str(), html),
        None if b.plain => RoomMessageEventContentWithoutRelation::text_plain(b.body.as_str()),
        None => RoomMessageEventContentWithoutRelation::text_markdown(b.body.as_str()),
    };
    // Older web apps send Markdown without mentions: leave `m.mentions` out
    // for them, as before.
    if b.formatted.is_some() || b.plain || !users.is_empty() || b.room_mention {
        let mut mentions = Mentions::with_user_ids(users);
        mentions.room = b.room_mention;
        content.mentions = Some(mentions);
    }
    Ok(content)
}

/// The relation a message gets: a reply, a message in a thread, or none.
pub fn reply_for(reply_to: Option<&str>, thread: Option<&str>) -> Result<Option<Reply>, ChatError> {
    Ok(match (thread, reply_to) {
        // In a thread: after its latest message (or the root, for the
        // first answer), not as a quote.
        (Some(root), latest) => Some(Reply {
            event_id: event_id(latest.unwrap_or(root))?,
            enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No),
            add_mentions: AddMentions::No,
        }),
        (None, Some(target)) => Some(Reply { event_id: event_id(target)?, enforce_thread: EnforceThread::MaybeThreaded, add_mentions: AddMentions::Yes }),
        (None, None) => None,
    })
}

fn reply_failed(e: impl std::fmt::Display) -> ChatError {
    tracing::debug!(error = %e, "Matrix: reply target");
    ChatError::NotFound("The message to answer was not found".to_string())
}

/// Send what the composer made, through the SDK's send queue.
pub async fn send_message(c: &UserClient, room: &Room, b: SendBody) -> Result<(), ChatError> {
    let content = content(&b)?;
    let t = c.timeline(room.room_id()).await.map_err(ChatError::InternalError)?;
    let send = |e: matrix_sdk_ui::timeline::Error| ChatError::InternalError(e.to_string());
    match reply_for(b.reply_to.as_deref(), b.thread.as_deref())? {
        None => {
            t.send(content.with_relation(None).into()).await.map_err(send)?;
        }
        Some(reply) => {
            let root = b.thread.as_deref().map(event_id).transpose()?;
            let first = room.make_reply_event(content.clone(), reply).await.map_err(reply_failed)?;
            t.send(first.into()).await.map_err(send)?;
            if let (Some(root), true) = (root, b.also_in_room) {
                let copy = Reply { event_id: root, enforce_thread: EnforceThread::Unthreaded, add_mentions: AddMentions::No };
                let copy = room.make_reply_event(content, copy).await.map_err(reply_failed)?;
                t.send(copy.into()).await.map_err(send)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn body(v: Value) -> SendBody {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn formatted_text_with_mentions() {
        let b = body(json!({
            "body": "Hi Bob *now*",
            "formatted": "Hi <a href=\"https://matrix.to/#/@bob:example.com\">Bob</a> <strong>now</strong>",
            "mentions": ["@bob:example.com"],
        }));
        let v = serde_json::to_value(content(&b).unwrap()).unwrap();
        assert_eq!(v["msgtype"], "m.text");
        assert_eq!(v["body"], "Hi Bob *now*");
        assert_eq!(v["format"], "org.matrix.custom.html");
        assert!(v["formatted_body"].as_str().unwrap().contains("<strong>now</strong>"));
        assert_eq!(v["m.mentions"]["user_ids"], json!(["@bob:example.com"]));
    }

    #[test]
    fn plain_and_markdown() {
        let v = serde_json::to_value(content(&body(json!({ "body": "*as typed*", "plain": true }))).unwrap()).unwrap();
        assert_eq!(v["body"], "*as typed*");
        assert!(v.get("formatted_body").is_none());
        assert_eq!(v["m.mentions"], json!({}));
        // Older web apps: Markdown, no m.mentions.
        let v = serde_json::to_value(content(&body(json!({ "body": "**bold**" }))).unwrap()).unwrap();
        assert_eq!(v["formatted_body"], "<strong>bold</strong>");
        assert!(v.get("m.mentions").is_none());
    }

    #[test]
    fn refuses_bad_input() {
        assert!(content(&body(json!({ "body": "x", "mentions": ["not a user"] }))).is_err());
        assert!(content(&body(json!({ "body": "x".repeat(MAX_BODY + 1) }))).is_err());
        assert!(reply_for(Some("nope"), None).is_err());
    }

    #[test]
    fn replies_and_threads() {
        assert!(reply_for(None, None).unwrap().is_none());
        let r = reply_for(Some("$a:example.com"), None).unwrap().unwrap();
        assert_eq!(r.event_id.as_str(), "$a:example.com");
        assert!(matches!(r.enforce_thread, EnforceThread::MaybeThreaded));
        // In a thread: after its latest message, else the root.
        let r = reply_for(Some("$latest:example.com"), Some("$root:example.com")).unwrap().unwrap();
        assert_eq!(r.event_id.as_str(), "$latest:example.com");
        assert!(matches!(r.enforce_thread, EnforceThread::Threaded(ReplyWithinThread::No)));
        let r = reply_for(None, Some("$root:example.com")).unwrap().unwrap();
        assert_eq!(r.event_id.as_str(), "$root:example.com");
    }
}
