//! What the server's routes have in common, so that routes can live in
//! crates of their own (#241):
//!
//! - [`error`]: the API's error ([`error::AppError`], its JSON envelope and
//!   status, the error codes, the answers of database and fetch errors).
//! - [`session`]: the signed-in session a route takes
//!   (`Extension<SessionState>`), how it was signed in, the mail servers it
//!   signed in to, an AI agent's reach into shared mailboxes.
//! - [`routes`]: route registration with the demo's rules
//!   ([`routes::Routes`], [`routes::Demo`]) and the session check and CSRF in
//!   front of a group ([`routes::Routes::authed`]).
//! - [`csrf`]: the CSRF header check.
//!
//! The server re-exports these at their old paths (`crate::error`,
//! `crate::auth::session`, `crate::auth::csrf`, `crate::routes::{Routes,
//! Demo}`). The sessions' store, the sign-in, the session check itself (the
//! server installs it with [`routes::install_auth_guard`]), the services
//! (`AppServices`) and the configuration stay in the server.

pub mod csrf;
pub mod error;
#[cfg(any(test, feature = "test-support"))]
pub mod probe;
pub mod routes;
pub mod session;
