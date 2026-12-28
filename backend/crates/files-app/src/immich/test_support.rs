//! A small Immich stand-in (the endpoints Rave uses, answering as Immich
//! 3.4 does) for this crate's tests and the server's route tests.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

pub const KEY: &str = "good-key";
/// A key without `asset.download` or `album.read`.
pub const VIEW_KEY: &str = "view-only-key";
/// A key with only `asset.read`.
pub const READ_KEY: &str = "read-only-key";
pub const BEACH: &str = "c4e997f9-d8df-49de-996f-28e9e108c41e";
pub const CLIP: &str = "d0c9946f-49e1-4a25-aac9-f96b687c068d";
pub const ALBUM: &str = "1d5591ba-d99e-4ba9-ab46-eb1ae474cc84";
/// A person Immich recognised (in the beach photo only).
pub const PERSON: &str = "5b1e6a3c-2f4d-4e8a-9b7c-1a2b3c4d5e6f";
/// A person hidden in Immich.
pub const HIDDEN_PERSON: &str = "6c2f7b4d-3a5e-4f9b-8c8d-2b3c4d5e6f70";
pub const MISSING: &str = "00000000-0000-4000-8000-000000000000";
/// An asset whose original breaks off after a few bytes.
pub const BROKEN: &str = "0b0b0b0b-0000-4000-8000-000000000000";

/// The stand-in's state: the search bodies it was sent, the bytes of the
/// originals, and how originals are sent and were asked for.
#[derive(Clone, Default)]
pub struct Mock {
    pub bodies: Arc<Mutex<Vec<(String, Value)>>>,
    pub original: Arc<Mutex<Vec<u8>>>,
    /// The size an asset says it has (`exifInfo.fileSizeInByte`); 0: the usual.
    pub size: Arc<AtomicU64>,
    /// Originals in 64 KiB chunks without a `Content-Length`.
    pub chunked: Arc<AtomicBool>,
    /// Wait this long before answering an original.
    pub delay_ms: Arc<AtomicU64>,
    /// Originals asked for, being answered now, and the most at once.
    pub downloads: Arc<AtomicUsize>,
    pub running: Arc<AtomicUsize>,
    pub most: Arc<AtomicUsize>,
    /// The keys were deleted in Immich: `/api/api-keys/me` answers 401.
    pub revoked: Arc<AtomicBool>,
}

fn permissions(key: &str) -> Option<Vec<&'static str>> {
    match key {
        KEY => Some(vec!["asset.read", "asset.view", "asset.download", "album.read", "person.read"]),
        VIEW_KEY => Some(vec!["asset.read", "asset.view"]),
        READ_KEY => Some(vec!["asset.read"]),
        "all-key" => Some(vec!["all"]),
        _ => None,
    }
}

