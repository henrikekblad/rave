//! The chat composer (feature `matrix`): formatted text with mentions,
//! replies and threads, and a room's members for @-mentions.
//!
//! - `POST /rooms/{id}/messages` `{body, formatted?, plain?, mentions?,
//!   room_mention?, reply_to?, thread?, also_in_room?}` → `{status:
//!   "queued"}`. With `formatted` (the web app's `org.matrix.custom.html`)
//!   `body` is its plain fallback; with `plain` the text goes as typed;
//!   without either (older web apps) `body` is Markdown. `mentions` are user
//!   IDs (`m.mentions`). `reply_to` answers a message; `thread` (the root's
//!   event ID) puts it in that thread, `reply_to` then being the thread's
//!   latest message (the fallback); `also_in_room` sends it to the room as
//!   well, as a reply to the root.
//! - `GET /rooms/{id}/members` (`?q=`) → `{members: [{user_id, name,
//!   avatar}], truncated}`: joined members but the user and the bridge bots,
//!   by name; with `q` only those whose name or Matrix ID matches (case and
//!   accents ignored).

use rave_chat::routes::compose::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        .route("/chat/rooms/{id}/members", get(members))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
