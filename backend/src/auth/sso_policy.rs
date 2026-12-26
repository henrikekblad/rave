//! Whether the SSO-only policy is in effect (`routes::oidc::policy` is its
//! administration): for the sign-in routes and the auth middleware, which
//! does not restore a saved local session while it is.

use crate::config::AppConfig;
use crate::db;

/// Whether SSO-only is in effect now (stored setting, unless the startup
/// environment override DISABLE_SSO_ONLY is set).
pub(crate) async fn active(config: &AppConfig, server_db: &db::server::ServerDb) -> Result<bool, String> {
    if config.disable_sso_only {
        return Ok(false);
    }
    stored(server_db).await
}

/// The stored SSO-only setting, ignoring the DISABLE_SSO_ONLY startup
/// override. Lockout guards use this so the stored policy is still safe when
/// the override is later removed.
pub(crate) async fn stored(server_db: &db::server::ServerDb) -> Result<bool, String> {
    db::server::with_server_db(server_db, db::server::sso_only).await.map_err(String::from)
}
