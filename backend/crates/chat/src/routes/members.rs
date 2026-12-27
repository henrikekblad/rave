//! The handlers of the server's `routes::chat_members` (a room's members
//! panel: who is in it and who is invited, inviting people and taking an
//! invite back, #285): it registers them and has their contract.
//!
//! Who may invite, and how, comes from the room: a Matrix room takes a
//! Matrix ID; a portal of one of this server's bridges takes one of the
//! network's people (their ghost) only when the bridge says it adds people
//! to the network's group (`member_actions.invite` in its
//! `com.beeper.room_features`, mautrix bridgev2), and takes an invite back
//! only when it says `revoke_invite`. Anywhere else (a portal of someone
//! else's bridge, a bridge that does not say so, a one-to-one chat) people
//! are added in the network's own app. The room's power levels decide on
//! top of that.

use std::time::Duration;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::{Room, RoomMemberships};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::bridges::login_for;
use crate::chat::joined;
use crate::web::ChatUser;
use crate::{Account, ChatError, UserClient};

use super::compose::fold;
use super::new::{bridge_user, own_server, refused, unreachable_from_main, CHAT_ADDRESS_REMOTE};

/// Joined members per page.
const PAGE: usize = 50;
const MAX_PAGE: usize = 200;
/// Invited people listed at most (all of them, in practice).
const MAX_INVITED: usize = 500;
/// Members of a page without a name or picture in the room whose global
/// profile is asked for one, and how many at once.
const PROFILE_PARALLEL: usize = 8;
/// Longest wait for the bridge's word on which login the room is in.
const LOGIN_WAIT: Duration = Duration::from_secs(4);

const CHAT_INVITE_BAD_ID: &str = "CHAT_INVITE_BAD_ID";
const CHAT_INVITE_OWN: &str = "CHAT_INVITE_OWN";
const CHAT_INVITE_MEMBER: &str = "CHAT_INVITE_MEMBER";
const CHAT_INVITE_FORBIDDEN: &str = "CHAT_INVITE_FORBIDDEN";
const CHAT_INVITE_UNSUPPORTED: &str = "CHAT_INVITE_UNSUPPORTED";
const CHAT_INVITE_GHOST: &str = "CHAT_INVITE_GHOST";
const CHAT_INVITE_NOT_ON_NETWORK: &str = "CHAT_INVITE_NOT_ON_NETWORK";
const CHAT_INVITE_FAILED: &str = "CHAT_INVITE_FAILED";
const CHAT_INVITE_NOT_INVITED: &str = "CHAT_INVITE_NOT_INVITED";

/// What kind of room it is, as far as its members go.
#[derive(Debug, Clone, PartialEq)]
pub enum RoomKind {
    /// A plain Matrix room (no bridge state from anyone).
    Matrix,
    /// A portal of this server's bridge `bridge` (its id), with the room's
    /// features.
    Portal { bridge: String, bot: String, features: Option<Value> },
    /// Bridged by a bridge Rave does not know (another server's, on the
    /// external account) or whose state is not to be trusted.
    OtherBridge,
    /// Not a chat to invite to: a task board, a bridge's management room.
    Special,
}

/// What the members panel offers for inviting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteMode {
    /// By Matrix ID, or a person from the user directory or contacts.
    Matrix,
    /// One of the network's people (through the bridge).
    Network,
    /// The network (or this bridge) does not add people from Matrix: in
    /// its own app.
    NotOnNetwork,
    /// The user's power level is too low.
    NoPower,
    /// Not offered at all.
    None,
}

impl InviteMode {
    pub fn as_str(self) -> &'static str {
        match self {
            InviteMode::Matrix => "matrix",
            InviteMode::Network => "network",
            InviteMode::NotOnNetwork => "not_on_network",
            InviteMode::NoPower => "no_power",
            InviteMode::None => "none",
        }
    }
}

