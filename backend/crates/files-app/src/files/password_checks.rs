//! The server-wide cap on Argon2id work for the passwords Rave checks itself:
//! public links (`routes::files_share`) and people outside Rave
//! (`routes::files_external`). Each check takes about 19 MiB and a core for a
//! while; without a cap, requests from many addresses (each within its own
//! rate limit) could queue hundreds at once on the blocking pool and run the
//! server out of memory. A request that cannot get a turn soon is answered
//! 503 with `Retry-After`, before anything about its attempt is counted.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How long a request waits for a turn before it is refused.
pub const WAIT: Duration = Duration::from_secs(3);

/// What `Retry-After` says when no turn came.
pub const RETRY_AFTER_SECS: u64 = 2;

/// Turns for Argon2id work: a semaphore and how long to wait for one.
pub struct PasswordChecks {
    turns: Arc<Semaphore>,
    wait: Duration,
}

/// No turn came in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

/// A turn: the Argon2id work runs while it is held (also when the request
/// that took it has gone, as the blocking work cannot be stopped).
pub struct Turn(OwnedSemaphorePermit);

/// Two per core (at least two).
fn default_turns() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() * 2).max(2)
}

static GLOBAL: LazyLock<Arc<PasswordChecks>> = LazyLock::new(|| Arc::new(PasswordChecks::new(default_turns(), WAIT)));

impl PasswordChecks {
    pub fn new(turns: usize, wait: Duration) -> Self {
        PasswordChecks { turns: Arc::new(Semaphore::new(turns)), wait }
    }

    /// The server's.
    pub fn global() -> Arc<PasswordChecks> {
        GLOBAL.clone()
    }

    /// A turn, or [`Busy`] after waiting [`WAIT`] for one.
    pub async fn turn(&self) -> Result<Turn, Busy> {
        match tokio::time::timeout(self.wait, self.turns.clone().acquire_owned()).await {
            Ok(Ok(p)) => Ok(Turn(p)),
            _ => Err(Busy),
        }
    }
}

impl Turn {
    /// Run Argon2id work (`f`) on the blocking pool, holding the turn until
    /// it is done. `None` if the work panicked.
    pub async fn run<T: Send + 'static>(self, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let permit = self.0;
        tokio::task::spawn_blocking(move || {
            let out = f();
            drop(permit);
            out
        })
        .await
        .ok()
    }
}

/// The 503 for [`Busy`]: `Retry-After`, the given error code.
pub fn busy_response(code: &str) -> Response {
    let body = serde_json::json!({
        "error": { "code": code, "message": "Too many password checks right now; try again shortly", "status": 503 }
    });
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CONTENT_TYPE, "application/json".to_string()), (header::RETRY_AFTER, RETRY_AFTER_SECS.to_string())],
        body.to_string(),
    )
        .into_response()
}

/// The turns a handler uses: an `Extension<Arc<PasswordChecks>>` on the
/// router when there is one (tests), else the server's.
pub struct Checks(pub Arc<PasswordChecks>);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Checks {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Checks(parts.extensions.get::<Arc<PasswordChecks>>().cloned().unwrap_or_else(PasswordChecks::global)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn turns_are_capped_and_given_back() {
        let c = PasswordChecks::new(1, Duration::from_millis(20));
        let t = c.turn().await.unwrap();
        assert_eq!(c.turn().await.err(), Some(Busy), "the only turn is taken");
        assert_eq!(t.run(|| 7).await, Some(7));
        assert!(c.turn().await.is_ok(), "given back when the work is done");
        assert!(default_turns() >= 2);
    }
}
