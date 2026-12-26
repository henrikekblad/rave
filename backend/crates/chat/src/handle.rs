//! Rooms and clients for the server's code that is not chat's own (the
//! shared task boards, which live with the tasks): [`RoomHandle`] and
//! [`ClientHandle`] take and give Rave's own types (IDs as strings, events
//! and contents as JSON), and the SDK stays here.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::event_handler::RawEvent;
use matrix_sdk::room::{IncludeRelations, MessagesOptions, RelationsOptions};
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::api::client::room::create_room;
use matrix_sdk::ruma::api::client::state::{get_state_event_for_key, get_state_events};
use matrix_sdk::ruma::api::error::{ErrorKind, RetryAfter};
use matrix_sdk::ruma::api::Direction;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::power_levels::UserPowerLevel;
use matrix_sdk::ruma::events::{AnySyncTimelineEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId, OwnedUserId, UInt};
use matrix_sdk::{Client, Room, RoomMemberships, RoomState};
use matrix_sdk_ui::sync_service::SyncService;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::is_board;

/// The user's membership of a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Joined,
    Invited,
    Left,
    Banned,
    Knocked,
}

impl From<RoomState> for Membership {
    fn from(s: RoomState) -> Self {
        match s {
            RoomState::Joined => Membership::Joined,
            RoomState::Invited => Membership::Invited,
            RoomState::Left => Membership::Left,
            RoomState::Banned => Membership::Banned,
            RoomState::Knocked => Membership::Knocked,
        }
    }
}

/// An event or request the homeserver did not take: its text (the SDK's
/// error, for the log) and, for a send, when to try again (`None`: refused
/// for good).
#[derive(Debug, Clone)]
pub struct HsError {
    pub text: String,
    pub retry_at: Option<i64>,
    /// The homeserver called the request's parameters or token bad.
    pub bad_request: bool,
}

impl std::fmt::Display for HsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// How long to wait after a send failed, when Rave tries again (§10: rate
/// limits and network trouble; a refusal is for good).
const RETRY: Duration = Duration::from_secs(30);

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl HsError {
    fn of(e: &matrix_sdk::Error) -> Self {
        let now = now_ms();
        let kind = e.client_api_error_kind();
        let retry_at = match kind {
            Some(ErrorKind::LimitExceeded(d)) => {
                let wait = match &d.retry_after {
                    Some(RetryAfter::Delay(d)) => *d,
                    Some(RetryAfter::DateTime(t)) => t.duration_since(std::time::SystemTime::now()).unwrap_or_default(),
                    None => Duration::from_secs(5),
                };
                Some(now + wait.min(Duration::from_secs(600)).as_millis() as i64)
            }
            Some(ErrorKind::Forbidden | ErrorKind::TooLarge | ErrorKind::BadJson | ErrorKind::InvalidParam | ErrorKind::NotJson | ErrorKind::BadState) => None,
            _ => Some(now + RETRY.as_millis() as i64),
        };
        let bad_request = matches!(kind, Some(ErrorKind::InvalidParam | ErrorKind::BadJson | ErrorKind::NotFound | ErrorKind::Unrecognized));
        HsError { text: e.to_string(), retry_at, bad_request }
    }
}

impl From<matrix_sdk::Error> for HsError {
    fn from(e: matrix_sdk::Error) -> Self {
        HsError::of(&e)
    }
}

impl From<matrix_sdk::HttpError> for HsError {
    fn from(e: matrix_sdk::HttpError) -> Self {
        HsError::of(&matrix_sdk::Error::from(e))
    }
}

/// A user's power level as a number (a room creator in room version 12:
/// `i64::MAX`).
fn level(u: UserPowerLevel) -> i64 {
    match u {
        UserPowerLevel::Int(i) => i.into(),
        _ => i64::MAX,
    }
}

/// A room's power levels.
#[derive(Debug, Clone, Default)]
pub struct Power {
    /// The user's own level.
    pub me: i64,
    pub state_default: i64,
    /// Levels named per event type.
    pub events: HashMap<String, i64>,
    pub invite: i64,
    pub kick: i64,
    pub users_default: i64,
}

