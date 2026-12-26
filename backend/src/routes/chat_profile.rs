//! `GET /api/chat/rooms/{id}/members/{user}` (feature `matrix`): a person in
//! a chat, for the profile panel a click on their picture opens →
//! `{user_id, name, avatar, own, bot, membership, network, bridge,
//! identifiers, server}`.
//!
//! - `name` and `avatar` as the timeline shows the sender (the linked
//!   contact's name, else their name in the room, else the global profile's).
//! - `membership`: `join`, `invite`, `leave`, `ban` or `knock`.
//! - `bridge`: `{id, name}` of the bridge whose ghost (or bot) this is: one
//!   of this server's bridges (main account), else, in a bridged room of the
//!   external account, `{id: <network>, name: null}` for a user who looks
//!   like that bridge's ghost (on its bot's server, with the bridge's
//!   profile fields or its ghost prefix). `network`: the bridge's network,
//!   or `matrix` for a Matrix user.
//! - `identifiers`: what the bridge says the person is on the network
//!   (`tel:+46…`, `mailto:…`, a user name), only for a ghost: from the
//!   ghost's membership (`com.beeper.bridge.identifiers`, bridges with
//!   `ghost_extra_profile_info`), else for this server's bridges the
//!   network login's contact list (kept a few minutes, see
//!   [`super::chat_new::contacts_of`]); empty when not known. On the
//!   external account only for a ghost named with the bridge's prefix *and*
//!   marked by the bridge ([`Ghost::Sure`]): the prefix is the bridge's
//!   reserved namespace, while anyone on that server can put the marker
//!   fields into their own membership and claim any number.
//! - 404 when the person never was in the room; 400 for a malformed ID.

use rave_chat::routes::profile::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        .route("/chat/rooms/{id}/members/{user}", get(profile))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
