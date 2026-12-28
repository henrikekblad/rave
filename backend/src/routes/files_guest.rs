//! What the recipient of a share sees inside it beyond the plain list
//! (`routes::files_share`): people outside Rave's page (`/guest`), for any
//! recipient. All read-only, see docs/files.md "People outside Rave".
//!
//! - `GET .../items[?folder=&sort=&desc=]`: a folder of the share, sorted,
//!   with each file's document fields (when the share shows them).
//! - `GET .../details?file=`: one item's details: document fields with the
//!   custom fields (never notes), versions and when the current one was made.
//! - `GET .../text?file=`: the text the owner's Files search read from a file.
//! - `GET .../payment?file=`: the payment details found in a file, read-only,
//!   while the share shows document fields.
//! - `GET .../search?q=&from=&to=&correspondent=&type=&tag=&sort=&desc=`:
//!   names and the Files index text (OCR included), with snippets; `filters`
//!   lists the correspondents and document types to filter on.
//! - `GET .../zip?files=1,2|folder=`: what they picked (or a folder) as one
//!   zip, made while it is sent; `&check=1` says what it would hold first.
//! - `GET .../preview.pdf|preview.jpg|video.mp4|thumb?file=`: the previews
//!   Files makes for its owner (office files as PDF, HEIC/PSD/JPEG 2000 as
//!   JPEG, videos the browser cannot play, thumbnails), the same code and
//!   headers. The file itself is `.../content?file=&view=1` (`files_share`).
//! - Their own sessions (people outside Rave only): `GET /external/sessions`,
//!   `DELETE /external/sessions/{id}`, `POST /external/sessions/sign-out-others`.
//!
//! The scope: every handler starts from the recipient's own live share
//! (`files_external::recipient_share`: theirs, sharing on, its owner active,
//! its item live), and reads the owner's Files only through it: an id from
//! the request is taken only when the item is the share's or below it and
//! nothing on the way is in the trash (`files::sharing::within`); search
//! and zips start from the share's live items (`fdb::subtree_live`) and the
//! request has no operators (no `in:`, `tag:` or saved views): its words
//! are only words, its filters only the ones below, and only tags the share
//! lets them set. Document fields go out (and are filtered and sorted on)
//! only while the share shows them.

use std::collections::{HashMap, HashSet};
use std::io::Write;

use axum::extract::{Path, Query};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use super::files_external::{recipient_share, signed_in};
use super::files_share::{SharedCrumb, owner_store};
use crate::auth::external_scope::ExternalSessionId;
use crate::auth::session::SessionState;
use crate::db::tags::MessageTag;
use crate::error::{AppError, codes};
use crate::files::db::{self as fdb, FileRow, FilesError, VersionRow};
use crate::files::docs::{self, store as dstore};
use crate::files::external as ext;
use crate::files::ops::status;
use crate::files::share_views::{SharedEntry, on_owner, server, shared_entry};
use crate::files::sharing::{self as sh, Share};
use crate::files::store::Store;
use crate::files::{names, now, query};

/// Most items in a listing, in search results and in a share's whole tree
/// (what search and zips look at).
const PAGE: u32 = 500;
const MAX_RESULTS: usize = 200;
const MAX_TREE: u32 = 20_000;

/// Most files and bytes in one zip, and most items picked for one.
pub const ZIP_MAX_FILES: usize = 5_000;
pub const ZIP_MAX_BYTES: i64 = 4 * 1024 * 1024 * 1024;
const ZIP_MAX_PICKED: usize = 500;

fn share_not_found() -> AppError {
    status(StatusCode::NOT_FOUND, crate::routes::files_share::codes::SHARE_NOT_FOUND, "No such share")
}

fn bad_input(why: &str) -> AppError {
    status(StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_INPUT, why.to_string())
}

fn doc_err(e: dstore::DocError) -> FilesError {
    crate::files::ops::doc_db_error(e)
}

/// The heavier reads of a share (search, its filters, zips and their
/// check, payment details) each recipient session may make: a burst of
/// [`HEAVY_BURST`], then [`HEAVY_PER_SECOND`] a second.
static HEAVY: std::sync::LazyLock<governor::DefaultKeyedRateLimiter<String>> = std::sync::LazyLock::new(|| {
    let rate = std::num::NonZeroU32::new(HEAVY_PER_SECOND).expect("not zero");
    let burst = std::num::NonZeroU32::new(HEAVY_BURST).expect("not zero");
    governor::RateLimiter::keyed(governor::Quota::per_second(rate).allow_burst(burst))
});
const HEAVY_BURST: u32 = 60;
const HEAVY_PER_SECOND: u32 = 2;

/// A turn for one of the heavier reads, or 429 `RATE_LIMITED`.
fn heavy_turn(session: &SessionState) -> Result<(), AppError> {
    if HEAVY.len() > 10_000 {
        HEAVY.retain_recent();
    }
    // One session: the login, its account id and when it was signed in.
    let key = format!("{}\n{}\n{}", session.email.to_lowercase(), session.account_id, session.created_at);
    HEAVY.check_key(&key).map_err(|_| status(StatusCode::TOO_MANY_REQUESTS, codes::RATE_LIMITED, "Too many searches or zips at once; wait a moment"))
}

/// The share (theirs, live) with its item and whether it shows document fields.
async fn the_share(services: &AppServices, session: &SessionState, id: String) -> Result<(Share, FileRow, bool), AppError> {
    let (share, root) = recipient_share(services, session, id).await?;
    let sid = share.id.clone();
    let shown = server(&services.base(), move |c| ext::fields_shown(c, &sid)).await?;
    Ok((share, root, shown))
}