impl Power {
    /// The level an event type needs.
    pub fn event(&self, event_type: &str) -> i64 {
        self.events.get(event_type).copied().unwrap_or(self.state_default)
    }
}

/// A member of a room.
#[derive(Debug, Clone)]
pub struct Member {
    pub user_id: String,
    pub name: Option<String>,
    /// `join`, `invite`, ...
    pub membership: String,
    /// Their power level (`i64::MAX`: a room creator in room version 12).
    pub level: i64,
}

/// One of the user's rooms.
#[derive(Clone)]
pub struct RoomHandle(pub(crate) Room);

impl RoomHandle {
    pub fn id(&self) -> String {
        self.0.room_id().to_string()
    }

    pub fn name(&self) -> Option<String> {
        self.0.name()
    }

    pub fn membership(&self) -> Membership {
        self.0.state().into()
    }

    pub fn is_board(&self) -> bool {
        is_board(&self.0)
    }

    /// Who made the room (`m.room.create`).
    pub fn creators(&self) -> Vec<String> {
        self.0.creators().unwrap_or_default().iter().map(|c| c.to_string()).collect()
    }

    pub fn own_user_id(&self) -> String {
        self.0.own_user_id().to_string()
    }

    pub fn joined_members_count(&self) -> u64 {
        self.0.joined_members_count()
    }

    /// A member's display name as the client has it (no request).
    pub async fn member_name(&self, who: &str) -> Option<String> {
        let u = OwnedUserId::try_from(who).ok()?;
        self.0.get_member_no_sync(&u).await.ok().flatten().and_then(|m| m.display_name().map(str::to_string))
    }

    /// A member's power level (0 when it cannot be read).
    pub async fn member_level(&self, who: &str) -> i64 {
        let (Ok(pl), Ok(uid)) = (self.0.power_levels().await, OwnedUserId::try_from(who)) else { return 0 };
        level(pl.for_user(&uid))
    }

    /// The room's power levels (`None` when they cannot be read).
    pub async fn power(&self) -> Option<Power> {
        let pl = self.0.power_levels().await.ok()?;
        Some(Power {
            me: level(pl.for_user(self.0.own_user_id())),
            state_default: pl.state_default.into(),
            events: pl.events.iter().map(|(t, l)| (t.to_string(), i64::from(*l))).collect(),
            invite: pl.invite.into(),
            kick: pl.kick.into(),
            users_default: pl.users_default.into(),
        })
    }

    /// The members with these memberships as the server has them now (the
    /// client's list can miss a leave that the sliding sync did not bring).
    pub async fn members_now(&self, joined: bool, invited: bool) -> Result<Vec<Member>, HsError> {
        self.0.mark_members_missing();
        let mut which = RoomMemberships::empty();
        if joined {
            which |= RoomMemberships::JOIN;
        }
        if invited {
            which |= RoomMemberships::INVITE;
        }
        let members = self.0.members(which).await?;
        Ok(members
            .iter()
            .map(|m| Member {
                user_id: m.user_id().to_string(),
                name: m.display_name().map(str::to_string),
                membership: m.membership().as_str().to_string(),
                level: level(m.power_level()),
            })
            .collect())
    }

    /// Who invited the user: their Matrix ID and display name.
    pub async fn inviter(&self) -> (Option<String>, Option<String>) {
        let details = self.0.invite_details().await.ok();
        let inviter = details.as_ref().and_then(|d| d.inviter.as_ref());
        (inviter.map(|m| m.user_id().to_string()), inviter.and_then(|m| m.display_name().map(str::to_string)))
    }

    pub async fn join(&self) -> Result<(), HsError> {
        Ok(self.0.join().await?)
    }

    pub async fn leave(&self) -> Result<(), HsError> {
        Ok(self.0.leave().await?)
    }

    pub async fn invite(&self, who: &str) -> Result<(), HsError> {
        let u = OwnedUserId::try_from(who).map_err(|e| HsError { text: e.to_string(), retry_at: None, bad_request: true })?;
        Ok(self.0.invite_user_by_id(&u).await?)
    }

