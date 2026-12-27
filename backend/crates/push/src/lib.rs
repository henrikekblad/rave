//! Push notifications (#241), as the server's modules were:
//!
//! - [`web_push`]: Web Push (VAPID, RFC 8291 encryption) to browsers and,
//!   through the relay, to the Android app; the subscriptions and app
//!   devices, what each event on the bus is pushed as, Do not disturb and
//!   the per-kind switches, the badge pushes.
//! - [`native_push`]: the push relay for the Android app (`NATIVE_PUSH_RELAY`).
//! - [`push_images`]: pictures in notifications (signed paths the devices
//!   fetch, `GET /api/push/img/{token}`).
//! - [`push_text`]: the pushes' texts in the user's language.
//! - [`reasons`]: why a webhook was turned off (the server's webhooks set
//!   them, a push words them).
//!
//! The server reaches nothing here but through these modules, which it
//! re-exports at their old paths; it starts them in `main`
//! (`push_images::init`, `web_push::init`), lets Web Push observe the event
//! bus there, and installs [`host::PushHost`] (contact photos of senders, the
//! badge's unread count) in `hosts::install_all`.

pub mod host;
pub mod native_push;
pub mod push_images;
pub mod push_text;
pub mod reasons;
pub mod web_push;

/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// The per-user databases (rave-db), as in the server.
pub(crate) use rave_db as db;

/// The Web Push service, once `web_push::init` has set it up.
pub use web_push::global;

/// The cargo features this build has, which the server's must match
/// (`crate_features_tests` there).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix")), ("ocr", cfg!(feature = "ocr"))];
