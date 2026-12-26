//! `GET /api/chat/rooms/{id}/events/{event}/source` (feature `matrix`): a
//! message's event as JSON, decrypted, for looking into what a bridge sent
//! ("View source" in the message's menu) → `{event, edit, encrypted}`:
//! `event` the event as the homeserver has it (an encrypted one as
//! decrypted, attachment keys left out), `edit` its latest edit the same way
//! or null, `encrypted` whether it came encrypted.

use rave_chat::routes::source::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        .route("/chat/rooms/{id}/events/{event_id}/source", get(source))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
