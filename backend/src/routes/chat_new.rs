//! Starting chats (feature `matrix`): joining a room by its address, and new
//! chats with people, on Matrix or through one of the user's network logins.
//!
//! Matrix:
//! - `POST /api/chat/address` `{address, account?}` → a preview of the room
//!   (`#room:server`, `!id:server`, a matrix.to link or a `matrix:` URI)
//!   with `action`: what to offer (open, accept, join; a shared task board
//!   opens under Tasks); `POST /api/chat/address/join` the same → `{room,
//!   joined}` (a board: also `{board, list}`).
//! - `POST /api/chat/people` `{account?, query}` → `{people}` from the
//!   homeserver's user directory (a full Matrix ID is always offered).
//! - `POST /api/chat/new` `{account?, people, name?}` → `{room, created,
//!   joined}`: the one-to-one chat with one person (an existing one when there
//!   is one), else a new private group with everyone invited.
//!
//! Networks (bridges of this server, the main account only):
//! - `GET /api/chat/bridges/{id}/capabilities` → what the network offers:
//!   `{search, contacts, lookup: {phone, email, username}, dm, group}`.
//! - `POST /api/chat/bridges/{id}/people` `{login_id?, query}` → `{people,
//!   source}`: the network's search, else the login's contacts filtered here,
//!   and a phone number, address or user name looked up.
//! - `POST /api/chat/bridges/{id}/chats` `{login_id?, people, name?}` →
//!   `{room, created, joined, failed}`: the one-to-one chat (existing or made
//!   by the bridge), else a group the bridge creates on the network.
//!
//! The internal homeserver is not federated: an address or person on another
//! server needs the user's own Matrix account (422 `CHAT_ADDRESS_REMOTE`).
//! The demo refuses all of it (writes, and reads under `chat/bridges`).

use rave_chat::routes::new::*;
pub(crate) use rave_chat::routes::new::remote_for_internal;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/chat/address", post(address_preview))
        .route("/chat/address/join", post(address_join))
        .route("/chat/people", post(people))
        .route("/chat/new", post(new_chat))
        .route("/chat/bridges/{id}/capabilities", get(bridge_capabilities))
        .demo_hidden()
        .route("/chat/bridges/{id}/people", post(bridge_people))
        .demo_hidden()
        .route("/chat/bridges/{id}/chats", post(bridge_chat))
        .demo_hidden()
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
