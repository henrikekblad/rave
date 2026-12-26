//! A room's timeline as the chat routes and the agents' tools show it:
//! rendered from the SDK's timeline ([`render_page`]), filtered by what the
//! user may see ([`visible_only`]), with kept copies of deleted messages
//! ([`show_kept`]), answers, threads and reactions.

use std::collections::HashMap;

use matrix_sdk::event_cache::PaginationStatus;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::Room;
use matrix_sdk_ui::timeline::{EventTimelineItem, MsgLikeKind, TimelineDetails, TimelineItemContent};
use serde_json::{json, Value};

use crate::ChatError;
use crate::media::media_info;
use crate::rooms::{avatar_path, cap, message_shown, valid_mxc, Shown, MAX_BODY, MEDIA_TYPES};
use crate::special;
use crate::{Account, UserClient};

/// People named per reaction in the timeline (the count covers all).
const MAX_REACTORS: usize = 30;

/// Events per back-pagination request.
const PAGE_EVENTS: u16 = 50;
/// Longest wait for the timeline to show what a pagination brought.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(500);
/// Back-pagination requests per timeline call at most (a room of
/// reactions and state events does not keep it busy).
const MAX_PAGES: usize = 20;

/// Whether a timeline item is listed (the timeline route skips the rest).
fn listed(content: &TimelineItemContent) -> bool {
    matches!(content, TimelineItemContent::MsgLike(_) | TimelineItemContent::CallInvite | TimelineItemContent::RtcNotification { .. })
}