    pub async fn kick(&self, who: &str, reason: Option<&str>) -> Result<(), HsError> {
        let u = OwnedUserId::try_from(who).map_err(|e| HsError { text: e.to_string(), retry_at: None, bad_request: true })?;
        Ok(self.0.kick_user(&u, reason).await?)
    }

    /// Send a state event; its event ID.
    pub async fn send_state(&self, event_type: &str, state_key: &str, content: Value) -> Result<String, HsError> {
        Ok(self.0.send_state_event_raw(event_type, state_key, content).await?.event_id.to_string())
    }

    /// Send an `m.room.message` (encrypted in an encrypted room); its event ID.
    pub async fn send_message(&self, content: Value) -> Result<String, HsError> {
        Ok(self.0.send_raw("m.room.message", content).await?.response.event_id.to_string())
    }

    pub async fn set_name(&self, name: String) -> Result<(), HsError> {
        self.0.set_name(name).await?;
        Ok(())
    }

    /// An event (decrypted) as JSON.
    pub async fn event(&self, id: &str) -> Result<Value, HsError> {
        let eid = event_id(id)?;
        let ev = self.0.event(&eid, None).await?;
        serde_json::from_str(ev.raw().json().get()).map_err(|e| HsError { text: e.to_string(), retry_at: None, bad_request: false })
    }

    /// An event from the client's cache, else from the homeserver, as JSON.
    pub async fn load_or_fetch(&self, id: &str) -> Result<Value, HsError> {
        let eid = event_id(id)?;
        let ev = self.0.load_or_fetch_event(&eid, None).await?;
        serde_json::from_str(ev.raw().json().get()).map_err(|e| HsError { text: e.to_string(), retry_at: None, bad_request: false })
    }

    /// One page of a thread's events (`m.thread` relations of `root`,
    /// newest first) from `from`, and the next page's token.
    pub async fn thread_page(&self, root: &str, from: Option<String>, limit: u32) -> Result<(Vec<Value>, Option<String>), HsError> {
        let root = event_id(root)?;
        let opts = RelationsOptions {
            from,
            dir: Direction::Backward,
            limit: Some(UInt::from(limit)),
            include_relations: IncludeRelations::RelationsOfType(RelationType::Thread),
            recurse: false,
        };
        let page = self.0.relations(root, opts).await?;
        let events = page.chunk.iter().filter_map(|ev| serde_json::from_str::<Value>(ev.raw().json().get()).ok()).collect();
        Ok((events, page.next_batch_token))
    }

    /// One page of the room's events of `types`, backwards from `from`, and
    /// the page's end token.
    pub async fn messages_back(&self, from: Option<String>, limit: u64, types: Vec<String>) -> Result<(Vec<Value>, Option<String>), HsError> {
        let mut filter = RoomEventFilter::default();
        filter.types = Some(types);
        let mut opts = MessagesOptions::backward();
        opts.from = from;
        opts.limit = UInt::try_from(limit).unwrap_or(UInt::from(50u32));
        opts.filter = filter;
        let page = self.0.messages(opts).await?;
        let events = page.chunk.iter().filter_map(|ev| serde_json::from_str::<Value>(ev.raw().json().get()).ok()).collect();
        Ok((events, page.end))
    }

    /// A message's content as a thread reply to `root` (not in the room's
    /// main timeline), from the chat composer's body.
    pub async fn thread_reply(&self, root: &str, body: crate::chat::send::SendBody) -> Result<Value, crate::ChatError> {
        use matrix_sdk::room::reply::{EnforceThread, Reply};
        use matrix_sdk::ruma::events::room::message::{AddMentions, ReplyWithinThread};
        let content = crate::chat::send::content(&body)?;
        let root = OwnedEventId::try_from(root).map_err(|_| crate::ChatError::BadRequest("bad event id".to_string()))?;
        let reply = Reply { event_id: root, enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No), add_mentions: AddMentions::No };
        let full = self.0.make_reply_event(content, reply).await.map_err(|e| {
            tracing::debug!(error = %e, "Boards: comment thread root");
            crate::ChatError::NotFound("The card's comment thread was not found".to_string())
        })?;
        serde_json::to_value(&full).map_err(|e| crate::ChatError::InternalError(e.to_string()))
    }
}