/// A file of the share (not a folder) with its current version.
async fn item_in(services: &AppServices, share: &Share, root: &FileRow, file: i64) -> Result<(FileRow, VersionRow), AppError> {
    let root = root.id;
    on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root, file)?;
        if f.is_folder() {
            return Err(FilesError::NotFound);
        }
        let vid = f.current_version_id.ok_or(FilesError::NotFound)?;
        let v = fdb::version(c, f.id, vid)?;
        Ok((f, v))
    })
    .await
    .map_err(|_| share_not_found())
}

async fn store_of(services: &AppServices, share: &Share) -> Result<Store, AppError> {
    owner_store(&services.base(), &share.owner_hash).await.ok_or_else(crate::files::ops::storage_unavailable)
}

/// A file's document fields as the recipient sees them (no ids, no notes).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct GuestDocument {
    /// `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correspondent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asn: Option<i64>,
}

fn guest_document(s: dstore::DocSummary) -> Option<GuestDocument> {
    let d = GuestDocument { date: s.date, correspondent: s.correspondent, doc_type: s.doc_type, asn: s.asn };
    (d != GuestDocument::default()).then_some(d)
}

/// An item in their lists.
#[derive(Debug, Clone, Serialize)]
pub struct GuestItem {
    #[serde(flatten)]
    pub entry: SharedEntry,
    /// Changes with each new version (the thumbnail's address).
    pub etag: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<GuestDocument>,
    /// Search: the folders it is in, from the share's item down (`/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_highlights: Option<Vec<[u32; 2]>>,
    /// A document's pages, when counted (`crate::files::pages`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<i64>,
}

fn guest_item(f: &FileRow, document: Option<GuestDocument>) -> GuestItem {
    GuestItem { entry: shared_entry(f), etag: f.etag.clone(), created_at: f.created_at, document, path: None, snippet: None, snippet_highlights: None, pages: None }
}

/// Each item's page count, where it has one.
fn add_pages(c: &rusqlite::Connection, items: &mut [GuestItem]) -> fdb::R<()> {
    let mut pages = fdb::pages_of(c, &items.iter().map(|i| i.entry.id).collect::<Vec<_>>())?;
    for it in items.iter_mut() {
        it.pages = pages.remove(&it.entry.id);
    }
    Ok(())
}

/// The document fields of `ids` (none when the share does not show them).
fn documents(c: &rusqlite::Connection, ids: &[i64], shown: bool) -> fdb::R<HashMap<i64, GuestDocument>> {
    if !shown || ids.is_empty() {
        return Ok(HashMap::new());
    }
    let all = dstore::summaries(c, ids).map_err(doc_err)?;
    Ok(all.into_iter().filter_map(|(id, s)| guest_document(s).map(|d| (id, d))).collect())
}

/// `sort` of their lists: name, modified, date (the document date, else the
/// last change; the last change when the share hides document fields), size,
/// type (as the Files list's header offers it).
fn sort_of(sort: Option<&str>, shown: bool) -> Result<fdb::Sort, AppError> {
    match sort.unwrap_or("name") {
        "name" => Ok(fdb::Sort::Name),
        "modified" => Ok(fdb::Sort::Modified),
        "date" if shown => Ok(fdb::Sort::Date),
        "date" => Ok(fdb::Sort::Modified),
        "size" => Ok(fdb::Sort::Size),
        "type" => Ok(fdb::Sort::Type),
        _ => Err(bad_input("sort is name, modified, date, size or type")),
    }
}

