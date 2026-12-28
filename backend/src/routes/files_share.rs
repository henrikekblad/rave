//! Files sharing (#118, `crate::files::sharing`):
//!
//! - the owner's side under `/api/files` (session, CSRF, the Files guard):
//!   an item's links and shares, making and revoking them, and *Shared by
//!   me*;
//! - *Shared with me*: what other users shared, browsed and downloaded
//!   read-only from the owner's Files;
//! - the public side, `/api/public/files/{token}`, with no session: what the
//!   page at `/s/<token>` shows and downloads.
//!
//! Public answers are `no-store`, `no-referrer` and `noindex`. Content is
//! always a download (`attachment`, `nosniff`, sandboxed); only PNG, JPEG,
//! GIF and WebP whose bytes agree are ever `inline` (the page's `<img>`).
//! Every unusable link answers the same 404.

use axum::extract::{Path, Query};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use super::files::parse_id;
use crate::sharing::lookup_misses;
use crate::files::ops::{run, status};
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::files::db::{self as fdb, FileRow, FilesError};
use crate::files::sharing::{self as sh, Created, Link, Share};
use crate::files::store::Store;
use crate::files::now;
use crate::files::share_views::{self as views, link_entry, on_owner, server, share_entry, share_root, shared_entry, LinkEntry, ShareEntry, SharedEntry, SharedWithMeEntry};

pub mod codes {
    /// Unknown, expired, revoked, at its download limit, or its item gone.
    pub const LINK_NOT_FOUND: &str = "LINK_NOT_FOUND";
    pub const LINK_WRONG_PASSWORD: &str = "LINK_WRONG_PASSWORD";
    pub const LINK_LOCKED: &str = "LINK_LOCKED";
    pub const LINK_BUSY: &str = "LINK_BUSY";
    pub const LINKS_DISABLED: &str = "FILES_LINKS_DISABLED";
    pub const SHARING_DISABLED: &str = "FILES_SHARING_DISABLED";
    pub const LINK_LIMIT: &str = "FILES_LINK_LIMIT";
    pub const SHARE_LIMIT: &str = "FILES_SHARE_LIMIT";
    pub const BAD_EXPIRY: &str = "FILES_LINK_BAD_EXPIRY";
    pub const BAD_PASSWORD: &str = "FILES_LINK_BAD_PASSWORD";
    pub const BAD_LIMIT: &str = "FILES_LINK_BAD_LIMIT";
    pub const SHARE_USER_NOT_FOUND: &str = "FILES_SHARE_USER_NOT_FOUND";
    pub const SHARE_LOOKUP_LIMIT: &str = "FILES_SHARE_LOOKUP_LIMIT";
    pub const SHARE_SELF: &str = "FILES_SHARE_SELF";
    pub const SHARE_NOT_FOUND: &str = "FILES_SHARE_NOT_FOUND";
    pub const CUSTOM_SERVER: &str = "FILES_SHARING_CUSTOM_SERVER";
}

const PAGE: u32 = 500;

fn db_err(e: String) -> AppError {
    AppError::InternalError(e)
}