/// Whether the bridge says it does `action` (`invite`, `revoke_invite`,
/// ...) in the room: its `member_actions` level is partial (1) or full (2).
/// Missing (older bridges, one-to-one chats) is not.
pub fn member_action(features: Option<&Value>, action: &str) -> bool {
    features.and_then(|f| f["member_actions"][action].as_i64()).is_some_and(|l| l >= 1)
}

/// How the room takes invites, given whether the power levels let the
/// user invite.
pub fn invite_mode(kind: &RoomKind, can_invite: bool) -> InviteMode {
    let taken = match kind {
        RoomKind::Special => return InviteMode::None,
        RoomKind::OtherBridge => return InviteMode::NotOnNetwork,
        RoomKind::Portal { features, .. } if !member_action(features.as_ref(), "invite") => return InviteMode::NotOnNetwork,
        RoomKind::Portal { .. } => InviteMode::Network,
        RoomKind::Matrix => InviteMode::Matrix,
    };
    if can_invite { taken } else { InviteMode::NoPower }
}

/// Whether an invite can be taken back in the room, given whether the
/// power levels let the user kick that person.
pub fn revoke_allowed(kind: &RoomKind, can_kick: bool) -> bool {
    let taken = match kind {
        RoomKind::Matrix => true,
        RoomKind::Portal { features, .. } => member_action(features.as_ref(), "revoke_invite"),
        RoomKind::OtherBridge | RoomKind::Special => false,
    };
    taken && can_kick
}

/// Whether `user` may be invited to a room of `kind` taking `mode`
/// invites: one of the bridge's people (not its bot) to a portal, not a
/// bridge's to a Matrix room. `None` when they may, else the refusal's code
/// and text.
pub fn invitee_problem(kind: &RoomKind, user: &str, is_bridge_user: bool, ghost_of_room_bridge: bool) -> Option<(&'static str, &'static str)> {
    match kind {
        RoomKind::Portal { bot, .. } if user == bot.as_str() || !ghost_of_room_bridge => {
            Some((CHAT_INVITE_NOT_ON_NETWORK, "Only people on this chat's network can be invited here"))
        }
        RoomKind::Matrix if is_bridge_user => Some((CHAT_INVITE_GHOST, "People on other networks are added in their network's chats")),
        _ => None,
    }
}

/// The room's [`RoomKind`] for `c`'s account.
async fn room_kind(c: &UserClient, room: &Room) -> RoomKind {
    if crate::is_board(room) || c.meta.bridge_room(room).await.is_some() {
        return RoomKind::Special;
    }
    if c.meta.is_bridged(room).await {
        let bridges = crate::global().and_then(|m| m.bridges()).filter(|_| c.account == Account::Main);
        let bot = c.meta.bridge_bot(room).await;
        return match (bridges, bot) {
            (Some(b), Some(bot)) => match b.bridge_of(&bot) {
                Some(cfg) => RoomKind::Portal { bridge: cfg.id.clone(), bot, features: c.meta.features(room).await },
                None => RoomKind::OtherBridge,
            },
            _ => RoomKind::OtherBridge,
        };
    }
    if c.meta.bridge_marked(room).await {
        return RoomKind::OtherBridge;
    }
    RoomKind::Matrix
}

/// Whether `user` is a ghost of the bridge `bridge` (its id).
fn ghost_of(bridge: &str, user: &str) -> bool {
    crate::global().and_then(|m| m.bridges()).and_then(|b| b.bridge_of(user)).is_some_and(|cfg| cfg.id == bridge && cfg.bot_mxid != user)
}

#[derive(Deserialize, Default)]
pub struct RosterQuery {
    /// Only members whose name or Matrix ID part matches (as the mention
    /// picker's, [`fold`]).
    #[serde(default)]
    q: Option<String>,
    /// Where the page of joined members starts.
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

/// One person of the list, before the page's profiles are looked up.
struct Row {
    user_id: OwnedUserId,
    /// From the room (a contact's name when linked), else `None`.
    name: Option<String>,
    avatar: Option<String>,
    invited: bool,
    /// Their membership has no name or picture: their global profile's.
    lacking: bool,
}

/// Global profiles looked up for a page: name and picture (`mxc://`).
type Profiles = std::collections::HashMap<OwnedUserId, Option<(Option<String>, Option<String>)>>;

/// What a page's rows are shown with.
struct Shown<'a> {
    c: &'a UserClient,
    room: &'a Room,
    profiles: &'a Profiles,
    kind: &'a RoomKind,
    power: Option<&'a matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels>,
    me: &'a UserId,
}

