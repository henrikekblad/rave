//! The sender identities' routes (#241, `/api/identities`), as the server's
//! `routes::identities` was: listing, making, changing and deleting the
//! addresses mail goes out as. The server registers
//! [`identities::routes`], re-exports the module at its old path and
//! installs its side ([`host::IdentitiesHost`]: the identities' own
//! outgoing servers, the inbox's classification by account and its
//! backfill). The outgoing servers' own routes (`routes::identity_smtp`)
//! stay in the server.
//!
//! The routes need the session, the user's database and the API's errors
//! (rave-core, rave-db), under the server's paths below, so the code is as
//! it was there.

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

pub mod host;
pub mod identities;