/// The owner's store, when their data is there and where `FILES_DIR` says.
pub(crate) async fn owner_store(services: &AppServices, owner: &str) -> Option<Store> {
    if services.db_pool_manager.gate().is_deleted(owner) {
        return None;
    }
    let store = Store::of(&services.config, owner)?;
    crate::files::check_placement(&services.config, &services.db_pool_manager, owner).await.ok()?;
    Some(store)
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedCrumb {
    pub id: i64,
    pub name: String,
}

// ---------------------------------------------------------------------------
// The owner's side
// ---------------------------------------------------------------------------

/// What the Share dialog needs about the server's settings.
#[derive(Debug, Clone, Serialize)]
pub struct SharingSettings {
    pub public_links: bool,
    pub sharing: bool,
    /// The longest expiry in days (0: no cap, and "never" is allowed).
    pub max_days: u32,
    pub default_days: u32,
}

fn settings(services: &AppServices) -> SharingSettings {
    let c = &services.config;
    let max = c.files_public_link_max_days.min(sh::MAX_EXPIRY_DAYS);
    SharingSettings {
        public_links: c.files_public_links_on(),
        sharing: c.files_sharing_on(),
        max_days: max,
        default_days: if max > 0 { sh::DEFAULT_EXPIRY_DAYS.min(max) } else { sh::DEFAULT_EXPIRY_DAYS },
    }
}

#[derive(Debug, Serialize)]
pub struct ItemSharingResponse {
    pub settings: SharingSettings,
    pub links: Vec<LinkEntry>,
    pub shares: Vec<ShareEntry>,
}

/// `GET /api/files/{id}/sharing`: the item's live links and its shares.
pub async fn item_sharing(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    run(&services.base(), &session, move |c| fdb::get_live(c, id)).await?;
    let owner = session.user_hash.clone();
    let (links, shares) = server(&services.base(), move |c| Ok((sh::links_of(c, &owner, Some(id))?, sh::shares_of_owner(c, &owner, Some(id))?))).await?;
    let now = now();
    Ok(Json(ItemSharingResponse {
        settings: settings(&services),
        links: links.iter().map(|l| link_entry(l, None, now)).collect(),
        shares: shares.iter().map(|s| share_entry(s, None)).collect(),
    })
    .into_response())
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CreateLinkBody {
    /// Days until it expires; `null` (or absent): never (when allowed).
    #[serde(default)]
    pub expires_days: Option<u32>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub max_downloads: Option<i64>,
}

/// Refused for links and shares: the demo, and users whose data is bound to
/// another mail server (anyone with a mailbox anywhere could otherwise host
/// files here for the world, or reach this server's users).
async fn check_sharer(services: &AppServices, session: &SessionState) -> Result<(), AppError> {
    let hash = session.user_hash.clone();
    if server(&services.base(), move |c| sh::on_custom_server(c, &hash)).await? {
        return Err(status(StatusCode::FORBIDDEN, codes::CUSTOM_SERVER, "Sharing is only for accounts on this server's mail server"));
    }
    Ok(())
}

/// `POST /api/files/{id}/links`: a new public link to a file or folder.
pub async fn create_link(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    checks: crate::files::password_checks::Checks,
    Path(id): Path<String>,
    Json(body): Json<CreateLinkBody>,
) -> Result<Response, AppError> {
    if !services.config.files_public_links_on() {
        return Err(status(StatusCode::FORBIDDEN, codes::LINKS_DISABLED, "Public links are off on this server"));
    }
    check_sharer(&services, &session).await?;
    let id = parse_id(&id)?;
    let now = now();
    let expires_at = sh::expiry(body.expires_days, services.config.files_public_link_max_days, now)
        .map_err(|m| status(StatusCode::BAD_REQUEST, codes::BAD_EXPIRY, m))?;
    if body.max_downloads.is_some_and(|m| !(1..=sh::MAX_DOWNLOADS).contains(&m)) {
        return Err(status(StatusCode::BAD_REQUEST, codes::BAD_LIMIT, "Not a valid download limit"));
    }
    let password = body.password.filter(|p| !p.is_empty());
    let password_hash = match password {
        Some(p) if p.chars().count() < sh::MIN_PASSWORD || p.len() > sh::MAX_PASSWORD => {
            return Err(status(StatusCode::BAD_REQUEST, codes::BAD_PASSWORD, "The password must be 4 to 256 characters"));
        }
        Some(p) => {
            let Ok(turn) = checks.0.turn().await else { return Ok(crate::files::password_checks::busy_response(codes::LINK_BUSY)) };
            Some(turn.run(move || sh::hash_password(&p)).await.ok_or_else(|| db_err("hashing failed".into()))?.map_err(db_err)?)
        }
        None => None,
    };
    let item = run(&services.base(), &session, move |c| fdb::get_live(c, id)).await?;
    let link = Link {
        id: sh::new_id(),
        token: sh::new_token(),
        owner_hash: session.user_hash.clone(),
        owner_login: session.email.clone(),
        file_id: item.id,
        created_at: now,
        expires_at,
        password_hash,
        max_downloads: body.max_downloads,
        downloads: 0,
        last_access_at: None,
        failed_unlocks: 0,
        locked_until: None,
        revoked_at: None,
    };
    let l = link.clone();
    let made = server(&services.base(), move |c| {
        let made = sh::create_link(c, &l)?;
        if made {
            let detail = format!("file={} expires={} password={} max={}", l.file_id, l.expires_at.unwrap_or(0), l.password_hash.is_some(), l.max_downloads.unwrap_or(0));
            sh::log(c, &l.owner_hash, Some(&l.id), None, "link_created", Some(&detail), now);
        }
        Ok(made)
    })
    .await?;
    if !made {
        return Err(status(StatusCode::CONFLICT, codes::LINK_LIMIT, format!("At most {} public links", sh::MAX_LINKS_PER_USER)));
    }
    tracing::info!(link = %link.id, kind = %item.kind, "Files: public link created");
    Ok((StatusCode::CREATED, Json(link_entry(&link, Some(shared_entry(&item)), now))).into_response())
}

/// `DELETE /api/files/links/{link}`: revoke one of the user's links.
pub async fn revoke_link(Extension(session): Extension<SessionState>, services: AppServices, Path(link): Path<String>) -> Result<Response, AppError> {
    let owner = session.user_hash.clone();
    let now = now();
    let gone = server(&services.base(), move |c| {
        let l = sh::revoke_link(c, &owner, &link, now)?;
        if let Some(l) = &l {
            sh::log(c, &owner, Some(&l.id), None, "link_revoked", None, now);
        }
        Ok(l)
    })
    .await?;
    match gone {
        Some(l) => {
            tracing::info!(link = %l.id, "Files: public link revoked");
            Ok(Json(serde_json::json!({ "ok": true })).into_response())
        }
        None => Err(status(StatusCode::NOT_FOUND, codes::LINK_NOT_FOUND, "No such link")),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateShareBody {
    /// The other user's login (their address).
    pub login: String,
}

/// `POST /api/files/{id}/shares`: share an item read-only with another
/// user of this server.
pub async fn create_share(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Json(body): Json<CreateShareBody>,
) -> Result<Response, AppError> {
    if !services.config.files_sharing_on() {
        return Err(status(StatusCode::FORBIDDEN, codes::SHARING_DISABLED, "Sharing is off on this server"));
    }
    check_sharer(&services, &session).await?;
    let id = parse_id(&id)?;
    // One answer for a login that does not exist and one that cannot be
    // shared with (disabled, being deleted, on another mail server), and a
    // limit on such misses: the route is no way to list the server's users.
    let not_found = || status(StatusCode::NOT_FOUND, codes::SHARE_USER_NOT_FOUND, "You cannot share with that address on this server");
    if !lookup_misses::allowed(&session.user_hash) {
        return Err(status(StatusCode::TOO_MANY_REQUESTS, codes::SHARE_LOOKUP_LIMIT, "Too many addresses that could not be shared with; wait a few minutes"));
    }
    let login = body.login.trim().to_string();
    if login.is_empty() || login.len() > 320 {
        lookup_misses::note(&session.user_hash);
        return Err(not_found());
    }
    let item = run(&services.base(), &session, move |c| fdb::get_live(c, id)).await?;
    let found = server(&services.base(), move |c| sh::recipient(c, &login)).await?;
    let Some((recipient_hash, recipient_login)) = found else {
        lookup_misses::note(&session.user_hash);
        return Err(not_found());
    };
    if recipient_hash == session.user_hash {
        return Err(status(StatusCode::BAD_REQUEST, codes::SHARE_SELF, "That is you"));
    }
    let now = now();
    let share = Share {
        id: sh::new_id(),
        owner_hash: session.user_hash.clone(),
        owner_login: session.email.clone(),
        file_id: item.id,
        recipient_hash: recipient_hash.clone(),
        recipient_login,
        created_at: now,
        last_access_at: None,
    };
    let s = share.clone();
    let made = server(&services.base(), move |c| {
        let made = sh::create_share(c, &s)?;
        if let Created::New(n) = &made {
            sh::log(c, &n.owner_hash, None, Some(&n.id), "share_created", Some(&format!("file={} to={}", n.file_id, n.recipient_login)), now);
        }
        Ok(made)
    })
    .await?;
    let share = match made {
        Created::New(s) => {
            services.event_bus.publish(&recipient_hash, crate::realtime::events::MailEvent::FilesChanged { folders: vec![], ids: vec![] }).await;
            tracing::info!(share = %s.id, "Files: shared with a user");
            s
        }
        Created::Exists(s) => s,
        Created::Limit => return Err(status(StatusCode::CONFLICT, codes::SHARE_LIMIT, format!("At most {} shares", sh::MAX_SHARES_PER_USER))),
    };
    Ok((StatusCode::CREATED, Json(share_entry(&share, Some(shared_entry(&item))))).into_response())
}

/// `DELETE /api/files/shares/{share}`: the owner stops sharing, or the
/// recipient takes it off their list.
pub async fn remove_share(Extension(session): Extension<SessionState>, services: AppServices, Path(share): Path<String>) -> Result<Response, AppError> {
    let me = session.user_hash.clone();
    let now = now();
    let gone = server(&services.base(), move |c| {
        let s = sh::remove_share(c, &share, &me)?;
        if let Some(s) = &s {
            let by = if s.owner_hash == me { "owner" } else { "recipient" };
            sh::log(c, &s.owner_hash, None, Some(&s.id), "share_removed", Some(&format!("by={by}")), now);
        }
        Ok(s)
    })
    .await?;
    let Some(s) = gone else { return Err(status(StatusCode::NOT_FOUND, codes::SHARE_NOT_FOUND, "No such share")) };
    let other = if s.owner_hash == session.user_hash { &s.recipient_hash } else { &s.owner_hash };
    services.event_bus.publish(other, crate::realtime::events::MailEvent::FilesChanged { folders: vec![], ids: vec![] }).await;
    Ok(Json(serde_json::json!({ "ok": true })).into_response())
}

#[derive(Debug, Serialize)]
pub struct SharedByMeResponse {
    pub settings: SharingSettings,
    pub links: Vec<LinkEntry>,
    pub shares: Vec<ShareEntry>,
}

/// `GET /api/files/sharing`: every live link and share the user made, with
/// their items (none for an item gone or in the trash).
pub async fn shared_by_me(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let (links, shares) = views::shared_by_me(&services.base(), &session).await?;
    Ok(Json(SharedByMeResponse { settings: settings(&services), links, shares }).into_response())
}

// ---------------------------------------------------------------------------
// Shared with me
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SharedWithMeResponse {
    pub items: Vec<SharedWithMeEntry>,
}

/// `GET /api/files/shared-with-me`: what others shared with the user (live
/// items only).
pub async fn shared_with_me(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    if !services.config.files_sharing_on() {
        return Ok(Json(SharedWithMeResponse { items: vec![] }).into_response());
    }
    let items = views::shared_with_me(&services.base(), &session.user_hash).await?;
    Ok(Json(SharedWithMeResponse { items }).into_response())
}

fn share_not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::SHARE_NOT_FOUND, "No such share")
}

/// The recipient's share by id with its live root item.
async fn my_share(services: &AppServices, session: &SessionState, id: String) -> Result<(Share, FileRow), AppError> {
    if !services.config.files_sharing_on() {
        return Err(share_not_found());
    }
    let me = session.user_hash.clone();
    let share = server(&services.base(), move |c| sh::share_for_recipient(c, &id, &me)).await?.ok_or_else(share_not_found)?;
    let root = share_root(&services.base(), &share).await.ok_or_else(share_not_found)?;
    Ok((share, root))
}

#[derive(Debug, Deserialize, Default)]
pub struct SharedListQuery {
    /// A folder inside the share; absent: the share's own folder.
    pub folder: Option<i64>,
    #[serde(default)]
    pub file: Option<i64>,
    /// `1`: asked for by the preview (`routes::files_guest`). Only a hint
    /// for the page: the whole file went out all the same, so it is noted
    /// as a download whatever this says. Listed, not read.
    #[serde(default, rename = "view")]
    _view: Option<u8>,
}

/// How long a view of a file by a person outside Rave is not noted again
/// (the preview loads a file again as they step back and forth).
pub(crate) const VIEW_LOG_SECS: i64 = 600;

/// The detail of a file's entry in the owner's sharing log: who, which file.
fn file_detail(session: &SessionState, f: &FileRow) -> String {
    format!("{} file={} \"{}\"", session.email, f.id, f.name.replace('"', "'"))
}

/// A person outside Rave saw file `f` of the share without taking it: its
/// text or a preview made of it (PDF, JPEG, video; not a thumbnail). An
/// `external_preview` in the owner's log, at most once in
/// [`VIEW_LOG_SECS`] per file and person. Nothing for anyone else.
pub(crate) async fn log_view(services: &AppServices, session: &SessionState, share: &Share, f: &FileRow) {
    if !session.is_external() {
        return;
    }
    let (owner, sid, detail) = (share.owner_hash.clone(), share.id.clone(), file_detail(session, f));
    let _ = server(&services.base(), move |c| {
        if !sh::logged_since(c, &owner, &sid, "external_preview", &detail, now() - VIEW_LOG_SECS)? {
            sh::log(c, &owner, None, Some(&sid), "external_preview", Some(&detail), now());
        }
        Ok(())
    })
    .await;
}

#[derive(Debug, Serialize)]
pub struct SharedFolderResponse {
    pub owner: String,
    pub item: SharedEntry,
    /// From the shared folder down to the one listed.
    pub path: Vec<SharedCrumb>,
    pub items: Vec<SharedEntry>,
    pub total: i64,
}

/// A folder of a share (its root or one inside it): its path and items.
fn folder_listing(c: &rusqlite::Connection, root: i64, folder: i64) -> fdb::R<(Vec<SharedCrumb>, Vec<SharedEntry>, i64)> {
    let f = sh::within(c, root, folder)?;
    if !f.is_folder() {
        return Err(FilesError::NotFound);
    }
    let path = sh::crumbs_within(c, root, folder)?.into_iter().map(|(id, name)| SharedCrumb { id, name }).collect();
    let (rows, total) = fdb::list_children(c, Some(folder), fdb::Sort::Name, false, 0, PAGE)?;
    Ok((path, rows.iter().map(shared_entry).collect(), total))
}

/// `GET /api/files/shared-with-me/{share}[?folder=]`: a shared item; for a
/// folder its items (the first 500), for a folder inside it that one's.
pub async fn shared_folder(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<SharedListQuery>,
) -> Result<Response, AppError> {
    let (share, root) = my_share(&services, &session, id).await?;
    let (path, items, total) = if root.is_folder() {
        let folder = q.folder.unwrap_or(root.id);
        on_owner(&services.base(), &share.owner_hash, move |c| folder_listing(c, root.id, folder)).await.map_err(|_| share_not_found())?
    } else {
        (vec![SharedCrumb { id: root.id, name: root.name.clone() }], vec![], 0)
    };
    let sid = share.id.clone();
    let _ = server(&services.base(), move |c| sh::touch_share(c, &sid, now())).await;
    let owner = views::owner_as_seen(&services.base(), &session.user_hash, &share.owner_hash, &share.owner_login).await;
    Ok(Json(SharedFolderResponse { owner, item: shared_entry(&root), path, items, total }).into_response())
}

/// Whether a `Range` header only goes on with a download begun before: one
/// range from a byte after the first (`bytes=N-` or `bytes=N-M`, N > 0).
/// Anything else (no header, from the start, a suffix such as `bytes=-N`
/// that can be the whole file, several ranges, a spelling such as
/// `bytes=00-`) counts as a download of its own, so none goes unlogged.
pub(crate) fn continues_download(range: Option<&HeaderValue>) -> bool {
    let Some(spec) = range.and_then(|r| r.to_str().ok()).and_then(|r| r.trim().strip_prefix("bytes=")) else { return false };
    let Some((start, end)) = spec.split_once('-') else { return false };
    let start = start.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(start) && (end.trim().is_empty() || digits(end.trim())) && start.parse::<u64>().is_ok_and(|n| n > 0)
}

/// `GET /api/files/shared-with-me/{share}/content[?file=]`: a file of the
/// share (the shared file itself, or one inside the shared folder), as a
/// download.
pub async fn shared_content(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<SharedListQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (share, root) = my_share(&services, &session, id).await?;
    let file = q.file.unwrap_or(root.id);
    let (f, v) = on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root.id, file)?;
        let vid = f.current_version_id.ok_or(FilesError::NotFound)?;
        Ok((f.clone(), fdb::version(c, f.id, vid)?))
    })
    .await
    .map_err(|_| share_not_found())?;
    if f.is_folder() {
        return Err(share_not_found());
    }
    let store = owner_store(&services, &share.owner_hash).await.ok_or_else(crate::files::ops::storage_unavailable)?;
    let mut res = super::files::blob_response(&store.blob_path(&v.sha256), &f, headers.get(header::RANGE), "attachment").await?;
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    let sid = share.id.clone();
    // A person outside Rave's downloads are in the owner's sharing log (who
    // took which file when); a ranged request that goes on from the middle
    // is the same download. The file itself is a download also when their
    // page shows it (`view=1`): what the request says cannot make it less.
    let first = !continues_download(headers.get(header::RANGE));
    let download = (session.is_external() && first && res.status().is_success()).then(|| (share.owner_hash.clone(), file_detail(&session, &f)));
    let _ = server(&services.base(), move |c| {
        sh::touch_share(c, &sid, now())?;
        // Once per file and person in [`VIEW_LOG_SECS`]: their preview loads
        // the file again as they step back and forth.
        if let Some((owner, detail)) = download
            && !sh::logged_since(c, &owner, &sid, "external_download", &detail, now() - VIEW_LOG_SECS)?
        {
            sh::log(c, &owner, None, Some(&sid), "external_download", Some(&detail), now());
        }
        Ok(())
    })
    .await;
    Ok(res)
}

