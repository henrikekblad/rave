//! The routes of a user's settings and saved things (#241): each module is
//! a routes module as in the server (`pub fn routes() -> Routes`), which
//! the server registers and re-exports at its old `crate::routes::` path.
//!
//! - [`vacation`]: the vacation reply (`/api/settings/vacation`).
//! - [`notification_preferences`]: what is notified (`/api/settings/notifications`).
//! - [`recent_searches`], [`saved_searches`]: the search box's recent searches and
//!   the saved searches of mail, chat and Files (`/api/search/recent`, `/api/search/saved`).
//! - [`templates`]: mail templates (`/api/templates`).
//! - [`pdf_signatures`]: the pictures for signing PDFs (`/api/pdf-signatures`).
//! - [`relay_senders`]: addresses that mail on behalf of several people (`/api/relay-senders`).
//! - [`stickers`]: the calendar's stickers (`/api/calendar/stickers`, feature `stickers`).
//!
//! They need only the session, the user's database and the API's errors
//! (rave-core, rave-db), under the server's paths below.

/// The per-user database (rave-db), as `crate::db` like in the server.
pub(crate) use rave_db as db;
/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// Route registration (rave-core), as `crate::routes` like in the server.
pub(crate) use rave_core::routes;

/// The signed-in session (rave-core), as `crate::auth::session` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::session;
}

pub mod notification_preferences;
pub mod pdf_signatures;
pub mod recent_searches;
pub mod relay_senders;
pub mod saved_searches;
#[cfg(feature = "stickers")]
pub mod stickers;
pub mod templates;
pub mod vacation;

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("stickers", cfg!(feature = "stickers"))];
