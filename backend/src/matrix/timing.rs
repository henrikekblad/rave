//! Why a chat request was slow (#101): rave-chat's `timing` (the request
//! scopes, the homeserver calls and phases counted in them, the log lines),
//! and here the middleware that runs the chat routes in a scope.

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;

pub use rave_chat::timing::*;

/// Middleware on the chat routes: runs the tracked ones in a scope and logs
/// those slower than [`threshold`].
pub async fn slow_requests(matched: Option<MatchedPath>, req: Request, next: Next) -> Response {
    #[cfg(test)]
    if crate::test_support::probe::passes(&req, "slow_requests") {
        return next.run(req).await;
    }
    let route = matched.map(|m| m.as_str().to_string()).unwrap_or_else(|| req.uri().path().to_string());
    if !tracked(&route) {
        return next.run(req).await;
    }
    let method = req.method().to_string();
    request(&route, &method, next.run(req), |r: &Response| r.status().as_u16()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layer sees the route as registered under `/api` and runs a
    /// tracked route's handler in a scope, the others outside one.
    #[tokio::test]
    async fn layer_scopes_tracked_routes_only() {
        use axum::{body::Body, routing::get, Router};
        use tower::ServiceExt;
        let handler = || async { if in_scope() { "scoped" } else { "plain" } };
        let app = Router::new().nest(
            "/api",
            Router::new()
                .route("/chat/rooms/{id}/timeline", get(handler))
                .route("/chat/rooms/{id}/media/{event_id}", get(handler))
                .layer(axum::middleware::from_fn(slow_requests)),
        );
        for (uri, want) in [("/api/chat/rooms/!a:example.com/timeline", "scoped"), ("/api/chat/rooms/!a:example.com/media/$e", "plain")] {
            let res = app.clone().oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap();
            let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
            assert_eq!(&body[..], want.as_bytes(), "{uri}");
        }
    }
}