impl Shown<'_> {
    /// The rows as the browser gets them: `{user_id, name, avatar, own,
    /// membership, can_revoke}`, named and pictured from the global profile
    /// where the room has neither, else by their Matrix ID's local part.
    async fn rows(&self, rows: Vec<Row>) -> Vec<Value> {
        let mut v: Vec<Value> = Vec::with_capacity(rows.len());
        for r in rows {
            let uid = r.user_id.as_str();
            let profile = self.profiles.get(&r.user_id).cloned().flatten();
            let name = match r.name {
                Some(n) => n,
                None => match profile.as_ref().and_then(|p| p.0.clone()) {
                    Some(n) => self.c.meta.contact_name(n, Some(uid)).await,
                    None => r.user_id.localpart().to_string(),
                },
            };
            let avatar = r.avatar.or_else(|| profile.and_then(|p| p.1).and_then(|u| self.c.meta.avatar_url(&u)));
            let own = self.c.meta.is_own(uid);
            // The user is shown as in the chat's messages: their picture on
            // the room's network when it is bridged, else their membership's.
            let (name, avatar) = if own {
                (self.c.meta.sender_name(self.room, uid).await, self.c.meta.sender_avatar(self.room, uid).await.or(avatar))
            } else {
                (name, avatar)
            };
            let can_kick = self.power.is_some_and(|p| p.user_can_kick_user(self.me, &r.user_id));
            v.push(json!({
                "user_id": uid,
                "name": name,
                "avatar": avatar,
                "own": own,
                "membership": if r.invited { "invite" } else { "join" },
                "can_revoke": r.invited && revoke_allowed(self.kind, can_kick),
            }));
        }
        v
    }
}

