//! What a user's Files sharing lists (#118): their shares and public links
//! with the items, and what others shared with them. Read by Files'
//! *Sharing* and *Shared with me* (`routes::files_share`) and by Settings →
//! Sharing (the server's `sharing`).

use serde::Serialize;

use crate::auth::session::SessionState;
use crate::db::server::with_server_db;
use crate::error::AppError;
use crate::files::db::{self as fdb, FileRow};
use crate::files::ops::{files_error, run};
use crate::files::sharing::{self as sh, Link, Share};
use crate::files::{kinds, now};
use rave_app::Services;

/// Run `f` on the server database.
pub async fn server<T: Send + 'static>(
    services: &Services,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, crate::db::DbError> + Send + 'static,
) -> Result<T, AppError> {
    with_server_db(&services.server_db, f).await.map_err(AppError::from)
}

/// Run `f` on another user's (the owner's) database.
pub async fn on_owner<T: Send + 'static>(
    services: &Services,
    owner: &str,
    f: impl FnOnce(&rusqlite::Connection) -> fdb::R<T> + Send + 'static,
) -> Result<T, AppError> {
    crate::db::pool::with_user_db(&services.db_pool_manager, owner, move |c| Ok(f(c)))
        .await
        .map_err(AppError::InternalError)?
        .map_err(files_error)
}

/// Who shared, as `recipient` sees it: a person outside Rave sees the name
/// and address the sharer's mail to them came from
/// (`files::external::sharer_label`), never the sharer's login; users of
/// this server see the login, as everywhere else.
pub async fn owner_as_seen(services: &Services, recipient: &str, owner_hash: &str, owner_login: &str) -> String {
    if !crate::files::external::is_external_hash(recipient) || services.db_pool_manager.gate().is_deleted(owner_hash) {
        return owner_login.to_string();
    }
    let login = owner_login.to_string();
    crate::db::pool::with_user_db(&services.db_pool_manager, owner_hash, move |c| crate::files::external::sharer_label(c, &login))
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "Files: could not read who a share is from");
            owner_login.to_string()
        })
}

/// An item as the people it is shared with see it: no tags, no source, no
/// place in the owner's tree.
#[derive(Debug, Clone, Serialize)]
pub struct SharedEntry {
    pub id: i64,
    pub name: String,
    /// `file` or `folder`.
    pub kind: String,
    /// As `FileEntry.file_type`.
    pub file_type: String,
    pub size: i64,
    pub mime: String,
    pub modified_at: i64,
}

pub fn shared_entry(f: &FileRow) -> SharedEntry {
    SharedEntry {
        id: f.id,
        name: f.name.clone(),
        kind: f.kind.clone(),
        file_type: if f.is_folder() { "folder".into() } else { kinds::kind_of(&f.name, &f.mime).into() },
        size: f.size,
        mime: f.mime.clone(),
        modified_at: f.modified_at,
    }
}

