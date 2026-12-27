//! A room's members panel (feature `matrix`, #285): who is in the room and
//! who is invited, inviting people and taking an invite back.
//!
//! - `GET /api/chat/rooms/{id}/roster` (`?q=&offset=&limit=`) → `{joined:
//!   [Person], invited: [Person], counts: {joined, invited}, next_offset,
//!   invite: {mode, network, bridge, login_id}}`. `Person` = `{user_id, name,
//!   avatar, own, membership ("join"|"invite"), can_revoke}`, by name; the
//!   bridge bots are left out. `joined` is one page (50, at most 200 with
//!   `limit`) from `offset`, `next_offset` the next page's (null at the
//!   end); `invited` all of them, with the first page only. `q` keeps those
//!   whose name or Matrix ID matches (case and accents ignored); `counts`
//!   are the room's, without `q`. Names and pictures as the mention list's
//!   (a linked contact's name, else the room's, else the global profile's).
//! - `invite.mode`: `matrix` (a Matrix room: anyone by Matrix ID), `network`
//!   (a portal of this server's bridge `bridge` that adds people to the
//!   network's group: one of the network's people, found through the
//!   user's login `login_id` when the bridge says which), `not_on_network`
//!   (people are added in the network's own app: the bridge does not say
//!   `member_actions.invite` in its `com.beeper.room_features`, or it is
//!   not one of this server's bridges), `no_power` (the room's power levels
//!   do not let the user invite) or `none` (not a chat to invite to).
//!   `can_revoke`: the invite can be taken back (a Matrix room, or a bridge
//!   saying `member_actions.revoke_invite`; and the power levels let the
//!   user kick them).
//! - `POST /api/chat/rooms/{id}/invites` `{user_id}` → `{status: "invited"}`.
//!   400 `CHAT_INVITE_BAD_ID` / `CHAT_INVITE_OWN`; 403
//!   `CHAT_INVITE_FORBIDDEN` (power levels, or the homeserver refused); 409
//!   `CHAT_INVITE_MEMBER` (in the room or invited already); 422
//!   `CHAT_INVITE_UNSUPPORTED` (see `not_on_network`),
//!   `CHAT_INVITE_NOT_ON_NETWORK` (a portal takes only its network's
//!   people), `CHAT_INVITE_GHOST` (a network's person to a Matrix room) or
//!   `CHAT_ADDRESS_REMOTE` (the internal homeserver does not reach other
//!   servers); 502 `CHAT_INVITE_FAILED`. A bridged invite is the network's
//!   to carry out: the person shows as invited until the network has them.
//! - `DELETE /api/chat/rooms/{id}/invites/{user}` → `{status: "revoked"}`;
//!   409 `CHAT_INVITE_NOT_INVITED`, else as above.
//!
//! The panel loads again when the room's `members` counts change
//! (`ChatRoomUpdate`). The demo reads the list and refuses the changes.

use rave_chat::routes::members::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{delete, get, post};

    Routes::new()
        .route("/chat/rooms/{id}/roster", get(roster))
        .route("/chat/rooms/{id}/invites", post(invite))
        .route("/chat/rooms/{id}/invites/{user}", delete(revoke))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