// ---------------------------------------------------------------------------
// Public links
// ---------------------------------------------------------------------------

fn not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::LINK_NOT_FOUND, "This link is not available")
}

/// `no-store`, `no-referrer`, `noindex` on every public answer.
pub fn public_headers(h: &mut HeaderMap) {
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow, noarchive"));
}

/// Middleware for the public routes and the page: [`public_headers`].
pub async fn public_layer(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    #[cfg(test)]
    if crate::routes::probe::passes(&req, "public_file") {
        return next.run(req).await;
    }
    let mut res = next.run(req).await;
    public_headers(res.headers_mut());
    res
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// The link a visit is for, while it may be used: public links on, the link
/// usable, its owner active, and its item live. Anything else: the one 404.
async fn usable_link(services: &AppServices, token: &str) -> Result<(Link, FileRow), AppError> {
    if !services.config.files_public_links_on() {
        return Err(not_found());
    }
    let token = token.to_string();
    let now = now();
    let found = server(&services.base(), move |c| {
        let Some(l) = sh::link_by_token(c, &token)? else { return Ok(None) };
        if !l.usable(now) || !sh::owner_active(c, &l.owner_hash)? || sh::on_custom_server(c, &l.owner_hash)? {
            return Ok(None);
        }
        Ok(Some(l))
    })
    .await?;
    let link = found.ok_or_else(not_found)?;
    if services.db_pool_manager.gate().is_deleted(&link.owner_hash) {
        return Err(not_found());
    }
    let id = link.file_id;
    let root = on_owner(&services.base(), &link.owner_hash, move |c| fdb::get_live(c, id)).await.map_err(|_| not_found())?;
    Ok((link, root))
}

/// Whether the visitor has opened the link's password (or it has none).
fn unlocked(link: &Link, headers: &HeaderMap, now: i64) -> bool {
    match &link.password_hash {
        None => true,
        Some(h) => cookie(headers, &sh::unlock_cookie_name(&link.id)).is_some_and(|v| sh::unlock_ok(h, &link.id, v, now)),
    }
}

fn password_required() -> AppError {
    status(StatusCode::UNAUTHORIZED, "LINK_PASSWORD_REQUIRED", "This link needs its password")
}

/// What the public page shows.
#[derive(Debug, Serialize)]
pub struct PublicLinkResponse {
    /// Ask for the password first: nothing else is told.
    pub password_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<SharedEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Who shared it (their address).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// A download limit is set: previews are not offered (each would be a download).
    pub limited: bool,
    /// For a folder: from it down to the folder listed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<SharedCrumb>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SharedEntry>,
    pub total: i64,
}

#[derive(Debug, Deserialize, Default)]
pub struct PublicQuery {
    pub folder: Option<i64>,
    pub file: Option<i64>,
}

/// `GET /api/public/files/{token}[?folder=]`: the shared item; a folder's
/// items. With a password and no unlock: only `password_required`.
pub async fn public_get(services: AppServices, Path(token): Path<String>, Query(q): Query<PublicQuery>, headers: HeaderMap) -> Result<Response, AppError> {
    let (link, root) = usable_link(&services, &token).await?;
    let now = now();
    if !unlocked(&link, &headers, now) {
        let locked = link.locked(now);
        return Ok(Json(serde_json::json!({ "password_required": true, "locked": locked })).into_response());
    }
    let (path, items, total) = if root.is_folder() {
        let folder = q.folder.unwrap_or(root.id);
        on_owner(&services.base(), &link.owner_hash, move |c| folder_listing(c, root.id, folder)).await.map_err(|_| not_found())?
    } else {
        (vec![], vec![], 0)
    };
    let l = link.clone();
    let _ = server(&services.base(), move |c| {
        if sh::touch_link(c, &l, now)? {
            sh::log(c, &l.owner_hash, Some(&l.id), None, "link_opened", None, now);
        }
        Ok(())
    })
    .await;
    Ok(Json(PublicLinkResponse {
        password_required: false,
        item: Some(shared_entry(&root)),
        expires_at: link.expires_at,
        owner: Some(link.owner_login.clone()),
        limited: link.max_downloads.is_some(),
        path,
        items,
        total,
    })
    .into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnlockBody {
    pub password: String,
}

/// `POST /api/public/files/{token}/unlock`: the password; when right, a
/// cookie for this link's paths only (HttpOnly, SameSite=Strict) for
/// [`sh::UNLOCK_SECS`]. Every ten wrong ones in a row lock the link, the
/// first time for 15 min, then for an hour each time ([`sh::LOCK_STEPS`]).
pub async fn public_unlock(
    services: AppServices,
    super::FromTrustedProxy(trusted): super::FromTrustedProxy,
    checks: crate::files::password_checks::Checks,
    Path(token): Path<String>,
    headers: HeaderMap,
    Json(body): Json<UnlockBody>,
) -> Result<Response, AppError> {
    let (link, _) = usable_link(&services, &token).await?;
    let now = now();
    let Some(hash) = link.password_hash.clone() else { return Ok(StatusCode::NO_CONTENT.into_response()) };
    let locked = || status(StatusCode::TOO_MANY_REQUESTS, codes::LINK_LOCKED, "Too many wrong passwords; try again later");
    if link.locked(now) {
        return Err(locked());
    }
    // Few password checks at once on the whole server (each is Argon2id:
    // memory and CPU, `files::password_checks`); a request that cannot get
    // its turn soon is refused, before its attempt is counted.
    let Ok(turn) = checks.0.turn().await else {
        return Ok(crate::files::password_checks::busy_response(codes::LINK_BUSY));
    };
    // Counted before it is checked: guesses sent together cannot all pass
    // the lock.
    let id = link.id.clone();
    let attempt = server(&services.base(), move |c| sh::unlock_attempt(c, &id, now)).await?;
    let sh::Attempt::Counted { locks } = attempt else { return Err(locked()) };
    let pw = body.password;
    let h = hash.clone();
    let right = pw.len() <= sh::MAX_PASSWORD && turn.run(move || sh::verify_password(&h, &pw)).await.unwrap_or(false);
    let id = link.id.clone();
    let owner = link.owner_hash.clone();
    if !right {
        server(&services.base(), move |c| {
            sh::log(c, &owner, Some(&id), None, if locks { "link_locked" } else { "link_unlock_failed" }, None, now);
            Ok(())
        })
        .await?;
        if locks {
            tracing::warn!(link = %link.id, "Files: a public link was locked after wrong passwords");
            return Err(locked());
        }
        return Err(status(StatusCode::FORBIDDEN, codes::LINK_WRONG_PASSWORD, "Wrong password"));
    }
    server(&services.base(), move |c| sh::unlock_succeeded(c, &id)).await?;
    let exp = sh::unlock_until(&link, now);
    let base = services.config.base_path.as_deref().unwrap_or("").trim_end_matches('/');
    let secure = if super::secure_cookies(&services.config, trusted, &headers) { "; Secure" } else { "" };
    let cookie = format!(
        "{}={}; Path={base}/api/public/files/{token}; Max-Age={}; HttpOnly; SameSite=Strict{secure}",
        sh::unlock_cookie_name(&link.id),
        sh::unlock_value(&hash, &link.id, exp),
        exp - now
    );
    let mut res = StatusCode::NO_CONTENT.into_response();
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(res)
}

/// The file a public request is for: the shared file, or `file` inside the
/// shared folder; with its current version.
async fn public_file(services: &AppServices, token: &str, file: Option<i64>, headers: &HeaderMap) -> Result<(Link, FileRow, fdb::VersionRow), AppError> {
    let (link, root) = usable_link(services, token).await?;
    if !unlocked(&link, headers, now()) {
        return Err(password_required());
    }
    let file = file.unwrap_or(root.id);
    let (f, v) = on_owner(&services.base(), &link.owner_hash, move |c| {
        let f = sh::within(c, root.id, file)?;
        let vid = f.current_version_id.ok_or(FilesError::NotFound)?;
        Ok((f.clone(), fdb::version(c, f.id, vid)?))
    })
    .await
    .map_err(|_| not_found())?;
    if f.is_folder() {
        return Err(not_found());
    }
    Ok((link, f, v))
}

/// Whether a request's `Range` starts at the beginning (or there is none):
/// such a request is counted as a download.
fn from_the_start(range: Option<&HeaderValue>) -> bool {
    range.and_then(|r| r.to_str().ok()).is_none_or(|r| {
        r.trim().strip_prefix("bytes=").is_some_and(|spec| spec.trim_start().starts_with("0-"))
    })
}

/// `GET /api/public/files/{token}/content[?file=]`: the bytes, always as a
/// download. Counted (and refused past the limit) once the content is
/// found, and only for a GET that starts at the beginning (a HEAD, which a
/// download manager or a mail gateway may send first, is not a download);
/// with a limit, `Range` is not honoured, so parts cannot get around it.
pub async fn public_content(
    services: AppServices,
    method: axum::http::Method,
    Path(token): Path<String>,
    Query(q): Query<PublicQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (link, f, v) = public_file(&services, &token, q.file, &headers).await?;
    let range = if link.max_downloads.is_some() { None } else { headers.get(header::RANGE) };
    let store = owner_store(&services, &link.owner_hash).await.ok_or_else(not_found)?;
    let mut res = super::files::blob_response(&store.blob_path(&v.sha256), &f, range, "attachment").await?;
    if method == axum::http::Method::GET && from_the_start(range) && res.status().is_success() {
        let now = now();
        let l = link.clone();
        let fid = f.id;
        let counted = server(&services.base(), move |c| {
            let ok = sh::count_download(c, &l.id, now)?;
            if ok {
                sh::log(c, &l.owner_hash, Some(&l.id), None, "link_downloaded", Some(&format!("file={fid}")), now);
            }
            Ok(ok)
        })
        .await?;
        if !counted {
            return Err(not_found());
        }
    }
    public_headers(res.headers_mut());
    Ok(res)
}

/// `GET /api/public/files/{token}/preview[?file=]`: a PNG, JPEG, GIF or
/// WebP picture for the page's `<img>` (by its type and its first bytes),
/// `inline` and sandboxed. Anything else, and any link with a download
/// limit: 404.
pub async fn public_preview(services: AppServices, Path(token): Path<String>, Query(q): Query<PublicQuery>, headers: HeaderMap) -> Result<Response, AppError> {
    let (link, f, v) = public_file(&services, &token, q.file, &headers).await?;
    if link.max_downloads.is_some() {
        return Err(not_found());
    }
    let store = owner_store(&services, &link.owner_hash).await.ok_or_else(not_found)?;
    let path = store.blob_path(&v.sha256);
    let head = {
        use tokio::io::AsyncReadExt;
        let mut buf = [0u8; 16];
        let n = match tokio::fs::File::open(&path).await {
            Ok(mut file) => file.read(&mut buf).await.unwrap_or(0),
            Err(_) => 0,
        };
        buf[..n].to_vec()
    };
    if !sh::inline_picture(&f.mime, &head) {
        return Err(not_found());
    }
    let mut res = super::files::blob_response(&path, &f, None, "inline").await?;
    public_headers(res.headers_mut());
    Ok(res)
}

/// This module's routes (`routes::registry`): signed in, with CSRF, and 404 FILES_DISABLED unless FILES_ENABLED (`files::guard`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        // Sharing (#118): public links, shares with users, Shared with me.
        .route("/files/sharing", get(shared_by_me))
        .route("/files/shared-with-me", get(shared_with_me))
        .route("/files/shared-with-me/{share}", get(shared_folder))
        .route("/files/shared-with-me/{share}/content", get(shared_content))
        .route("/files/links/{link}", axum::routing::delete(revoke_link))
        .route("/files/shares/{share}", axum::routing::delete(remove_share))
        .route("/files/{id}/sharing", get(item_sharing))
        .route("/files/{id}/links", post(create_link))
        .route("/files/{id}/shares", post(create_share))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed()
}

/// Public links to files (#118, `routes::registry`): no session, so limited
/// per address; the password more (as sign-in). The unlock is a POST with
/// the CSRF header. Every answer is no-store, no-referrer and noindex.
pub(crate) fn public_routes(limits: &crate::routes::RateLimits) -> crate::routes::Routes {
    use std::time::Duration;

    use axum::middleware;
    use axum::routing::{get, post};
    use tower_governor::GovernorLayer;

    use crate::auth::csrf::csrf_protection;
    use crate::routes::Routes;

    Routes::new()
        .route("/public/files/{token}", get(public_get))
        .route("/public/files/{token}/content", get(public_content))
        .route("/public/files/{token}/preview", get(public_preview))
        .layer(GovernorLayer::new(limits.config(Duration::from_millis(500), 60)))
        .merge(
            Routes::new()
                .route("/public/files/{token}/unlock", post(public_unlock))
                .layer(middleware::from_fn(csrf_protection))
                .layer(GovernorLayer::new(limits.config(Duration::from_secs(12), 5))),
        )
        .layer(middleware::from_fn(public_layer))
}