// ---------------------------------------------------------------------------
// The list and the details
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ItemsQuery {
    pub folder: Option<i64>,
    pub sort: Option<String>,
    #[serde(default)]
    pub desc: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct ItemsResponse {
    /// From the shared item down to the folder listed.
    pub path: Vec<SharedCrumb>,
    pub items: Vec<GuestItem>,
    pub total: i64,
    /// The share shows document fields.
    pub fields: bool,
}

/// `GET /api/files/shared-with-me/{share}/items[?folder=&sort=&desc=1]`: a
/// folder of the share (its own one by default; a shared file: itself).
pub async fn items(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<ItemsQuery>,
) -> Result<Response, AppError> {
    let (share, root, shown) = the_share(&services, &session, id).await?;
    let sort = sort_of(q.sort.as_deref(), shown)?;
    let desc = q.desc == Some(1);
    let folder = q.folder.unwrap_or(root.id);
    let (path, items, total) = on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root.id, folder)?;
        let path = sh::crumbs_within(c, root.id, folder)?.into_iter().map(|(id, name)| SharedCrumb { id, name }).collect();
        let (rows, total) = if f.is_folder() { fdb::list_children(c, Some(f.id), sort, desc, 0, PAGE)? } else { (vec![f], 1) };
        let mut docs = documents(c, &rows.iter().map(|r| r.id).collect::<Vec<_>>(), shown)?;
        let mut items = rows.iter().map(|r| guest_item(r, docs.remove(&r.id))).collect::<Vec<_>>();
        add_pages(c, &mut items)?;
        Ok((path, items, total))
    })
    .await
    .map_err(|_| share_not_found())?;
    let sid = share.id.clone();
    let _ = server(&services.base(), move |c| sh::touch_share(c, &sid, now())).await;
    Ok(Json(ItemsResponse { path, items, total, fields: shown }).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileQuery {
    pub file: i64,
    /// `thumb`: the etag the list gave (the answer may then be cached for good).
    #[serde(default)]
    pub v: Option<String>,
    /// The account the web app's links name (`apiLinkUrl`: an `<img>`, the
    /// viewer and downloads send no headers), read by the session check
    /// (`auth::middleware`), not here. Listed, as unknown fields are refused:
    /// without it every preview, thumbnail and zip link was a 400.
    #[serde(default, rename = "account_id")]
    _account_id: Option<String>,
}

/// A custom field's value as the recipient sees it.
#[derive(Debug, Clone, Serialize)]
pub struct GuestField {
    pub name: String,
    /// As `DocFieldValue.kind`.
    pub kind: String,
    pub value: String,
    pub currency: String,
}

#[derive(Debug, Serialize)]
pub struct DetailsResponse {
    pub item: GuestItem,
    /// The share shows document fields; `fields` and `item.document` are
    /// empty when it does not.
    pub fields_shown: bool,
    pub fields: Vec<GuestField>,
    /// How many versions the file has, and when the current one was made.
    pub versions: usize,
    pub version_at: Option<i64>,
}

/// `GET /api/files/shared-with-me/{share}/details?file=`: one item's details.
pub async fn details(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    let (share, root, shown) = the_share(&services, &session, id).await?;
    let file = q.file;
    let resp = on_owner(&services.base(), &share.owner_hash, move |c| {
        let f = sh::within(c, root.id, file)?;
        let versions = if f.is_folder() { vec![] } else { fdb::versions(c, f.id)? };
        let version_at = versions.iter().find(|v| Some(v.id) == f.current_version_id).map(|v| v.created_at);
        let mut docs = documents(c, &[f.id], shown)?;
        let fields = if shown && !f.is_folder() {
            dstore::values(c, f.id).map_err(doc_err)?.into_iter().map(|v| GuestField { name: v.name, kind: v.kind, value: v.value, currency: v.currency }).collect()
        } else {
            vec![]
        };
        let mut item = [guest_item(&f, docs.remove(&f.id))];
        add_pages(c, &mut item)?;
        let [item] = item;
        Ok(DetailsResponse { item, fields_shown: shown, fields, versions: versions.len(), version_at })
    })
    .await
    .map_err(|_| share_not_found())?;
    Ok(Json(resp).into_response())
}

/// `GET /api/files/shared-with-me/{share}/text?file=`: the text the owner's
/// Files search read from a file of the share (what their search already
/// looks in), for the *Text* section of its details: the owner's
/// `GET /api/files/{id}/text`, through the share.
pub async fn text(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    let (share, root, _) = the_share(&services, &session, id).await?;
    let (f, v) = item_in(&services, &share, &root, q.file).await?;
    let text = super::files_text::text_of(&services.base(), &share.owner_hash, &f, &v).await;
    super::files_share::log_view(&services.base(), &session, &share, &f).await;
    Ok(Json(text).into_response())
}

/// `GET /api/files/shared-with-me/{share}/payment?file=`: the payment
/// details found in a file of the share (due date, amount, account,
/// reference, payee; `files::docs::payment::found`), as the owner's
/// *Payment* section shows them, read-only: only while the share shows
/// document fields (else 404). Found and kept as for the owner's own look
/// (in the owner's `user_meta`); never written to the file's fields, and
/// without what the owner's fields hold.
pub async fn payment(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    use crate::files::docs::payment;
    // Reading a file's QR codes the first time is work: as search.
    heavy_turn(&session)?;
    let (share, root, shown) = the_share(&services, &session, id).await?;
    if !shown {
        return Err(status(StatusCode::NOT_FOUND, super::files_docs::codes::NOT_FOUND, "This share does not show document fields"));
    }
    let (f, _) = item_in(&services, &share, &root, q.file).await?;
    let (engine, owner, fid) = (services.search_engine.clone(), share.owner_hash.clone(), f.id);
    let text = if engine.has_files_index(&owner) {
        tokio::task::spawn_blocking(move || engine.open_files_index(&owner).ok().and_then(|ix| ix.get(fid)).map(|d| d.text)).await.ok().flatten().unwrap_or_default()
    } else {
        String::new()
    };
    let found = payment::run::details(&services.config, &services.db_pool_manager, &share.owner_hash, f.id, text)
        .await
        .map_err(super::files_docs::doc_error)?;
    let mut found = found.unwrap_or_else(|| payment::found::PaymentDetails::none(f.id));
    for item in &mut found.items {
        item.saved = false;
        item.other = None;
    }
    Ok(Json(found).into_response())
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SearchQuery {
    /// Words, nothing else: each must be in the name or the text.
    #[serde(default)]
    pub q: String,
    /// The document date (else the last change) from, to: `YYYY-MM-DD`.
    pub from: Option<String>,
    pub to: Option<String>,
    pub correspondent: Option<String>,
    #[serde(rename = "type")]
    pub doc_type: Option<String>,
    /// One of the tags the share lets them set (its id).
    pub tag: Option<String>,
    pub sort: Option<String>,
    #[serde(default)]
    pub desc: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct SearchResponse {
    pub items: Vec<GuestItem>,
    pub total: usize,
    pub fields: bool,
}

/// A day `YYYY-MM-DD` as seconds at 00:00 UTC.
fn day(s: &str) -> Result<i64, AppError> {
    chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|d| d.and_utc().timestamp())
        .ok_or_else(|| bad_input("Dates are YYYY-MM-DD"))
}

/// The search as `crate::files::query` runs it: built here from the fields
/// above, never parsed from what they typed (their words stay words).
fn build_query(q: &SearchQuery, shown: bool, allowed_tags: &[String]) -> Result<query::FileQuery, AppError> {
    let words = q.q.to_lowercase().split_whitespace().take(20).map(|w| w.chars().take(100).collect()).collect();
    let mut fq = query::FileQuery { words, ..Default::default() };
    if let Some(f) = q.from.as_deref().filter(|s| !s.is_empty()) {
        fq.after = Some(day(f)?);
    }
    if let Some(t) = q.to.as_deref().filter(|s| !s.is_empty()) {
        fq.before = Some(day(t)? + 86_400);
    }
    let correspondent = q.correspondent.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let doc_type = q.doc_type.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if !shown && (correspondent.is_some() || doc_type.is_some()) {
        return Err(bad_input("This share does not show document fields"));
    }
    if let Some(c) = correspondent {
        fq.correspondents.push(c.to_lowercase());
    }
    if let Some(t) = doc_type {
        fq.doc_types.push(t.to_lowercase());
    }
    if let Some(t) = q.tag.as_deref().filter(|s| !s.is_empty()) {
        if !allowed_tags.iter().any(|a| a == t) {
            return Err(bad_input("That tag is not one of this share's"));
        }
        fq.tags.push(t.to_lowercase());
    }
    Ok(fq)
}

/// The live items of `top` and below with the folder path of each below
/// `top` (`a/b`, empty right inside it).
fn tree(c: &rusqlite::Connection, top: &FileRow) -> fdb::R<(Vec<FileRow>, HashMap<i64, String>)> {
    let rows = fdb::subtree_live(c, top.id, MAX_TREE)?;
    let paths = paths_below(&rows, top.id);
    Ok((rows, paths))
}

/// The folder path of each of `rows` below `top` (not included), through
/// items of `rows` only.
fn paths_below(rows: &[FileRow], top: i64) -> HashMap<i64, String> {
    let by_id: HashMap<i64, &FileRow> = rows.iter().map(|r| (r.id, r)).collect();
    let mut paths: HashMap<i64, String> = HashMap::new();
    for r in rows {
        let mut parts = Vec::new();
        let mut at = r.parent_id;
        while let Some(p) = at {
            if p == top || parts.len() > 256 {
                break;
            }
            let Some(f) = by_id.get(&p) else { break };
            parts.push(f.name.clone());
            at = f.parent_id;
        }
        parts.reverse();
        paths.insert(r.id, parts.join("/"));
    }
    paths
}

/// `GET /api/files/shared-with-me/{share}/search`: items of the share
/// (anywhere in it) whose name or text has every word, filtered; name
/// matches first, then text matches, best first, unless sorted.
pub async fn search(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<SearchQuery>,
) -> Result<Response, AppError> {
    heavy_turn(&session)?;
    let (share, root, shown) = the_share(&services, &session, id).await?;
    let sid = share.id.clone();
    let allowed = server(&services.base(), move |c| ext::share_tags(c, &sid)).await?;
    let fq = build_query(&q, shown, &allowed)?;
    let sort = q.sort.as_deref().map(|s| sort_of(Some(s), shown)).transpose()?;
    let desc = q.desc == Some(1);
    let top = root.clone();
    let (rows, paths) = on_owner(&services.base(), &share.owner_hash, move |c| tree(c, &top)).await.map_err(|_| share_not_found())?;
    let within: HashSet<i64> = rows.iter().map(|r| r.id).collect();
    let hits = if fq.words.is_empty() { HashMap::new() } else { crate::files::ops::text_hits_within(&services.base(), &share.owner_hash, &fq.words, &within).await };
    let allowed_set: HashSet<String> = allowed.into_iter().collect();
    let shared_root = root.id;
    let words = fq.words.clone();
    let (mut items, total, text_ids) = on_owner(&services.base(), &share.owner_hash, move |c| {
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        // Only the tags they may set count, matched by id.
        let mut tags: HashMap<i64, Vec<MessageTag>> = if allowed_set.is_empty() { HashMap::new() } else { fdb::tags_of(c, &ids)? };
        for ts in tags.values_mut() {
            ts.retain(|t| allowed_set.contains(&t.id));
            for t in ts.iter_mut() {
                t.name = t.id.clone();
            }
        }
        let all_docs = if shown { docs::docs_of(c, &ids).map_err(doc_err)? } else { HashMap::new() };
        let mut found: Vec<(Option<f32>, FileRow)> = rows
            .into_iter()
            // The shared folder itself is not a result (a shared file is).
            .filter(|f| !(f.id == shared_root && f.is_folder()))
            .filter(|f| {
                let doc = all_docs.get(&f.id);
                let path = paths.get(&f.id).map(|p| p.to_lowercase()).unwrap_or_default();
                fq.matches_filters(&query::Candidate {
                    name: &f.name,
                    mime: &f.mime,
                    size: f.size.max(0) as u64,
                    time: doc.and_then(|d| d.date).unwrap_or(f.modified_at),
                    added: f.created_at,
                    modified: f.modified_at,
                    folder: f.is_folder(),
                    path: &path,
                    tags: tags.get(&f.id).map(Vec::as_slice).unwrap_or_default(),
                    from: None,
                    doc,
                })
            })
            .filter_map(|f| if fq.name_has_words(&f.name) { Some((None, f)) } else { hits.get(&f.id).map(|s| (Some(*s), f)) })
            .collect();
        let date = |f: &FileRow| all_docs.get(&f.id).and_then(|d| d.date).unwrap_or(f.modified_at);
        let name = |a: &FileRow, b: &FileRow| names::name_key(&a.name).cmp(&names::name_key(&b.name)).then(a.id.cmp(&b.id));
        match sort {
            Some(s) => found.sort_by(|(_, a), (_, b)| {
                let o = match s {
                    fdb::Sort::Modified => a.modified_at.cmp(&b.modified_at).then_with(|| name(a, b)),
                    fdb::Sort::Date => date(a).cmp(&date(b)).then_with(|| name(a, b)),
                    fdb::Sort::Size => a.size.cmp(&b.size).then_with(|| name(a, b)),
                    fdb::Sort::Type => a.is_folder().cmp(&b.is_folder()).reverse().then(a.mime.cmp(&b.mime)).then_with(|| name(a, b)),
                    fdb::Sort::Name => name(a, b),
                };
                if desc { o.reverse() } else { o }
            }),
            None => found.sort_by(|(ra, a), (rb, b)| match (ra, rb) {
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(x), Some(y)) if x != y => y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal),
                _ => b.modified_at.cmp(&a.modified_at).then(b.id.cmp(&a.id)),
            }),
        }
        let total = found.len();
        found.truncate(MAX_RESULTS);
        let page_ids: Vec<i64> = found.iter().map(|(_, f)| f.id).collect();
        let mut docs = documents(c, &page_ids, shown)?;
        let text_ids: Vec<i64> = found.iter().filter(|(_, f)| hits.contains_key(&f.id)).map(|(_, f)| f.id).collect();
        let mut items = found
            .into_iter()
            .map(|(_, f)| GuestItem { path: Some(paths.get(&f.id).cloned().unwrap_or_default()), ..guest_item(&f, docs.remove(&f.id)) })
            .collect::<Vec<_>>();
        add_pages(c, &mut items)?;
        Ok((items, total, text_ids))
    })
    .await
    .map_err(|_| share_not_found())?;
    let snippets = crate::files::ops::snippets_of(&services.base(), &share.owner_hash, &words, text_ids).await;
    for it in &mut items {
        if let Some((s, h)) = snippets.get(&it.entry.id) {
            it.snippet = Some(s.clone());
            it.snippet_highlights = Some(h.clone());
        }
    }
    Ok(Json(SearchResponse { items, total, fields: shown }).into_response())
}