/// A Matrix user ID (as given) and its server name; `None` when `s` is not one.
pub fn user_id_parts(s: &str) -> Option<(String, String)> {
    let u = matrix_sdk::ruma::UserId::parse(s).ok()?;
    Some((u.to_string(), u.server_name().to_string()))
}

/// Whether `id` is a room ID.
pub fn valid_room_id(id: &str) -> bool {
    OwnedRoomId::try_from(id).is_ok()
}

/// Whether `id` is an event ID.
pub fn valid_event_id(id: &str) -> bool {
    OwnedEventId::try_from(id).is_ok()
}

fn event_id(id: &str) -> Result<OwnedEventId, HsError> {
    OwnedEventId::try_from(id).map_err(|_| HsError { text: "bad event id".to_string(), retry_at: None, bad_request: true })
}

/// One of the user's clients.
#[derive(Clone)]
pub struct ClientHandle {
    pub(crate) client: Client,
    pub(crate) sync: Option<Arc<SyncService>>,
}

impl ClientHandle {
    /// The account's Matrix ID.
    pub fn user_id(&self) -> Option<String> {
        self.client.user_id().map(|u| u.to_string())
    }

    /// The account's homeserver name.
    pub fn server_name(&self) -> Option<String> {
        self.client.user_id().map(|u| u.server_name().to_string())
    }

    /// A room the client knows.
    pub fn room(&self, id: &str) -> Option<RoomHandle> {
        let rid = OwnedRoomId::try_from(id).ok()?;
        self.client.get_room(&rid).map(RoomHandle)
    }

    /// The board rooms the user has joined.
    pub fn joined_boards(&self) -> Vec<RoomHandle> {
        self.client.joined_rooms().into_iter().filter(is_board).map(RoomHandle).collect()
    }

    /// The board rooms the user is invited to.
    pub fn invited_boards(&self) -> Vec<RoomHandle> {
        self.client.invited_rooms().into_iter().filter(is_board).map(RoomHandle).collect()
    }

    /// These rooms are the sliding sync's room subscriptions (more of their
    /// timeline per sync).
    pub async fn subscribe(&self, ids: &[String]) {
        let Some(sync) = &self.sync else { return };
        let ids: Vec<OwnedRoomId> = ids.iter().filter_map(|i| OwnedRoomId::try_from(i.as_str()).ok()).collect();
        let refs: Vec<&matrix_sdk::ruma::RoomId> = ids.iter().map(|r| r.as_ref()).collect();
        sync.room_list_service().set_room_subscriptions(&refs).await;
    }

    /// One state event's content as the homeserver has it now.
    pub async fn state_event(&self, room: &str, event_type: &str, state_key: &str) -> Result<Value, HsError> {
        let rid = room_id(room)?;
        let req = get_state_event_for_key::v3::Request::new(rid, StateEventType::from(event_type), state_key.to_string());
        let resp = self.client.send(req).await?;
        serde_json::from_str(resp.event_or_content.get()).map_err(|e| HsError { text: e.to_string(), retry_at: None, bad_request: false })
    }

    /// The room's whole state as the homeserver has it now.
    pub async fn state_events(&self, room: &str) -> Result<Vec<Value>, HsError> {
        let rid = room_id(room)?;
        let resp = self.client.send(get_state_events::v3::Request::new(rid)).await?;
        Ok(resp.room_state.iter().filter_map(|r| serde_json::from_str::<Value>(r.json().get()).ok()).collect())
    }

    /// A new private room: its `m.room.create` content (`creation`), initial
    /// state events (each `{type, state_key, content}`), power levels and
    /// the people invited.
    pub async fn create_room(&self, r: NewRoom) -> Result<RoomHandle, HsError> {
        let bad = |e: String| HsError { text: e, retry_at: None, bad_request: true };
        let mut req = create_room::v3::Request::new();
        req.name = Some(r.name);
        req.topic = r.topic;
        req.preset = Some(create_room::v3::RoomPreset::PrivateChat);
        req.invite = r.invite.iter().map(|u| OwnedUserId::try_from(u.as_str()).map_err(|e| bad(e.to_string()))).collect::<Result<_, _>>()?;
        req.creation_content = Some(raw(r.creation).map_err(bad)?);
        req.initial_state = r.initial_state.into_iter().map(|v| raw(v).map_err(bad)).collect::<Result<_, _>>()?;
        req.power_level_content_override = Some(raw(r.power_levels).map_err(bad)?);
        Ok(RoomHandle(self.client.create_room(req).await?))
    }