/// A public link as its owner sees it.
#[derive(Debug, Clone, Serialize)]
pub struct LinkEntry {
    pub id: String,
    pub file_id: i64,
    /// The link's secret part; the page is `<base>/s/<token>`.
    pub token: String,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub has_password: bool,
    pub max_downloads: Option<i64>,
    pub downloads: i64,
    pub last_access_at: Option<i64>,
    /// Expired or at its download limit (kept until revoked or pruned).
    pub expired: bool,
    /// In *Shared by me*: the item (absent when it is gone or in the trash).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<SharedEntry>,
    /// The page's full address on Rave's public address
    /// (`AppConfig::public_url`: WEBAUTHN_RP_ORIGIN and BASE_PATH), as
    /// calendar links are; absent without one, and the web then uses the
    /// browser's address. So the link is the address the web's note on local
    /// addresses checks (`public_links_local`), not whichever address the
    /// sharer happens to have open (a LAN IP at home).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `<base>/s/<token>` on the public address, when there is one.
pub fn link_url(config: &rave_core::config::AppConfig, token: &str) -> Option<String> {
    config.public_url().map(|base| format!("{base}/s/{token}"))
}

pub fn link_entry(config: &rave_core::config::AppConfig, l: &Link, item: Option<SharedEntry>, now: i64) -> LinkEntry {
    LinkEntry {
        id: l.id.clone(),
        file_id: l.file_id,
        token: l.token.clone(),
        created_at: l.created_at,
        expires_at: l.expires_at,
        has_password: l.password_hash.is_some(),
        max_downloads: l.max_downloads,
        downloads: l.downloads,
        last_access_at: l.last_access_at,
        expired: !l.usable(now),
        item,
        url: link_url(config, &l.token),
    }
}

/// A share with a user as its owner sees it.
#[derive(Debug, Clone, Serialize)]
pub struct ShareEntry {
    pub id: String,
    pub file_id: i64,
    pub login: String,
    pub created_at: i64,
    /// When the recipient last opened it.
    pub last_access_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<SharedEntry>,
    /// Shared with a person outside Rave (`files::external`).
    pub external: bool,
}

pub fn share_entry(s: &Share, item: Option<SharedEntry>) -> ShareEntry {
    ShareEntry {
        id: s.id.clone(),
        file_id: s.file_id,
        login: s.recipient_login.clone(),
        created_at: s.created_at,
        last_access_at: s.last_access_at,
        item,
        external: crate::files::external::is_external_hash(&s.recipient_hash),
    }
}

/// A share as its recipient sees it.
#[derive(Debug, Clone, Serialize)]
pub struct SharedWithMeEntry {
    pub id: String,
    /// Who shared it.
    pub owner: String,
    pub created_at: i64,
    pub item: SharedEntry,
}

/// The share's item in its owner's Files, live; `None` when it is gone, in
/// the trash, or its owner cannot share (disabled, being deleted).
pub async fn share_root(services: &Services, share: &Share) -> Option<FileRow> {
    let owner = share.owner_hash.clone();
    if !server(services, move |c| sh::owner_active(c, &owner)).await.ok()? || services.db_pool_manager.gate().is_deleted(&share.owner_hash) {
        return None;
    }
    let id = share.file_id;
    on_owner(services, &share.owner_hash, move |c| fdb::get_live(c, id)).await.ok()
}

/// Every live link and share the user made, with their items (none for an
/// item gone or in the trash).
pub async fn shared_by_me(services: &Services, session: &SessionState) -> Result<(Vec<LinkEntry>, Vec<ShareEntry>), AppError> {
    let owner = session.user_hash.clone();
    let (links, shares) = server(services, move |c| Ok((sh::links_of(c, &owner, None)?, sh::shares_of_owner(c, &owner, None)?))).await?;
    let mut ids: Vec<i64> = links.iter().map(|l| l.file_id).chain(shares.iter().map(|s| s.file_id)).collect();
    ids.sort_unstable();
    ids.dedup();
    let items = run(services, session, move |c| {
        let mut m = std::collections::HashMap::new();
        for id in ids {
            if let Ok(f) = fdb::get_live(c, id) {
                m.insert(id, shared_entry(&f));
            }
        }
        Ok(m)
    })
    .await?;
    let now = now();
    Ok((
        links.iter().map(|l| link_entry(&services.config, l, items.get(&l.file_id).cloned(), now)).collect(),
        shares.iter().map(|s| share_entry(s, items.get(&s.file_id).cloned())).collect(),
    ))
}

/// What others shared with the user (live items only; the caller checks
/// that sharing is on).
pub async fn shared_with_me(services: &Services, user_hash: &str) -> Result<Vec<SharedWithMeEntry>, AppError> {
    let me = user_hash.to_string();
    let shares = server(services, move |c| sh::shares_for(c, &me)).await?;
    let mut items = Vec::new();
    // Who each owner is to the recipient, once per owner.
    let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for s in shares {
        if let Some(f) = share_root(services, &s).await {
            let owner = match seen.get(&s.owner_hash) {
                Some(o) => o.clone(),
                None => {
                    let o = owner_as_seen(services, user_hash, &s.owner_hash, &s.owner_login).await;
                    seen.insert(s.owner_hash.clone(), o.clone());
                    o
                }
            };
            items.push(SharedWithMeEntry { id: s.id, owner, created_at: s.created_at, item: shared_entry(&f) });
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use rave_core::config::AppConfig;

    #[test]
    fn a_link_is_on_the_public_address_with_the_base_path() {
        let mut config = AppConfig::test_defaults();
        assert_eq!(super::link_url(&config, "T0k3n"), None, "the browser's address then");
        config.webauthn_rp_origin = Some("https://mail.example.com/".into());
        config.base_path = Some("/rave/".into());
        assert_eq!(super::link_url(&config, "T0k3n").as_deref(), Some("https://mail.example.com/rave/s/T0k3n"));
    }
}
