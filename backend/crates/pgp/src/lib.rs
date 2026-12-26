//! PGP's routes (#241), [`pgp`] as the server's `routes::pgp` was: the user's own
//! keys (`/api/pgp/keys`), a recipient's key from their domain's Web Key
//! Directory (`/api/pgp/wkd`) and from the public key servers that
//! `PGP_KEYSERVERS` names (`/api/pgp/keyserver`). The server registers
//! [`pgp::routes`] and re-exports the module at its old path.
//!
//! They need the session, the configuration, the user's database and the
//! API's errors (rave-core, rave-db) and rave-mail's guarded HTTP client,
//! under the server's paths below, so the code is as it was there.

/// The per-user database (rave-db), as `crate::db` like in the server.
pub(crate) use rave_db as db;
/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// The configuration (rave-core), as `crate::config` like in the server.
pub(crate) use rave_core::config;
/// The key servers (rave-core), as `crate::pgp_keyserver` like in the server.
pub(crate) use rave_core::pgp_keyserver;
/// Route registration (rave-core), as `crate::routes` like in the server.
pub(crate) use rave_core::routes;
/// The guarded HTTP client (rave-mail), as `crate::net_guard` like in the server.
pub(crate) use rave_mail::net_guard;

/// The signed-in session (rave-core), as `crate::auth::session` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::session;
}

pub mod pgp;