#[derive(Debug, Serialize)]
pub struct FiltersResponse {
    pub fields: bool,
    /// The correspondents and document types of the share's files (none
    /// when it does not show document fields).
    pub correspondents: Vec<String>,
    pub types: Vec<String>,
}

/// `GET /api/files/shared-with-me/{share}/filters`: what search can filter on.
pub async fn filters(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    heavy_turn(&session)?;
    let (share, root, shown) = the_share(&services, &session, id).await?;
    if !shown {
        return Ok(Json(FiltersResponse { fields: false, correspondents: vec![], types: vec![] }).into_response());
    }
    let (correspondents, types) = on_owner(&services.base(), &share.owner_hash, move |c| {
        let ids: Vec<i64> = fdb::subtree_live(c, root.id, MAX_TREE)?.into_iter().filter(|f| !f.is_folder()).map(|f| f.id).collect();
        let docs = documents(c, &ids, true)?;
        let mut cs: Vec<String> = docs.values().filter_map(|d| d.correspondent.clone()).collect();
        let mut ts: Vec<String> = docs.values().filter_map(|d| d.doc_type.clone()).collect();
        for v in [&mut cs, &mut ts] {
            v.sort_by_key(|s| s.to_lowercase());
            v.dedup();
        }
        Ok((cs, ts))
    })
    .await
    .map_err(|_| share_not_found())?;
    Ok(Json(FiltersResponse { fields: true, correspondents, types }).into_response())
}

