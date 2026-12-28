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
//! - [`app_tokens`]: app tokens and OAuth access tokens, minted, hashed and
//!   checked; [`agents`]: an AI agent's reach into shared mailboxes.
//! - [`client_ip`]: who a request comes from behind the proxies in
//!   `TRUSTED_PROXIES`, and whether its cookies are Secure; [`rate_limits`]:
//!   the per-address rate limits keyed by it.
//! - [`config`]: the configuration ([`config::AppConfig`], read from the
//!   environment at start), with what it checks settings against:
//!   [`demo`] (DEMO_MODE's own settings) and [`pgp_keyserver`]
//!   (`PGP_KEYSERVERS`, and how those servers are asked).
//! - [`http`]: the guarded HTTP client for URLs users type (calendar
//!   sources, revocation lists); [`version`]: the server's version for
//!   what is sent under Rave's name.
//! - [`events`]: the real-time event bus and its events (the WebSocket's),
//!   with an observer for Web Push.
//! - [`lang`]: the language of a user's pushes, cached per user.
//! - [`lookup_misses`]: logins asked for when sharing that could not be
//!   shared with, counted per user (calendars and Files).
//! - [`folder_cipher`]: the folder ids the web sees (a folder name sealed
//!   with the session's folder key).
//! - [`secret_box`]: stored secrets sealed with a key per purpose, bound to
//!   what they belong to; [`key_file`]: the server's key files they and the
//!   link proxy ([`link_proxy`]: signed links through `/api/link/{user}`)
//!   derive from; [`disk`]: free space under the data and the clock.
//! - [`data_lock`]: `DATA_DIR/rave.lock`, held while the server runs (a
//!   `files-move` refuses beside it).
//!
//! The server re-exports these at their old paths (`crate::error`,
//! `crate::config`, `crate::pgp_keyserver`, `crate::folder_cipher`,
//! `crate::secret_box`, `crate::link_proxy` with its key files,
//! `crate::body_cache::{free_bytes, now}`, `crate::client_ip`,
//! `crate::routes::{Routes, Demo, RateLimits}`, `crate::calendar::http`,
//! `crate::auth::app_tokens`, `crate::shared_mailbox::agents::load`,
//! `crate::realtime::events`, `crate::push_text::{lang_for, forget, supported}`,
//! `crate::auth::session`, `crate::auth::csrf`, `crate::data_lock`,
//! `crate::sharing::lookup_misses`). The sessions' store, the
//! sign-in, the session check itself (the server installs it with
//! [`routes::install_auth_guard`]), Web Push (the event bus's observer) and
//! the services (`AppServices`) stay in the server.

pub mod agents;
pub mod app_tokens;
pub mod client_ip;
pub mod config;
pub mod csrf;
pub mod data_lock;
pub mod demo;
pub mod disk;
pub mod error;
pub mod events;
pub mod folder_cipher;
pub mod http;
pub mod key_file;
pub mod lang;
pub mod link_proxy;
pub mod lookup_misses;
pub mod pgp_keyserver;
pub mod rate_limits;
#[cfg(any(test, feature = "test-support"))]
pub mod probe;
pub mod routes;
pub mod secret_box;
pub mod session;
pub mod version;

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix"))];