fn key_of(h: &HeaderMap) -> String {
    h.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn refuse(h: &HeaderMap, need: &str) -> Option<Response> {
    let Some(p) = permissions(&key_of(h)) else {
        return Some((StatusCode::UNAUTHORIZED, Json(json!({"message": "Invalid API key"}))).into_response());
    };
    if !p.contains(&need) && !p.contains(&"all") {
        return Some((StatusCode::FORBIDDEN, Json(json!({"message": format!("Missing required permission: {need}")}))).into_response());
    }
    None
}

pub fn asset_json(id: &str, name: &str, kind: &str, mime: &str, date: &str) -> Value {
    json!({
        "id": id, "type": kind, "originalFileName": name, "originalMimeType": mime,
        "fileCreatedAt": date, "localDateTime": date, "createdAt": "2026-12-15T22:07:02.640Z",
        "updatedAt": "2026-12-15T22:07:03.595Z", "thumbhash": "ohsDBYCYyGiQl5meKJYshl2IwAja",
        "width": 1600, "height": 1200, "isFavorite": kind == "VIDEO", "isTrashed": false,
        "visibility": "timeline", "ownerId": "c7b9ad9d-28ec-4fac-ac76-72cba1f9cc60",
        "originalPath": "/data/upload/secret/path.jpg", "checksum": "x", "duration": null,
        "exifInfo": {"fileSizeInByte": 46057}
    })
}

fn assets() -> Vec<Value> {
    vec![
        asset_json(BEACH, "beach.jpg", "IMAGE", "image/jpeg", "2026-10-10T10:00:00.000Z"),
        asset_json(CLIP, "clip.mp4", "VIDEO", "video/mp4", "2026-09-18T10:00:00.000Z"),
    ]
}

/// Serve the stand-in on 127.0.0.1; its address (Immich at `/`, and a
/// server that is not Immich under `/other`).
pub async fn serve(mock: Mock) -> String {
    let app = Router::new()
        .route(
            "/api/api-keys/me",
            get(|State(m): State<Mock>, h: HeaderMap| async move {
                match permissions(&key_of(&h)).filter(|_| !m.revoked.load(Ordering::SeqCst)) {
                    Some(p) => Json(json!({"id": "f6bbb64c-b078-446b-bd1a-e396f1afa596", "name": "Rave", "permissions": p})).into_response(),
                    None => (StatusCode::UNAUTHORIZED, Json(json!({"message": "Invalid API key"}))).into_response(),
                }
            }),
        )
        .route("/api/server/version", get(|| async { Json(json!({"major": 3, "minor": 4, "patch": 2, "prerelease": null})) }))
        .route("/api/server/features", get(|| async { Json(json!({"smartSearch": true, "search": true})) }))
        .route(
            "/api/search/metadata",
            post(|State(m): State<Mock>, h: HeaderMap, Json(body): Json<Value>| async move {
                if let Some(r) = refuse(&h, "asset.read") {
                    return r;
                }
                m.bodies.lock().unwrap().push(("metadata".into(), body.clone()));
                let mut items = assets();
                if body["albumIds"].is_array() {
                    items.truncate(1);
                }
                if body["type"] == "VIDEO" {
                    items.retain(|a| a["type"] == "VIDEO");
                }
                if let Some(n) = body["originalFileName"].as_str() {
                    items.retain(|a| a["originalFileName"].as_str().unwrap().contains(n));
                }
                // Only the beach photo has someone in it.
                if body["personIds"].is_array() {
                    items.retain(|a| a["id"] == BEACH && body["personIds"].as_array().unwrap().iter().all(|p| *p == PERSON));
                }
                // Times as Immich writes them compare as text.
                if let Some(t) = body["takenBefore"].as_str() {
                    items.retain(|a| a["fileCreatedAt"].as_str().unwrap() < t);
                }
                if let Some(t) = body["takenAfter"].as_str() {
                    items.retain(|a| a["fileCreatedAt"].as_str().unwrap() >= t);
                }
                // Page 1 says there is a page 2 (as Immich does, a string); page 2 ends.
                let next = if body["page"].is_null() && body["cursor"].is_null() { json!("2") } else { Value::Null };
                Json(json!({"albums": {"total": 0, "count": 0, "items": [], "facets": []},
                    "assets": {"total": items.len(), "count": items.len(), "items": items, "facets": [], "nextPage": next, "nextCursor": null}}))
                .into_response()
            }),
        )
        .route(
            "/api/search/smart",
            post(|State(m): State<Mock>, h: HeaderMap, Json(body): Json<Value>| async move {
                if let Some(r) = refuse(&h, "asset.read") {
                    return r;
                }
                m.bodies.lock().unwrap().push(("smart".into(), body.clone()));
                Json(json!({"albums": {"items": []}, "assets": {"items": [assets()[0]], "nextPage": null}})).into_response()
            }),
        )
        .route(
            "/api/timeline/buckets",
            get(|State(m): State<Mock>, h: HeaderMap, q: axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if let Some(r) = refuse(&h, "asset.read") {
                    return r;
                }
                let mut q: Vec<(String, String)> = q.0.into_iter().collect();
                q.sort();
                m.bodies.lock().unwrap().push(("buckets".into(), json!(q)));
                if q.iter().any(|(k, _)| k == "personId") {
                    return Json(json!([{"timeBucket": "2026-10-01", "count": 1}])).into_response();
                }
                Json(json!([
                    {"timeBucket": "2026-09-01", "count": 1},
                    {"timeBucket": "2026-10-01T00:00:00.000Z", "count": 1},
                    {"timeBucket": "2019-02-01", "count": 0},
                    {"timeBucket": "nonsense", "count": 3}
                ]))
                .into_response()
            }),
        )
        .route(
            "/api/people",
            get(|h: HeaderMap, q: axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if let Some(r) = refuse(&h, "person.read") {
                    return r;
                }
                // Two pages, as a large library has.
                if q.get("page").map(String::as_str) == Some("2") {
                    return Json(json!({"total": 3, "hidden": 1, "hasNextPage": false, "people": [
                        {"id": "7d3a8c5e-4b6f-4a0c-9d9e-3c4d5e6f7081", "name": "", "isHidden": false, "updatedAt": "2026-12-01T10:00:00.000Z"}
                    ]}))
                    .into_response();
                }
                Json(json!({"total": 3, "hidden": 1, "hasNextPage": true, "people": [
                    {"id": PERSON, "name": " Alex ", "isHidden": false, "isFavorite": true, "thumbnailPath": "/data/thumbs/secret.jpeg", "updatedAt": "2026-12-01T10:00:00.000Z"},
                    {"id": HIDDEN_PERSON, "name": "Hidden", "isHidden": true},
                    {"id": "../x", "name": "Bad"}
                ]}))
                .into_response()
            }),
        )
        .route(
            "/api/people/{id}/thumbnail",
            get(|Path(id): Path<String>, h: HeaderMap| async move {
                if let Some(r) = refuse(&h, "person.read") {
                    return r;
                }
                if id != PERSON {
                    return (StatusCode::BAD_REQUEST, Json(json!({"message": "Not found or no person.read access"}))).into_response();
                }
                ([("content-type", "image/jpeg")], b"face-jpeg".to_vec()).into_response()
            }),
        )
        .route(
            "/api/albums",
            get(|h: HeaderMap| async move {
                if let Some(r) = refuse(&h, "album.read") {
                    return r;
                }
                Json(json!([
                    {"id": "93046511-a670-4c06-8611-0a5342515aa0", "albumName": "Empty album", "assetCount": 0, "albumThumbnailAssetId": null,
                     "shared": false, "updatedAt": "2026-12-15T22:07:02.740Z"},
                    {"id": ALBUM, "albumName": "Summer trip", "assetCount": 3, "albumThumbnailAssetId": BEACH, "shared": true,
                     "startDate": "2026-07-10T10:00:00.000Z", "endDate": "2026-10-10T10:00:00.000Z",
                     "lastModifiedAssetTimestamp": "2026-12-15T23:00:00.000Z", "updatedAt": "2026-12-15T22:07:02.706Z"},
                    {"albumName": "no id"}
                ]))
                .into_response()
            }),
        )
        .route(
            "/api/assets/{id}",
            get(|State(m): State<Mock>, Path(id): Path<String>, h: HeaderMap| async move {
                if let Some(r) = refuse(&h, "asset.read") {
                    return r;
                }
                let mut all = assets();
                all.push(asset_json(BROKEN, "broken.jpg", "IMAGE", "image/jpeg", "2026-08-01T10:00:00.000Z"));
                match all.into_iter().find(|a| a["id"] == id.as_str()) {
                    Some(mut a) => {
                        let size = m.size.load(Ordering::SeqCst);
                        if size > 0 {
                            a["exifInfo"]["fileSizeInByte"] = json!(size);
                        }
                        Json(a).into_response()
                    }
                    None => (StatusCode::BAD_REQUEST, Json(json!({"message": "Not found or no asset.read access"}))).into_response(),
                }
            }),
        )
        .route(
            "/api/assets/{id}/thumbnail",
            get(|Path(id): Path<String>, h: HeaderMap, q: axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if let Some(r) = refuse(&h, "asset.view") {
                    return r;
                }
                if id == MISSING {
                    return (StatusCode::BAD_REQUEST, Json(json!({"message": "Not found or no asset.view access"}))).into_response();
                }
                let (ct, body) = match q.get("size").map(String::as_str) {
                    Some("preview") => ("image/jpeg", b"preview-jpeg".to_vec()),
                    _ => ("image/webp", b"RIFF-thumb-webp".to_vec()),
                };
                ([("content-type", ct)], body).into_response()
            }),
        )
        .route(
            "/api/assets/{id}/original",
            get(|State(m): State<Mock>, Path(id): Path<String>, h: HeaderMap| async move {
                if let Some(r) = refuse(&h, "asset.download") {
                    return r;
                }
                m.downloads.fetch_add(1, Ordering::SeqCst);
                let now = m.running.fetch_add(1, Ordering::SeqCst) + 1;
                m.most.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(m.delay_ms.load(Ordering::SeqCst))).await;
                m.running.fetch_sub(1, Ordering::SeqCst);
                if id == BROKEN {
                    // Some bytes and the headers first, then the break.
                    use futures::StreamExt;
                    let parts = futures::stream::iter([false, true]).then(|cut| async move {
                        if cut {
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                            Err(std::io::Error::other("cut"))
                        } else {
                            Ok(axum::body::Bytes::from_static(b"abc"))
                        }
                    });
                    return ([("content-type", "image/jpeg")], axum::body::Body::from_stream(parts)).into_response();
                }
                let data = m.original.lock().unwrap().clone();
                if m.chunked.load(Ordering::SeqCst) {
                    let parts: Vec<Result<axum::body::Bytes, std::io::Error>> = data.chunks(64 * 1024).map(|c| Ok(axum::body::Bytes::copy_from_slice(c))).collect();
                    return ([("content-type", "image/jpeg")], axum::body::Body::from_stream(futures::stream::iter(parts))).into_response();
                }
                if let Some(range) = h.get("range").and_then(|v| v.to_str().ok()) {
                    let (a, b) = range.trim_start_matches("bytes=").split_once('-').unwrap();
                    let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                    let part = data[a..=b].to_vec();
                    return (
                        StatusCode::PARTIAL_CONTENT,
                        [("content-type", "image/jpeg".to_string()), ("content-range", format!("bytes {a}-{b}/{}", data.len())), ("accept-ranges", "bytes".to_string())],
                        part,
                    )
                        .into_response();
                }
                ([("content-type", "image/jpeg"), ("content-disposition", "inline; filename*=UTF-8''beach%20%C3%A5.jpg"), ("accept-ranges", "bytes")], data).into_response()
            }),
        )
        .route("/other/api/api-keys/me", get(|| async { (StatusCode::NOT_FOUND, [("content-type", "text/html")], "<html>Not here</html>") }))
        .route("/moved/api/api-keys/me", get(|| async { (StatusCode::FOUND, [("location", "http://10.1.2.3/")]) }))
        .with_state(mock);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}
