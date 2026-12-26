//! Personal history only. Never leave a Matrix room or redact an event.

use rave_chat::routes::history::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        .route("/chat/bridges/{id}/logins/{user_login_id}/history", get(preview))
        .demo_hidden()
        .route("/chat/history", get(list).post(remove))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}