/// `GET /api/chat/rooms/{id}/roster` (`?q=&offset=&limit=`): the members
/// panel's list.
pub async fn roster(ChatUser(session): ChatUser, Path(id): Path<String>, Query(rq): Query<RosterQuery>) -> Result<Response, ChatError> {
    use futures::StreamExt;
    let (c, room) = joined(&session.user_hash, &id).await?;
    c.meta.refresh_members(&room);
    let list = crate::timing::homeserver("members", room.members(RoomMemberships::JOIN | RoomMemberships::INVITE))
        .await
        .map_err(|e| ChatError::InternalError(format!("members: {e}")))?;
    let bots = c.meta.bots_of(&room).await;
    let kind = room_kind(&c, &room).await;
    let me = room.own_user_id().to_owned();
    let power = room.power_levels().await.ok();
    let can_invite = power.as_ref().is_some_and(|p| p.user_can_invite(&me));
    let mode = invite_mode(&kind, can_invite);
    let q = fold(rq.q.as_deref().unwrap_or("").trim().trim_start_matches('@'));

    let (mut joined_count, mut invited_count) = (0usize, 0usize);
    let mut rows: Vec<(String, Row)> = Vec::new();
    for m in list.iter() {
        let uid = m.user_id().as_str();
        if bots.iter().any(|b| b == uid) {
            continue;
        }
        let invited = *m.membership() == MembershipState::Invite;
        if invited {
            invited_count += 1;
        } else {
            joined_count += 1;
        }
        let shown = m.display_name().filter(|n| !n.trim().is_empty());
        let name = match shown {
            Some(n) => Some(c.meta.contact_name(n.to_string(), Some(uid)).await),
            None => c.meta.linked_name(uid).await,
        };
        let key = name.clone().unwrap_or_else(|| m.user_id().localpart().to_string());
        if !q.is_empty() && !fold(&key).contains(&q) && !fold(m.user_id().localpart()).contains(&q) {
            continue;
        }
        let avatar = m.avatar_url().and_then(|u| c.meta.avatar_url(u.as_str()));
        let lacking = shown.is_none() || m.avatar_url().is_none();
        rows.push((fold(&key), Row { user_id: m.user_id().to_owned(), name, avatar, invited, lacking }));
    }
    rows.sort_by(|(a, _), (b, _)| a.cmp(b));
    let (invited_rows, joined_rows): (Vec<_>, Vec<_>) = rows.into_iter().map(|(_, r)| r).partition(|r| r.invited);
    let limit = rq.limit.unwrap_or(PAGE).clamp(1, MAX_PAGE);
    let offset = rq.offset.unwrap_or(0);
    // The invited come with the first page only.
    let invited_page: Vec<Row> = if offset == 0 { invited_rows.into_iter().take(MAX_INVITED).collect() } else { Vec::new() };
    let more = joined_rows.len() > offset.saturating_add(limit);
    let joined_page: Vec<Row> = joined_rows.into_iter().skip(offset).take(limit).collect();

    // Names and pictures the room lacks: the global profiles of this page.
    let lacking: Vec<OwnedUserId> = joined_page.iter().chain(invited_page.iter()).filter(|r| r.lacking).map(|r| r.user_id.clone()).collect();
    let profiles: Profiles = crate::timing::phase(
        "profiles",
        futures::stream::iter(lacking)
            .map(|uid| {
                let c = c.clone();
                async move {
                    let p = c.meta.global_profile(&uid).await;
                    (uid, p)
                }
            })
            .buffer_unordered(PROFILE_PARALLEL)
            .collect::<std::collections::HashMap<_, _>>(),
    )
    .await;

    let shown = Shown { c: &c, room: &room, profiles: &profiles, kind: &kind, power: power.as_ref(), me: &me };
    let joined_json = shown.rows(joined_page).await;
    let invited_json = shown.rows(invited_page).await;

    // Through which of the user's logins the network's people are found.
    let (bridge, login_id) = match (&kind, mode) {
        (RoomKind::Portal { bridge, .. }, InviteMode::Network) => (Some(bridge.clone()), portal_login(&c, &room, bridge).await),
        _ => (None, None),
    };
    Ok(Json(json!({
        "joined": joined_json,
        "invited": invited_json,
        "counts": { "joined": joined_count, "invited": invited_count },
        "next_offset": if more { Some(offset + limit) } else { None },
        "invite": {
            "mode": mode.as_str(),
            "network": c.meta.network(&room).await.filter(|n| n != "matrix"),
            "bridge": bridge,
            "login_id": login_id,
        },
    }))
    .into_response())
}

/// The user's login of `bridge` the portal belongs to, as the bridge says
/// (none when it does not say in time, or the user has several and the
/// room names none of them).
async fn portal_login(c: &UserClient, room: &Room, bridge: &str) -> Option<String> {
    let prov = crate::global()?.bridges()?.provisioner(bridge)?;
    let mxid = c.client.user_id()?.to_string();
    let logins = c.meta.logins(room).await;
    let lookup = async {
        let whoami = prov.whoami(&mxid).await.ok()?;
        login_for(&whoami, &logins)
    };
    tokio::time::timeout(LOGIN_WAIT, lookup).await.ok().flatten()
}

#[derive(Deserialize)]
pub struct InviteBody {
    pub user_id: String,
}

fn invite_error(e: &matrix_sdk::Error) -> ChatError {
    match e.client_api_error_kind() {
        Some(ErrorKind::Forbidden) => refused(StatusCode::FORBIDDEN, CHAT_INVITE_FORBIDDEN, "The chat does not let you do this"),
        _ => {
            tracing::debug!(error = %e, "Matrix: invite");
            refused(StatusCode::BAD_GATEWAY, CHAT_INVITE_FAILED, e.to_string())
        }
    }
}

/// Whether the user's power levels let them invite / kick `target`.
async fn may(room: &Room, invite: bool, target: &UserId) -> bool {
    let Ok(p) = room.power_levels().await else { return false };
    let me = room.own_user_id();
    if invite { p.user_can_invite(me) } else { p.user_can_kick_user(me, target) }
}