/// The room's timeline rendered: at least `want` messages, or the room's
/// start (older ones are paginated from the homeserver), filtered by what
/// the user may see ([`visible_only`]).
pub async fn render_page(user: &str, c: &UserClient, room: &Room, want: usize) -> Result<crate::pages::Page, ChatError> {
    let id = room.room_id().to_string();
    if let Err(error) = crate::timing::phase("history", crate::history::refresh(user, room, c.account.as_str(), None)).await {
        tracing::warn!(%error, "Chat: could not refresh timeline visibility");
    }
    let t = c.timeline(room.room_id()).await.map_err(ChatError::InternalError)?;
    let mut hit_start = match t.live_back_pagination_status().await {
        Some((PaginationStatus::Idle { hit_timeline_start }, _)) => hit_timeline_start,
        _ => false,
    };
    // A pagination can come back with nothing new (the SDK first shows what
    // it held back, or the server sent only state): go on until there are
    // enough messages, the start or the page limit.
    let listed_count = |items: &matrix_sdk_ui::eyeball_im::Vector<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>>| {
        items.iter().filter(|i| i.as_event().is_some_and(|e| listed(e.content()))).count()
    };
    for _ in 0..MAX_PAGES {
        if hit_start {
            break;
        }
        let before = t.items().await;
        if listed_count(&before) >= want {
            break;
        }
        hit_start = crate::timing::homeserver("messages", t.paginate_backwards(PAGE_EVENTS)).await.map_err(|e| ChatError::InternalError(e.to_string()))?;
        // The timeline takes the new events in a moment after the
        // pagination returns: wait for them (briefly), or the next round
        // would count too few and page further than asked.
        let settle = std::time::Instant::now() + SETTLE;
        crate::timing::phase("settle", async {
            while t.items().await.len() == before.len() && std::time::Instant::now() < settle {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
    }
    if hit_start {
        // The last page, too.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // Answered messages not loaded yet: fetch a few (briefly) for the quotes.
    let missing = missing_replies(&t.items().await);
    if !missing.is_empty() {
        let fetch = missing.iter().take(10).map(|e| t.fetch_details_for_event(e));
        let _ = crate::timing::homeserver("event", tokio::time::timeout(std::time::Duration::from_secs(2), futures::future::join_all(fetch))).await;
    }
    let (mut messages, mut utd) = (Vec::new(), 0usize);
    let other = |kind: &'static str| Shown { kind, ..Default::default() };
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut avatars: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    // A room bridged to a network: its notices may say what they are only in their text.
    let bridged = c.meta.network(room).await.is_some_and(|n| n != "matrix");
    let bot = if bridged { c.meta.bridge_bot(room).await } else { None };
    let render = std::time::Instant::now();
    for item in t.items().await {
        let Some(ev) = item.as_event() else { continue };
        let original: serde_json::Value = ev.original_json().and_then(|r| r.deserialize_as().ok()).unwrap_or_default();
        let latest: serde_json::Value = ev.latest_json().and_then(|r| r.deserialize_as().ok()).unwrap_or_default();
        // The UTD reason goes into `kind` (`utd:…`).
        let mut utd_kind = None;
        // A file's details (crate::media::media_info), else null.
        let mut media = serde_json::Value::Null;
        let shown = match ev.content() {
            TimelineItemContent::MsgLike(m) => match &m.kind {
                MsgLikeKind::Message(msg) => {
                    let mut content = serde_json::to_value(msg.msgtype()).unwrap_or_default();
                    // Bridges mark calls, profiles and the like outside the
                    // message type, which the SDK's content does not keep:
                    // from the event (its latest edit's, once edited).
                    special::add_raw_fields(&mut content, &special::marker_content(&original, &latest));
                    c.meta.vet_content(ev.sender().as_str(), &mut content);
                    if let Some(t) = content["msgtype"].as_str().filter(|t| MEDIA_TYPES.contains(t)) {
                        media = media_info(t, &content).unwrap_or_default();
                    }
                    message_shown(&content).unwrap_or_else(|| other("other"))
                }
                MsgLikeKind::Sticker(st) => {
                    media = serde_json::to_value(st.content()).ok().and_then(|c| media_info("m.sticker", &c)).unwrap_or_default();
                    Shown { kind: "sticker", body: Some(cap(&st.content().body, MAX_BODY)), ..Default::default() }
                }
                MsgLikeKind::Poll(p) => {
                    Shown { kind: "poll", body: p.fallback_text().map(|t| cap(&t, MAX_BODY)), poll: special::poll(&original["content"]), ..Default::default() }
                }
                MsgLikeKind::Redacted => other("redacted"),
                MsgLikeKind::UnableToDecrypt(e) => {
                    utd += 1;
                    utd_kind = Some(format!("utd:{e:?}"));
                    other("utd")
                }
                _ => other("other"),
            },
            TimelineItemContent::CallInvite | TimelineItemContent::RtcNotification { .. } => other("call"),
            _ => continue,
        };
        let sender = ev.sender().as_str();
        let shown = if bridged { special::bridged_notice(shown, c.meta.bridge_voice(bot.as_deref(), sender)) } else { shown };
        let kind = utd_kind.unwrap_or_else(|| shown.kind.to_string());
        c.meta.learn_own(sender).await;
        let sender_name = match (names.get(sender), ev.sender_profile()) {
            (Some(n), _) => n.clone(),
            // The user: their name on the room's network (RoomMeta::sender_name).
            (None, _) if ev.is_own() => c.meta.sender_name(room, sender).await,
            (None, TimelineDetails::Ready(p)) if p.display_name.is_some() => c.meta.contact_name(p.display_name.clone().unwrap_or_default(), Some(sender)).await,
            (None, _) => c.meta.sender_name(room, sender).await,
        };
        names.insert(sender.to_string(), sender_name.clone());
        let sender_avatar = match (avatars.get(sender), ev.sender_profile()) {
            (Some(a), _) => a.clone(),
            (None, _) if ev.is_own() => c.meta.sender_avatar(room, sender).await,
            (None, TimelineDetails::Ready(p)) if p.avatar_url.is_some() => p.avatar_url.as_ref().and_then(|u| c.meta.avatar_url(u.as_str())),
            (None, _) => c.meta.sender_avatar(room, sender).await,
        };
        avatars.insert(sender.to_string(), sender_avatar.clone());
        // A bot's or webhook's own name and picture for this message (Slack).
        let (sender_name, sender_avatar) = match &shown.profile {
            Some(p) => (p.name.clone().unwrap_or(sender_name), p.avatar.as_deref().and_then(|u| c.meta.avatar_url(u)).or(sender_avatar)),
            None => (sender_name, sender_avatar),
        };
        // A person linked to a contact keeps the contact's name, also over
        // a message's own (contact_name above gave it already otherwise).
        let sender_name = match &shown.profile {
            Some(_) => c.meta.linked_name(sender).await.unwrap_or(sender_name),
            None => sender_name,
        };
        let (in_reply_to, thread_root, thread_replies) = relations_json(c, room, ev).await;
        // The bridge's link previews, from the event as sent or its latest
        // edit (Slack adds unfurls by editing); their pictures are asked
        // for by that event's ID.
        let link_previews = crate::media::link_previews(crate::media::previews_content(&latest["content"]));
        let previews_event = latest["event_id"].as_str().filter(|_| !link_previews.is_empty()).map(str::to_string);
        let reactions = reactions_json(c, room, ev, &mut names).await;
        messages.push(json!({
            "event_id": ev.event_id().map(|e| e.to_string()),
            "sender": sender,
            "sender_name": sender_name,
            "sender_avatar": sender_avatar,
            "own": ev.is_own() || c.meta.is_own(sender),
            "ts": u64::from(ev.timestamp().0),
            "body": shown.body,
            "formatted": shown.formatted,
            "msgtype": shown.msgtype,
            "filename": shown.filename,
            "kind": kind,
            "call_type": shown.call_type,
            "call_missed": shown.call_missed,
            "system": shown.system,
            "profile_id": shown.profile.as_ref().map(|p| p.id.as_str()),
            "forwarded": shown.forwarded,
            "disappearing": shown.disappearing,
            "poll": shown.poll,
            "contact": shown.contact,
            "media": media,
            "in_reply_to": in_reply_to,
            "thread_root": thread_root,
            "thread_replies": thread_replies,
            "link_previews": link_previews,
            "previews_event": previews_event,
            "reactions": reactions,
            "edited": edited(ev) && !shown.hide_edited && !special::hide_edited(&latest),
            "editable": ev.is_editable(),
            "redactable": redactable(ev),
        }));
    }
    crate::timing::record("render", render.elapsed());
    let mut page = crate::pages::Page { messages, utd, prev_available: !hit_start, as_of: 0 };
    visible_only(user, c, &id, &mut page).await?;
    crate::timing::phase("delivery", c.meta.add_delivery(room, bridged, &mut page.messages)).await;
    crate::timing::phase("db", show_kept(user, c.account, &mut page.messages)).await;
    Ok(page)
}

/// Keep what the user may see of a page, fresh or cached: not removed
/// messages, nothing from before a removal of the room's history (#82),
/// no answers to or threads of hidden messages.
pub async fn visible_only(user: &str, c: &UserClient, id: &str, page: &mut crate::pages::Page) -> Result<(), ChatError> {
    let hidden = crate::timing::phase("db", crate::index::removed_or_empty(user, &c.client)).await;
    let candidates = page.messages.iter().flat_map(|message| [
        message["event_id"].as_str(),
        message["in_reply_to"]["event_id"].as_str(),
        message["thread_root"].as_str(),
    ]).flatten().map(str::to_owned).collect();
    let histories = crate::timing::phase("history", crate::history::for_events(user, &c.client, candidates)).await.map_err(ChatError::InternalError)?;
    filter_visible(page, id, histories.get(id), &hidden);
    Ok(())
}

/// [`visible_only`] with what the database said: the room's visibility
/// after a removal of its history (if any) and the removed messages.
pub fn filter_visible(page: &mut crate::pages::Page, id: &str, history: Option<&crate::history::Visibility>, hidden: &crate::index::Removed) {
    let messages = &mut page.messages;
    if let Some(history) = history {
        let before = messages.len();
        messages.retain(|m| crate::history::visible(Some(history), m["event_id"].as_str()));
        if messages.len() < before { page.prev_available = false; }
        for m in messages.iter_mut() {
            if m["in_reply_to"]["event_id"].as_str().is_some_and(|event| !history.events.contains(event) || hidden.contains(&(id.to_string(), event.into()))) {
                m["in_reply_to"] = serde_json::Value::Null;
            }
            if m["thread_root"].as_str().is_some_and(|event| !history.events.contains(event) || hidden.contains(&(id.to_string(), event.into()))) {
                m["thread_root"] = serde_json::Value::Null;
            }
        }
        page.utd = messages.iter().filter(|m| m["kind"].as_str().is_some_and(|s| s.starts_with("utd"))).count();
    }
    messages.retain_mut(|m| {
        let removed = |field: &str| m[field].as_str().is_some_and(|event| hidden.contains(&(id.to_string(), event.into())));
        if removed("event_id") {
            return false;
        }
        // Replies remain readable even when the root was removed.
        if removed("thread_root") {
            m["thread_root"] = serde_json::Value::Null;
        }
        true
    });
}

/// Deleted messages the user kept (Settings → Chat → "Keep messages others
/// delete"; `db::chat_kept`) shown as they were, marked `deleted: {kind,
/// at}` (`deleted` or `disappeared`, ms) and no longer editable.
pub async fn show_kept(user: &str, account: Account, messages: &mut [serde_json::Value]) {
    let ids: Vec<String> =
        messages.iter().filter(|m| m["kind"] == "redacted").filter_map(|m| m["event_id"].as_str().map(str::to_string)).collect();
    if ids.is_empty() {
        return;
    }
    let kept = crate::index::kept_for(user, account, ids).await;
    for m in messages.iter_mut() {
        let Some(k) = m["event_id"].as_str().and_then(|id| kept.get(id)) else { continue };
        apply_kept(m, k);
    }
}

/// A redacted message from the timeline, shown as its kept copy.
pub fn apply_kept(m: &mut serde_json::Value, k: &rave_db::chat_kept::Kept) {
    let content: serde_json::Value = k.media.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_else(|| {
        json!({ "msgtype": if k.msgtype.is_empty() { "m.text" } else { k.msgtype.as_str() }, "body": k.body, "filename": k.filename })
    });
    let shown = message_shown(&content).unwrap_or(Shown { kind: "text", body: Some(cap(&k.body, MAX_BODY)), ..Default::default() });
    let media = content["msgtype"].as_str().filter(|t| MEDIA_TYPES.contains(t)).and_then(|t| media_info(t, &content)).unwrap_or_default();
    // A file's caption is in the index's copy when the file's content has none.
    let body = shown.body.clone().or_else(|| (!k.body.is_empty()).then(|| cap(&k.body, MAX_BODY)));
    if let Some(o) = m.as_object_mut() {
        o.insert("kind".into(), json!(shown.kind));
        o.insert("body".into(), json!(body));
        o.insert("formatted".into(), serde_json::Value::Null);
        o.insert("msgtype".into(), json!(shown.msgtype));
        o.insert("filename".into(), json!(shown.filename));
        o.insert("media".into(), media);
        o.insert("deleted".into(), json!({ "kind": k.kind, "at": k.deleted_at * 1000 }));
        o.insert("editable".into(), json!(false));
        o.insert("redactable".into(), json!(false));
        o.insert("edited".into(), json!(false));
    }
}

/// Longest reply preview, in bytes.
const MAX_PREVIEW: usize = 300;

/// How an answered (or thread) message shows in a quote: its kind and text.
pub fn embedded_shown(content: &TimelineItemContent) -> Shown {
    let other = |kind: &'static str| Shown { kind, ..Default::default() };
    let mut shown = match content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(msg) => {
                let content = serde_json::to_value(msg.msgtype()).unwrap_or_default();
                message_shown(&content).unwrap_or_else(|| other("other"))
            }
            MsgLikeKind::Sticker(_) => other("sticker"),
            MsgLikeKind::Poll(p) => Shown { kind: "poll", body: p.fallback_text(), ..Default::default() },
            MsgLikeKind::Redacted => other("redacted"),
            MsgLikeKind::UnableToDecrypt(_) => other("utd"),
            _ => other("other"),
        },
        _ => other("other"),
    };
    shown.body = shown.body.map(|b| cap(&b, MAX_PREVIEW));
    shown.formatted = None;
    shown
}

/// Whether a thread message's `m.in_reply_to` is only the fallback for
/// clients without threads (not an answer the sender chose).
fn falling_back(ev: &EventTimelineItem) -> bool {
    ev.original_json()
        .and_then(|r| r.get_field::<Value>("content").ok().flatten())
        .is_some_and(|c| c["m.relates_to"]["is_falling_back"] == true)
}

/// A message's `in_reply_to`, `thread_root` and `thread_replies` for the
/// timeline: the answered message as `{event_id, sender, sender_name, kind,
/// body, msgtype, filename}` (sender and text null while not loaded); none
/// for a thread's fallback.
pub async fn relations_json(c: &UserClient, room: &Room, ev: &EventTimelineItem) -> (Value, Value, Value) {
    let TimelineItemContent::MsgLike(m) = ev.content() else { return (Value::Null, Value::Null, Value::Null) };
    let reply = match &m.in_reply_to {
        None => Value::Null,
        Some(_) if m.thread_root.is_some() && falling_back(ev) => Value::Null,
        Some(r) => match &r.event {
            TimelineDetails::Ready(e) => {
                let shown = embedded_shown(&e.content);
                let sender = e.sender.as_str();
                let name = match &e.sender_profile {
                    TimelineDetails::Ready(p) if p.display_name.is_some() => c.meta.contact_name(p.display_name.clone().unwrap_or_default(), Some(sender)).await,
                    _ => c.meta.sender_name(room, sender).await,
                };
                json!({
                    "event_id": r.event_id.as_str(),
                    "sender": sender,
                    "sender_name": name,
                    "own": c.meta.is_own(sender),
                    "kind": shown.kind,
                    "body": shown.body,
                    "msgtype": shown.msgtype,
                    "filename": shown.filename,
                })
            }
            _ => json!({ "event_id": r.event_id.as_str(), "sender": null, "sender_name": null, "kind": null, "body": null }),
        },
    };
    let root = m.thread_root.as_ref().map_or(Value::Null, |r| json!(r.as_str()));
    let replies = m.thread_summary.as_ref().map_or(Value::Null, |s| json!(s.num_replies));
    (reply, root, replies)
}

/// Answered messages the timeline has not loaded yet (at most a few, in the
/// background of a timeline request): fetched so the quotes can show them.
pub fn missing_replies<'a>(items: impl IntoIterator<Item = &'a std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>>) -> Vec<OwnedEventId> {
    let mut out = Vec::new();
    for i in items {
        let Some(ev) = i.as_event() else { continue };
        let TimelineItemContent::MsgLike(m) = ev.content() else { continue };
        if let Some(r) = &m.in_reply_to
            && matches!(r.event, TimelineDetails::Unavailable | TimelineDetails::Error(_))
            && !out.contains(&r.event_id)
        {
            out.push(r.event_id.clone());
        }
    }
    out
}

/// The message's reactions, grouped by key in the order they came:
/// `[{key, count, own, senders: [{user_id, name, own}], image, shortcode}]`
/// (`image`: a custom emoji's picture, a path under `/api`; `shortcode` its
/// `:name:` when known; else null).
pub async fn reactions_json(c: &UserClient, room: &Room, ev: &EventTimelineItem, names: &mut HashMap<String, String>) -> Value {
    let me = c.client.user_id().map(|u| u.to_string());
    let mut out = Vec::new();
    for (key, by) in ev.reactions().iter() {
        if by.is_empty() {
            continue;
        }
        let mut senders = Vec::new();
        for sender in by.keys().take(MAX_REACTORS) {
            let id = sender.as_str();
            let name = match names.get(id) {
                Some(n) => n.clone(),
                None => {
                    let n = c.meta.sender_name(room, id).await;
                    names.insert(id.to_string(), n.clone());
                    n
                }
            };
            senders.push(json!({ "user_id": id, "name": name, "own": me.as_deref() == Some(id) }));
        }
        let custom = key.starts_with("mxc://") && valid_mxc(key);
        out.push(json!({
            "key": key,
            "count": by.len(),
            "own": me.as_deref().is_some_and(|m| by.keys().any(|s| s.as_str() == m)),
            "senders": senders,
            "image": if custom { avatar_path(c.meta.account(), key) } else { None },
            "shortcode": if custom { c.meta.shortcode(key) } else { None },
        }));
    }
    Value::Array(out)
}

/// Whether the message's text was corrected (`m.replace`).
pub fn edited(ev: &EventTimelineItem) -> bool {
    matches!(ev.content(), TimelineItemContent::MsgLike(m) if matches!(&m.kind, MsgLikeKind::Message(msg) if msg.is_edited()))
}

/// Whether the user can delete the message: their own, not deleted yet.
pub fn redactable(ev: &EventTimelineItem) -> bool {
    ev.is_own() && !matches!(ev.content(), TimelineItemContent::MsgLike(m) if matches!(m.kind, MsgLikeKind::Redacted))
}