// ---------------------------------------------------------------------------
// Zip
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ZipQuery {
    /// Picked items (files or folders), comma-separated ids.
    pub files: Option<String>,
    /// A folder (the share's own one when neither is given).
    pub folder: Option<i64>,
    /// `1`: say what the zip would hold, as JSON, instead.
    #[serde(default)]
    pub check: Option<u8>,
    /// The account a link names, as in [`FileQuery`].
    #[serde(default, rename = "account_id")]
    _account_id: Option<String>,
}

/// One file of a zip: its place in it, and its blob.
struct ZipEntry {
    path: String,
    sha256: String,
    size: i64,
    mime: String,
    modified_at: i64,
}

/// `name` in `dir`, made unique in `taken` (case-insensitive): `a.pdf`, `a (2).pdf`.
fn unique(taken: &mut HashSet<String>, dir: &str, name: &str) -> String {
    let full = |n: &str| if dir.is_empty() { n.to_string() } else { format!("{dir}/{n}") };
    let mut path = full(name);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 2;
    while !taken.insert(path.to_lowercase()) {
        path = full(&format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

/// Most rows (files and folders) one zip looks at, across all its picks
/// (a few in tests, to reach it).
const ZIP_MAX_ROWS: usize = if cfg!(test) { 40 } else { MAX_TREE as usize };

/// Items below a folder with their paths below it ([`ShareTree::below`]).
type Below = (Vec<FileRow>, HashMap<i64, String>);

/// A share's live items, read once per zip request: picks are found in it
/// rather than each walking and reading the owner's Files again.
struct ShareTree {
    rows: HashMap<i64, FileRow>,
    children: HashMap<i64, Vec<i64>>,
    /// Every live item of the share is in `rows` (it has at most
    /// [`MAX_TREE`]); else picks outside `rows` are looked up one by one.
    complete: bool,
}

impl ShareTree {
    fn read(c: &rusqlite::Connection, root: &FileRow) -> fdb::R<Self> {
        let rows = fdb::subtree_live(c, root.id, MAX_TREE + 1)?;
        let complete = rows.len() <= MAX_TREE as usize;
        let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
        for r in &rows {
            if let Some(p) = r.parent_id.filter(|_| r.id != root.id) {
                children.entry(p).or_default().push(r.id);
            }
        }
        Ok(ShareTree { rows: rows.into_iter().map(|r| (r.id, r)).collect(), children, complete })
    }

    /// Item `id` of the share and the ids above it up to the shared item
    /// (included); NotFound when it is not the share's.
    fn find(&self, c: &rusqlite::Connection, root: i64, id: i64) -> fdb::R<(FileRow, Vec<i64>)> {
        if let Some(f) = self.rows.get(&id) {
            let mut above = Vec::new();
            let mut at = (f.id != root).then_some(f.parent_id).flatten();
            while let Some(p) = at {
                if above.len() > 4096 {
                    return Err(FilesError::NotFound);
                }
                above.push(p);
                if p == root {
                    break;
                }
                at = self.rows.get(&p).and_then(|r| r.parent_id);
            }
            return Ok((f.clone(), above));
        }
        if self.complete {
            return Err(FilesError::NotFound);
        }
        let f = sh::within(c, root, id)?;
        let path = fdb::path_of(c, id)?;
        let at = path.iter().position(|p| p.id == root).ok_or(FilesError::NotFound)?;
        Ok((f, path[at..path.len() - 1].iter().map(|p| p.id).collect()))
    }

    /// The live items below folder `f` (not included) with their paths
    /// below it, at most `budget`; None when there are more.
    fn below(&self, c: &rusqlite::Connection, f: &FileRow, budget: usize) -> fdb::R<Option<Below>> {
        let rows: Vec<FileRow> = if self.complete {
            let mut out = Vec::new();
            let mut next = vec![f.id];
            while let Some(id) = next.pop() {
                for child in self.children.get(&id).into_iter().flatten() {
                    if out.len() >= budget {
                        return Ok(None);
                    }
                    let r = &self.rows[child];
                    if r.is_folder() {
                        next.push(r.id);
                    }
                    out.push(r.clone());
                }
            }
            // As `subtree_live` has them: folders first, then by id.
            out.sort_by_key(|r| (!r.is_folder(), r.id));
            out
        } else {
            let limit = u32::try_from(budget.saturating_add(2)).unwrap_or(u32::MAX);
            let mut rows = fdb::subtree_live(c, f.id, limit)?;
            rows.retain(|r| r.id != f.id);
            if rows.len() > budget {
                return Ok(None);
            }
            rows
        };
        let paths = paths_below(&rows, f.id);
        Ok(Some((rows, paths)))
    }
}

/// The files to put in the zip: each picked file at the top, each picked
/// folder with what is in it under its name. A pick inside another pick is
/// in the zip once, under the outer one. The share's tree is read once;
/// None when the picks hold more than [`ZIP_MAX_ROWS`] items or
/// [`ZIP_MAX_FILES`] files.
fn zip_entries(c: &rusqlite::Connection, root: &FileRow, picked: &[i64]) -> fdb::R<Option<Vec<ZipEntry>>> {
    let share = ShareTree::read(c, root)?;
    let found: Vec<(FileRow, Vec<i64>)> = picked.iter().map(|id| share.find(c, root.id, *id)).collect::<fdb::R<_>>()?;
    let ids: HashSet<i64> = found.iter().map(|(f, _)| f.id).collect();
    let mut out = Vec::new();
    let mut taken = HashSet::new();
    let mut rows = 0usize;
    for (f, above) in &found {
        if above.iter().any(|a| ids.contains(a)) {
            continue;
        }
        rows += 1;
        if !f.is_folder() {
            out.push(entry_of(c, f, unique(&mut taken, "", &f.name))?);
        } else {
            let top = unique(&mut taken, "", &f.name);
            let Some((inside, paths)) = share.below(c, f, ZIP_MAX_ROWS.saturating_sub(rows))? else { return Ok(None) };
            rows += inside.len();
            for r in inside.iter().filter(|r| !r.is_folder()) {
                let dir = match paths.get(&r.id).map(String::as_str) {
                    Some("") | None => top.clone(),
                    Some(p) => format!("{top}/{p}"),
                };
                out.push(entry_of(c, r, unique(&mut taken, &dir, &r.name))?);
                if out.len() > ZIP_MAX_FILES {
                    return Ok(None);
                }
            }
        }
        if rows > ZIP_MAX_ROWS || out.len() > ZIP_MAX_FILES {
            return Ok(None);
        }
    }
    Ok(Some(out))
}

fn entry_of(c: &rusqlite::Connection, f: &FileRow, path: String) -> fdb::R<ZipEntry> {
    let vid = f.current_version_id.ok_or(FilesError::NotFound)?;
    let v = fdb::version(c, f.id, vid)?;
    Ok(ZipEntry { path, sha256: v.sha256, size: v.size, mime: f.mime.clone(), modified_at: f.modified_at })
}

/// Text-like types are deflated; the rest (pictures, video, audio,
/// archives, PDF, office files: compressed already) stored as they are.
fn deflated(mime: &str) -> bool {
    let m = mime.to_ascii_lowercase();
    m.starts_with("text/") || m.ends_with("json") || m.ends_with("xml") || m == "application/rtf"
}

fn zip_time(t: i64) -> zip::DateTime {
    use chrono::{Datelike, Timelike};
    chrono::DateTime::from_timestamp(t, 0)
        .and_then(|d| {
            let year = d.year().clamp(1980, 2107) as u16;
            zip::DateTime::from_date_and_time(year, d.month() as u8, d.day() as u8, d.hour() as u8, d.minute() as u8, d.second() as u8).ok()
        })
        .unwrap_or_default()
}

fn too_large() -> AppError {
    status(StatusCode::PAYLOAD_TOO_LARGE, codes::FILES_ZIP_TOO_LARGE, format!("A zip holds at most {ZIP_MAX_FILES} files and 4 GB: pick fewer"))
}

/// `GET /api/files/shared-with-me/{share}/zip?files=1,2|folder=[&check=1]`:
/// the picked items (or a folder) as one zip, made while it is sent. For a
/// person outside Rave it is in the owner's activity for them.
pub async fn zip(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<ZipQuery>,
) -> Result<Response, AppError> {
    heavy_turn(&session)?;
    let (share, root, _) = the_share(&services, &session, id).await?;
    let picked: Vec<i64> = match (&q.files, q.folder) {
        (Some(_), Some(_)) => return Err(bad_input("files or folder, not both")),
        (Some(list), None) => {
            let ids: Result<Vec<i64>, _> = list.split(',').filter(|s| !s.trim().is_empty()).map(|s| s.trim().parse::<i64>()).collect();
            let mut ids = ids.map_err(|_| bad_input("files is a list of ids"))?;
            let mut seen = HashSet::new();
            ids.retain(|i| seen.insert(*i));
            if ids.is_empty() || ids.len() > ZIP_MAX_PICKED {
                return Err(bad_input("Pick 1 to 500 items"));
            }
            ids
        }
        (None, folder) => vec![folder.unwrap_or(root.id)],
    };
    let (r, p) = (root.clone(), picked.clone());
    let (entries, first) = on_owner(&services.base(), &share.owner_hash, move |c| Ok((zip_entries(c, &r, &p)?, sh::within(c, r.id, p[0])?)))
        .await
        .map_err(|_| share_not_found())?;
    let entries = entries.ok_or_else(too_large)?;
    // One folder: named after it; anything else after the shared item.
    let stem = if picked.len() == 1 && first.is_folder() { first.name.clone() } else { root.name.clone() };
    let zip_name = format!("{}.zip", stem.trim_end_matches(".zip"));
    let bytes: i64 = entries.iter().map(|e| e.size.max(0)).sum();
    if entries.len() > ZIP_MAX_FILES || bytes > ZIP_MAX_BYTES {
        return Err(too_large());
    }
    if q.check == Some(1) {
        return Ok(Json(serde_json::json!({ "files": entries.len(), "bytes": bytes, "name": zip_name })).into_response());
    }
    let store = store_of(&services, &share).await?;
    let (owner, sid) = (share.owner_hash.clone(), share.id.clone());
    let detail = session.is_external().then(|| format!("{} files={} \"{}\"", session.email, entries.len(), zip_name.replace('"', "'")));
    let _ = server(&services.base(), move |c| {
        sh::touch_share(c, &sid, now())?;
        if let Some(detail) = detail {
            sh::log(c, &owner, None, Some(&sid), "external_zip", Some(&detail), now());
        }
        Ok(())
    })
    .await;
    let body = crate::users::export::streamed(move |out| {
        let mut w = zip::ZipWriter::new_stream(out);
        for e in &entries {
            let method = if deflated(&e.mime) { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(method)
                .last_modified_time(zip_time(e.modified_at))
                .large_file(e.size >= i64::from(u32::MAX));
            w.start_file(e.path.as_str(), opts).map_err(std::io::Error::other)?;
            let mut blob = std::fs::File::open(store.blob_path(&e.sha256))?;
            std::io::copy(&mut blob, &mut w)?;
        }
        let mut out = w.finish().map_err(std::io::Error::other)?.into_inner();
        out.flush()
    });
    let mut res = Response::new(body);
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    if let Ok(v) = HeaderValue::from_str(&super::messages::inline_image::disposition("attachment", &zip_name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    super::untrusted::harden(h);
    Ok(res)
}

// ---------------------------------------------------------------------------
// Previews
// ---------------------------------------------------------------------------

/// `GET /api/files/shared-with-me/{share}/preview.pdf?file=`: an office
/// file of the share as PDF (as the owner's preview; `office_preview`).
pub async fn preview_pdf(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    let Some(converter) = services.office_preview.clone() else {
        return Err(AppError::NotFound("Office previews are not enabled on this server".into()));
    };
    let (share, root, _) = the_share(&services, &session, id).await?;
    let (f, v) = item_in(&services, &share, &root, q.file).await?;
    let store = store_of(&services, &share).await?;
    let res = super::files::preview_pdf_of(&services.base(), &converter, &share.owner_hash, &store, &f, &v).await?;
    viewed(&services, &session, &share, &f, res.status()).await;
    Ok(res)
}

/// `GET /api/files/shared-with-me/{share}/preview.jpg?file=`: a HEIC, PSD
/// or JPEG 2000 picture of the share as JPEG.
pub async fn preview_jpg(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (share, root, _) = the_share(&services, &session, id).await?;
    let (f, v) = item_in(&services, &share, &root, q.file).await?;
    let store = store_of(&services, &share).await?;
    let res = super::files::preview_jpg_of(&share.owner_hash, &store, &f, &v, &headers).await?;
    viewed(&services, &session, &share, &f, res.status()).await;
    Ok(res)
}

/// `GET /api/files/shared-with-me/{share}/video.mp4?file=`: a video of the
/// share converted for the browser (`video_transcode`).
pub async fn video(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (share, root, _) = the_share(&services, &session, id).await?;
    let (f, v) = item_in(&services, &share, &root, q.file).await?;
    let store = store_of(&services, &share).await?;
    let res = super::video_preview::file_of(&services.config, &share.owner_hash, &store, &f, &v, &headers).await?;
    viewed(&services, &session, &share, &f, res.status()).await;
    Ok(res)
}

/// A preview that went out (not a "not modified", not still being made) is
/// a view in the owner's log for a person outside Rave; thumbnails are not.
async fn viewed(services: &AppServices, session: &SessionState, share: &Share, f: &FileRow, answer: StatusCode) {
    if answer == StatusCode::OK || answer == StatusCode::PARTIAL_CONTENT {
        super::files_share::log_view(&services.base(), session, share, f).await;
    }
}

/// `GET /api/files/shared-with-me/{share}/thumb?file=[&v=etag]`: a file's
/// thumbnail for the grid.
pub async fn thumb(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (share, root, _) = the_share(&services, &session, id).await?;
    let (f, v) = item_in(&services, &share, &root, q.file).await?;
    let store = store_of(&services, &share).await?;
    let lasting = q.v.as_deref() == Some(f.etag.as_str());
    super::files::thumb_of(&services.base(), &share.owner_hash, &store, &f, &v, lasting, &headers).await
}

// ---------------------------------------------------------------------------
// Their sessions
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct GuestSession {
    pub id: String,
    pub user_agent: String,
    /// When this server first saw it (unknown after a restart).
    pub created_at: Option<i64>,
    pub last_active: i64,
    pub current: bool,
}

fn not_theirs() -> AppError {
    status(StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED, "Only for people outside Rave")
}

/// `GET /api/external/sessions`: the signed-in browsers of the person
/// outside Rave making the request, this one marked and first.
pub async fn sessions(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    current: Option<Extension<ExternalSessionId>>,
) -> Result<Response, AppError> {
    if !session.is_external() {
        return Err(not_theirs());
    }
    let current = current.map(|Extension(c)| c.0);
    let mut list: Vec<GuestSession> = services
        .store
        .user_sessions(&session.user_hash)
        .into_iter()
        .map(|s| {
            let seen = ext::device_of(&s.id);
            GuestSession {
                current: current.as_deref() == Some(s.id.as_str()),
                user_agent: seen.as_ref().map(|d| d.0.clone()).unwrap_or_default(),
                created_at: seen.map(|d| d.1),
                last_active: s.last_active,
                id: s.id,
            }
        })
        .collect();
    list.sort_by_key(|s| (!s.current, std::cmp::Reverse(s.last_active)));
    Ok(Json(serde_json::json!({ "sessions": list })).into_response())
}

/// `DELETE /api/external/sessions/{id}`: sign out another browser of theirs
/// (this one signs out with the normal sign-out).
pub async fn end_session(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    current: Option<Extension<ExternalSessionId>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    if !session.is_external() {
        return Err(not_theirs());
    }
    if current.is_some_and(|Extension(c)| c.0 == id) {
        return Err(AppError::BadRequest("Use Sign out to end this session".to_string()));
    }
    let Some(s) = services.store.user_sessions(&session.user_hash).into_iter().find(|s| s.id == id) else {
        return Err(AppError::NotFound("No such session".to_string()));
    };
    if !services.store.revoke(&session.user_hash, &s.id)
        && let Some(file) = &s.file
    {
        services.store.delete_persisted(file);
    }
    Ok(Json(serde_json::json!({ "status": "signed_out" })).into_response())
}

/// `POST /api/external/sessions/sign-out-others`: every other session of
/// theirs ends (also one kept over a restart and not used since); this
/// browser gets a new one (the answer's account and cookies, as after a
/// password change).
pub async fn end_other_sessions(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    super::SecureCookies(secure): super::SecureCookies,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let Some(u) = super::files_external::external_user(&services, &session).await? else { return Err(not_theirs()) };
    let uid = u.id.clone();
    server(&services.base(), move |c| ext::end_sessions(c, &uid, now())).await?;
    services.store.remove_user(&u.user_hash());
    let browser = super::auth::extract_browser_id(&headers).filter(|b| crate::auth::session::SessionStore::valid_browser_id(b));
    let on_listener = session.auth_method == crate::auth::session::AuthMethod::ExternalListener;
    Ok(signed_in(&services, browser, &u, on_listener, secure, StatusCode::OK))
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

/// The share routes (session, CSRF, the Files guard) and their sessions.
pub(crate) fn routes() -> crate::routes::Routes {
    use axum::routing::{delete, get, post};
    let files = crate::routes::Routes::new()
        .route("/files/shared-with-me/{share}/items", get(items))
        .route("/files/shared-with-me/{share}/details", get(details))
        .route("/files/shared-with-me/{share}/text", get(text))
        .route("/files/shared-with-me/{share}/payment", get(payment))
        .route("/files/shared-with-me/{share}/search", get(search))
        .route("/files/shared-with-me/{share}/filters", get(filters))
        .route("/files/shared-with-me/{share}/zip", get(zip))
        .route("/files/shared-with-me/{share}/preview.pdf", get(preview_pdf))
        .route("/files/shared-with-me/{share}/preview.jpg", get(preview_jpg))
        .route("/files/shared-with-me/{share}/video.mp4", get(video))
        .route("/files/shared-with-me/{share}/thumb", get(thumb))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed();
    let account = crate::routes::Routes::new()
        .route("/external/sessions", get(sessions))
        .route("/external/sessions/{id}", delete(end_session))
        .route("/external/sessions/sign-out-others", post(end_other_sessions))
        .authed();
    files.merge(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_names_are_unique_per_folder_whatever_the_case() {
        let mut t = HashSet::new();
        assert_eq!(unique(&mut t, "", "a.pdf"), "a.pdf");
        assert_eq!(unique(&mut t, "", "A.pdf"), "A (2).pdf");
        assert_eq!(unique(&mut t, "", "a.pdf"), "a (3).pdf");
        assert_eq!(unique(&mut t, "d", "a.pdf"), "d/a.pdf");
        assert_eq!(unique(&mut t, "", ".env"), ".env");
        assert_eq!(unique(&mut t, "", ".env"), ".env (2)");
    }

    #[test]
    fn the_search_is_built_from_fields_and_never_parsed() {
        let q = SearchQuery { q: "in:trash tag:secret path:/ invoice".into(), ..Default::default() };
        let fq = build_query(&q, true, &[]).unwrap();
        assert!(!fq.trash && fq.tags.is_empty() && fq.folder.is_none(), "operators are words");
        assert_eq!(fq.words, ["in:trash", "tag:secret", "path:/", "invoice"]);
        let q = SearchQuery { tag: Some("t9".into()), ..Default::default() };
        assert!(build_query(&q, true, &["t1".into()]).is_err(), "only the share's tags");
        assert_eq!(build_query(&q, true, &["t9".into()]).unwrap().tags, ["t9"]);
        let q = SearchQuery { correspondent: Some("Acme".into()), ..Default::default() };
        assert!(build_query(&q, false, &[]).is_err(), "no document fields when hidden");
        assert_eq!(build_query(&q, true, &[]).unwrap().correspondents, ["acme"]);
        let q = SearchQuery { from: Some("2026-01-01".into()), to: Some("2026-01-31".into()), ..Default::default() };
        let fq = build_query(&q, true, &[]).unwrap();
        assert_eq!((fq.after, fq.before), (Some(1_767_225_600), Some(1_769_904_000)));
        assert!(build_query(&SearchQuery { from: Some("soon".into()), ..Default::default() }, true, &[]).is_err());
    }

    #[test]
    fn sorting_by_document_date_needs_the_fields() {
        assert!(matches!(sort_of(Some("date"), true), Ok(fdb::Sort::Date)));
        assert!(matches!(sort_of(Some("date"), false), Ok(fdb::Sort::Modified)));
        assert!(matches!(sort_of(Some("type"), true), Ok(fdb::Sort::Type)));
        assert!(sort_of(Some("notes"), true).is_err());
    }
}