/// `POST /api/chat/rooms/{id}/invites` `{user_id}`: invite a person.
pub async fn invite(ChatUser(session): ChatUser, Path(id): Path<String>, Json(b): Json<InviteBody>) -> Result<Response, ChatError> {
    let (c, room) = joined(&session.user_hash, &id).await?;
    let target = UserId::parse(b.user_id.trim()).map_err(|_| refused(StatusCode::BAD_REQUEST, CHAT_INVITE_BAD_ID, "This is not a Matrix ID"))?;
    if c.meta.is_own(target.as_str()) || target.as_str() == room.own_user_id().as_str() {
        return Err(refused(StatusCode::BAD_REQUEST, CHAT_INVITE_OWN, "This is you"));
    }
    let kind = room_kind(&c, &room).await;
    match invite_mode(&kind, may(&room, true, &target).await) {
        InviteMode::Matrix | InviteMode::Network => {}
        InviteMode::NoPower => return Err(refused(StatusCode::FORBIDDEN, CHAT_INVITE_FORBIDDEN, "The chat does not let you do this")),
        InviteMode::NotOnNetwork | InviteMode::None => {
            return Err(refused(StatusCode::UNPROCESSABLE_ENTITY, CHAT_INVITE_UNSUPPORTED, "People are added to this chat in its network's own app"));
        }
    }
    let ghost = match &kind {
        RoomKind::Portal { bridge, .. } => ghost_of(bridge, target.as_str()),
        _ => false,
    };
    if let Some((code, text)) = invitee_problem(&kind, target.as_str(), bridge_user(target.as_str()), ghost) {
        return Err(refused(StatusCode::UNPROCESSABLE_ENTITY, code, text));
    }
    if kind == RoomKind::Matrix && c.account == Account::Main && unreachable_from_main(own_server(&c).as_deref(), Some(target.server_name().as_str())) {
        return Err(refused(StatusCode::UNPROCESSABLE_ENTITY, CHAT_ADDRESS_REMOTE, "This server's chat does not reach other Matrix servers"));
    }
    if let Ok(Some(m)) = room.get_member_no_sync(&target).await
        && matches!(m.membership(), MembershipState::Join | MembershipState::Invite)
    {
        return Err(refused(StatusCode::CONFLICT, CHAT_INVITE_MEMBER, "Already in this chat or invited"));
    }
    room.invite_user_by_id(&target).await.map_err(|e| invite_error(&e))?;
    Ok(Json(json!({ "status": "invited" })).into_response())
}