    /// Every timeline event of the client's board rooms from now on (with
    /// its room), as the homeserver sent it.
    pub fn board_events(&self) -> mpsc::UnboundedReceiver<(RoomHandle, Value)> {
        let (tx, rx) = mpsc::unbounded_channel::<(RoomHandle, Value)>();
        self.client.add_event_handler(move |_ev: AnySyncTimelineEvent, room: Room, raw: RawEvent| {
            let tx = tx.clone();
            async move {
                if !is_board(&room) {
                    return;
                }
                if let Ok(v) = serde_json::from_str::<Value>(raw.get()) {
                    let _ = tx.send((RoomHandle(room), v));
                }
            }
        });
        rx
    }
}

/// A new room ([`ClientHandle::create_room`]).
pub struct NewRoom {
    pub name: String,
    pub topic: Option<String>,
    pub creation: Value,
    pub initial_state: Vec<Value>,
    pub power_levels: Value,
    pub invite: Vec<String>,
}

fn raw<T>(v: Value) -> Result<Raw<T>, String> {
    Raw::from_json_string(v.to_string()).map_err(|e| e.to_string())
}

fn room_id(id: &str) -> Result<OwnedRoomId, HsError> {
    OwnedRoomId::try_from(id).map_err(|_| HsError { text: "bad room id".to_string(), retry_at: None, bad_request: true })
}

impl crate::UserClient {
    /// This client for code outside chat.
    pub fn handle(&self) -> ClientHandle {
        ClientHandle { client: self.client.clone(), sync: Some(self.sync.clone()) }
    }

    /// A sender's name in a room, as chat shows it.
    pub async fn sender_name(&self, room: &RoomHandle, who: &str) -> String {
        self.meta.sender_name(&room.0, who).await
    }

    /// The name a contact the user linked to a room's person gives it.
    pub async fn linked_room_name(&self, room: &RoomHandle) -> Option<String> {
        self.meta.linked_room_name(&room.0).await
    }

    /// How many rooms the chat index reads: joined, not task boards, not
    /// bridge management rooms.
    pub async fn indexed_rooms(&self) -> i64 {
        let mut n = 0;
        for r in self.client.joined_rooms() {
            if !is_board(&r) && self.meta.bridge_room(&r).await.is_none() {
                n += 1;
            }
        }
        n
    }

    /// A room's name as the chat list shows it.
    pub async fn room_name(&self, room: &RoomHandle) -> Option<String> {
        self.meta.room_name(&room.0).await
    }

    /// The network a room is bridged to (`None`: a plain Matrix room).
    pub async fn network(&self, room: &RoomHandle) -> Option<String> {
        self.meta.network(&room.0).await
    }

    /// Send a message as the composer does ([`crate::chat::send::send_message`]).
    pub async fn send(&self, room: &RoomHandle, body: crate::chat::send::SendBody) -> Result<(), crate::ChatError> {
        crate::chat::send::send_message(self, &room.0, body).await
    }

    /// A sender's picture in a room (a path under `/api`), as chat shows it.
    pub async fn sender_avatar(&self, room: &RoomHandle, who: &str) -> Option<String> {
        self.meta.sender_avatar(&room.0, who).await
    }
}

/// The joined room `id` among the user's accounts, with its account's
/// client (as [`crate::chat::joined`]).
pub async fn joined(user: &str, id: &str) -> Result<(Arc<crate::UserClient>, RoomHandle), crate::ChatError> {
    let (c, room) = crate::chat::joined(user, id).await?;
    Ok((c, RoomHandle(room)))
}

impl From<Room> for RoomHandle {
    fn from(r: Room) -> Self {
        RoomHandle(r)
    }
}
