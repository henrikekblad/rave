//! Typing notifications (feature `matrix`).
//!
//! - `PUT /api/chat/rooms/{id}/typing` `{typing}` → `{status: "ok" | "off"}`:
//!   the user is typing in a room (`true`, repeated every few seconds while
//!   they type) or stopped (`false`: sent, cleared, left the room). The SDK
//!   sends a notice with a 4-second timeout and at most one every 3 seconds,
//!   so a client that stops asking stops showing by itself. With Settings →
//!   Chat → *Show when I'm typing* off nothing is sent (`off`); a stop is
//!   always sent, so turning the setting off mid-word clears the notice.
//! - WebSocket: `ChatTyping {room, users: [{user_id, name}]}`, the people
//!   typing in a room now (not the user or their own network accounts), an
//!   empty list when nobody is (see [`crate::matrix::chat::typing_users`]).

use rave_chat::routes::typing::typing;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::put;

    Routes::new()
        .route("/chat/rooms/{id}/typing", put(typing))
        .demo(Method::PUT, Demo::Write)
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