/// `DELETE /api/chat/rooms/{id}/invites/{user}`: take an invite back.
pub async fn revoke(ChatUser(session): ChatUser, Path((id, user)): Path<(String, String)>) -> Result<Response, ChatError> {
    let (c, room) = joined(&session.user_hash, &id).await?;
    let target = UserId::parse(user.as_str()).map_err(|_| refused(StatusCode::BAD_REQUEST, CHAT_INVITE_BAD_ID, "This is not a Matrix ID"))?;
    // As the homeserver has it now: they may have joined meanwhile.
    room.mark_members_missing();
    let member = room.get_member(&target).await.ok().flatten();
    if !member.is_some_and(|m| *m.membership() == MembershipState::Invite) {
        return Err(refused(StatusCode::CONFLICT, CHAT_INVITE_NOT_INVITED, "This person is not invited (any more)"));
    }
    let kind = room_kind(&c, &room).await;
    if !revoke_allowed(&kind, true) {
        return Err(refused(StatusCode::UNPROCESSABLE_ENTITY, CHAT_INVITE_UNSUPPORTED, "Invites to this chat are taken back in its network's own app"));
    }
    if !may(&room, false, &target).await {
        return Err(refused(StatusCode::FORBIDDEN, CHAT_INVITE_FORBIDDEN, "The chat does not let you do this"));
    }
    room.kick_user(&target, None).await.map_err(|e| invite_error(&e))?;
    Ok(Json(json!({ "status": "revoked" })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn portal(features: Value) -> RoomKind {
        RoomKind::Portal { bridge: "whatsapp".to_string(), bot: "@whatsappbot:example.com".to_string(), features: Some(features) }
    }

    #[test]
    fn member_actions_from_room_features() {
        let f = json!({ "member_actions": { "invite": 2, "kick": 2, "revoke_invite": 1, "ban": 0, "leave": -2 } });
        assert!(member_action(Some(&f), "invite"));
        assert!(member_action(Some(&f), "revoke_invite"), "partial counts");
        assert!(!member_action(Some(&f), "ban"), "unsupported");
        assert!(!member_action(Some(&f), "leave"), "rejected");
        assert!(!member_action(Some(&json!({ "reply": 2 })), "invite"), "no member_actions (older bridges, DMs)");
        assert!(!member_action(Some(&json!({ "member_actions": null })), "invite"));
        assert!(!member_action(None, "invite"));
    }

    #[test]
    fn how_a_room_takes_invites() {
        assert_eq!(invite_mode(&RoomKind::Matrix, true), InviteMode::Matrix);
        assert_eq!(invite_mode(&RoomKind::Matrix, false), InviteMode::NoPower);
        let adds = portal(json!({ "member_actions": { "invite": 2 } }));
        assert_eq!(invite_mode(&adds, true), InviteMode::Network);
        assert_eq!(invite_mode(&adds, false), InviteMode::NoPower);
        // A bridge that does not add people: in the network's app, whatever the power levels.
        let dm = portal(json!({ "reply": 2 }));
        assert_eq!(invite_mode(&dm, true), InviteMode::NotOnNetwork);
        assert_eq!(invite_mode(&dm, false), InviteMode::NotOnNetwork);
        assert_eq!(invite_mode(&RoomKind::Portal { bridge: "x".into(), bot: "@b:example.com".into(), features: None }, true), InviteMode::NotOnNetwork);
        assert_eq!(invite_mode(&RoomKind::OtherBridge, true), InviteMode::NotOnNetwork);
        assert_eq!(invite_mode(&RoomKind::Special, true), InviteMode::None);
    }

    #[test]
    fn taking_an_invite_back() {
        assert!(revoke_allowed(&RoomKind::Matrix, true));
        assert!(!revoke_allowed(&RoomKind::Matrix, false));
        // WhatsApp says invite and kick, not revoke_invite (it would drop it).
        assert!(!revoke_allowed(&portal(json!({ "member_actions": { "invite": 2, "kick": 2 } })), true));
        assert!(revoke_allowed(&portal(json!({ "member_actions": { "invite": 2, "revoke_invite": 2 } })), true));
        assert!(!revoke_allowed(&portal(json!({ "member_actions": { "revoke_invite": 2 } })), false));
        assert!(!revoke_allowed(&RoomKind::OtherBridge, true));
        assert!(!revoke_allowed(&RoomKind::Special, true));
    }

    #[test]
    fn who_can_be_invited() {
        let p = portal(json!({ "member_actions": { "invite": 2 } }));
        assert_eq!(invitee_problem(&p, "@whatsapp_46700000001:example.com", true, true), None);
        assert_eq!(invitee_problem(&p, "@whatsappbot:example.com", true, true).map(|x| x.0), Some(CHAT_INVITE_NOT_ON_NETWORK));
        assert_eq!(invitee_problem(&p, "@alice:example.org", false, false).map(|x| x.0), Some(CHAT_INVITE_NOT_ON_NETWORK));
        assert_eq!(invitee_problem(&p, "@signal_1:example.com", true, false).map(|x| x.0), Some(CHAT_INVITE_NOT_ON_NETWORK));
        assert_eq!(invitee_problem(&RoomKind::Matrix, "@alice:example.org", false, false), None);
        assert_eq!(invitee_problem(&RoomKind::Matrix, "@whatsapp_1:example.com", true, false).map(|x| x.0), Some(CHAT_INVITE_GHOST));
    }
}
