//! Immich in Files (`routes::files_immich`, #99) through the router, against
//! the Immich stand-in of `crate::immich::test_support`: connecting (the key's
//! permissions checked, the key never sent back), the timeline, albums,
//! thumbnails and originals through Rave, Save to Files (also edited), and
//! the Files switch.

use super::*;
use crate::immich::test_support::{ALBUM, BEACH, KEY, MISSING, Mock, PERSON, READ_KEY, VIEW_KEY, serve};
use serde_json::json;
use std::sync::atomic::Ordering;

const USER: &str = "alice@example.com";

/// The common `TestEnv` (Files on) with this file's helpers.
struct Env(TestEnv);

impl std::ops::Deref for Env {
    type Target = TestEnv;
    fn deref(&self) -> &TestEnv {
        &self.0
    }
}

fn env(files: bool) -> Env {
    env_for(USER, |c| c.files_enabled = files)
}

/// Files on for `user`, with the config as `tweak` leaves it.
fn env_for(user: &str, tweak: impl FnOnce(&mut crate::config::AppConfig)) -> Env {
    crate::immich::install_for_tests();
    Env(TestEnv::builder(user).files(true).config(tweak).build())
}

impl Env {
    async fn connect(&self, url: &str, key: &str) -> (StatusCode, serde_json::Value) {
        self.json("PUT", "/api/files/sources/immich/account", Some(json!({ "url": url, "api_key": key }))).await
    }
}

fn code(v: &serde_json::Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

fn picture() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(40, 20, image::Rgb([200, 100, 50]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn off_without_files() {
    let e = env(false);
    for uri in ["/api/files/sources/immich/account", "/api/files/sources/immich/assets", "/api/files/sources/immich/albums", "/api/files/sources/immich/people", "/api/files/sources/immich/timeline"] {
        let (status, body) = e.json("GET", uri, None).await;
        assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "FILES_DISABLED"), "{uri}");
    }
}

#[tokio::test]
async fn connecting_checks_the_key_and_never_sends_it_back() {
    let base = serve(Mock::default()).await;
    let e = env(true);
    let (status, body) = e.json("GET", "/api/files/sources/immich/account", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((body["available"].as_bool(), body["allows_private"].as_bool(), body["account"].is_null()), (Some(true), Some(true), true));
    let (status, body) = e.json("GET", "/api/files/sources/immich/assets", None).await;
    assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "IMMICH_NOT_CONNECTED"));

    let (status, body) = e.connect(&base, "wrong").await;
    assert_eq!((status, code(&body)), (StatusCode::BAD_REQUEST, "IMMICH_BAD_KEY"));
    let (status, body) = e.connect(&base, READ_KEY).await;
    assert_eq!((status, code(&body), body["error"]["detail"].as_str()), (StatusCode::FORBIDDEN, "IMMICH_PERMISSION", Some("asset.view")));
    let (status, body) = e.connect("http://10.9.9.9:2283", KEY).await;
    assert_eq!((status, code(&body), body["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, "IMMICH_URL_REFUSED", Some("refused")));
    let (status, body) = e.connect(&format!("{base}/other"), KEY).await;
    assert_eq!((status, code(&body)), (StatusCode::BAD_GATEWAY, "IMMICH_NOT_IMMICH"));
    let (status, body) = e.connect(&base, "two words").await;
    assert_eq!((status, code(&body)), (StatusCode::BAD_REQUEST, "IMMICH_BAD_KEY"));

    let (status, body) = e.connect(&format!("{base}/api/"), KEY).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let a = &body["account"];
    assert_eq!((a["host"].as_str(), a["key_name"].as_str(), a["version"].as_str()), (Some(base.as_str()), Some("Rave"), Some("3.4.2")));
    assert_eq!((a["can_download"].as_bool(), a["can_albums"].as_bool(), a["broad"].as_bool(), a["smart_search"].as_bool()), (Some(true), Some(true), Some(false), Some(true)));
    let (_, text) = (0, body.to_string());
    assert!(!text.contains(KEY), "the key is never sent back");

    let (status, _) = e.json("DELETE", "/api/files/sources/immich/account", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = e.json("GET", "/api/files/sources/immich/account", None).await;
    assert!(body["account"].is_null());
}

#[tokio::test]
async fn photos_are_listed_shown_and_saved_through_rave() {
    let mock = Mock::default();
    *mock.original.lock().unwrap() = picture();
    let base = serve(mock.clone()).await;
    let e = env(true);
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);

    let (status, body) = e.json("GET", "/api/files/sources/immich/assets?limit=10", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert_eq!((body["next"].as_str(), body["smart"].as_bool()), (Some("p:2"), Some(false)));
    assert!(!body.to_string().contains("/data/upload"), "Immich's paths stay there");
    let (_, body) = e.json("GET", "/api/files/sources/immich/assets?q=sunset", None).await;
    assert_eq!(body["smart"].as_bool(), Some(true));
    let (_, body) = e.json("GET", &format!("/api/files/sources/immich/assets?album={ALBUM}&type=image"), None).await;
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    let last = mock.bodies.lock().unwrap().last().unwrap().1.clone();
    assert_eq!((&last["albumIds"], &last["type"]), (&json!([ALBUM]), &json!("IMAGE")));
    let (_, body) = e.json("GET", "/api/files/sources/immich/albums", None).await;
    assert_eq!(body["items"][0]["name"], "Summer trip");

    let (status, h, bytes) = e.raw("GET", &format!("/api/files/sources/immich/assets/{BEACH}/thumb?v=x"), &[], Body::empty()).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, b"RIFF-thumb-webp".as_slice()));
    assert_eq!((h["content-type"].to_str().unwrap(), h["cache-control"].to_str().unwrap()), ("image/webp", "private, max-age=86400"));
    assert_eq!(h["x-content-type-options"], "nosniff");
    let (status, _, _) = e.raw("GET", &format!("/api/files/sources/immich/assets/{BEACH}/thumb?size=original"), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, bytes) = e.raw("GET", &format!("/api/files/sources/immich/assets/{MISSING}/thumb"), &[], Body::empty()).await;
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "IMMICH_NOT_FOUND"));
    let (status, _, _) = e.raw("GET", "/api/files/sources/immich/assets/..%2F..%2Fserver/thumb", &[], Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let uri = format!("/api/files/sources/immich/assets/{BEACH}/original?download=1&name=beach.jpg");
    let (status, h, bytes) = e.raw("GET", &uri, &[], Body::empty()).await;
    assert_eq!((status, bytes.len()), (StatusCode::OK, picture().len()));
    assert!(h["content-disposition"].to_str().unwrap().starts_with("attachment;"));
    assert_eq!(h["content-security-policy"], crate::routes::untrusted::SANDBOX_CSP);
    let (status, h, bytes) = e.raw("GET", &format!("/api/files/sources/immich/assets/{BEACH}/original"), &[("range", "bytes=0-3")], Body::empty()).await;
    assert_eq!((status, bytes.len()), (StatusCode::PARTIAL_CONTENT, 4));
    assert!(h["content-range"].to_str().unwrap().starts_with("bytes 0-3/"));
    assert!(h["content-disposition"].to_str().unwrap().starts_with("inline;"));

    // Save to Files: the original, in *Saved from Immich*, linked to the asset.
    let (status, f) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH }))).await;
    assert_eq!(status, StatusCode::CREATED, "{f}");
    assert_eq!((f["name"].as_str(), f["mime"].as_str()), (Some("beach.jpg"), Some("image/jpeg")));
    let (_, list) = e.json("GET", "/api/files", None).await;
    assert_eq!(list["items"][0]["name"], crate::routes::files::SAVED_FROM_IMMICH);
    // Quick edits: the edited picture is the copy saved.
    let (status, f) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH, "name": "turned.jpg", "image_ops": [{ "op": "rotate_left" }] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{f}");
    let (_, _, bytes) = e.raw("GET", &format!("/api/files/{}/content", f["id"]), &[], Body::empty()).await;
    let img = image::load_from_memory(&bytes).unwrap();
    assert_eq!((img.width(), img.height()), (20, 40));
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH, "image_ops": [{ "op": "crop", "x": 2, "y": 0, "width": 1, "height": 1 }] }))).await;
    assert_eq!((status, code(&body)), (StatusCode::BAD_REQUEST, "FILES_IMAGE_BAD_OPS"));
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": MISSING }))).await;
    assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "IMMICH_NOT_FOUND"));
}

#[tokio::test]
async fn a_view_only_key_browses_but_does_not_download() {
    let base = serve(Mock::default()).await;
    let e = env(true);
    let (status, body) = e.connect(&base, VIEW_KEY).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!((body["account"]["can_download"].as_bool(), body["account"]["can_albums"].as_bool(), body["account"]["can_people"].as_bool()), (Some(false), Some(false), Some(false)));
    let (status, body) = e.json("GET", "/api/files/sources/immich/people", None).await;
    assert_eq!((status, body["error"]["detail"].as_str()), (StatusCode::FORBIDDEN, Some("person.read")));
    let (status, body) = e.json("GET", &format!("/api/files/sources/immich/timeline?person={PERSON}"), None).await;
    assert_eq!((status, body["error"]["detail"].as_str()), (StatusCode::FORBIDDEN, Some("person.read")));
    assert_eq!(e.raw("GET", &format!("/api/files/sources/immich/people/{PERSON}/thumb"), &[], Body::empty()).await.0, StatusCode::FORBIDDEN);
    // The months of the whole timeline need nothing more.
    assert_eq!(e.json("GET", "/api/files/sources/immich/timeline", None).await.0, StatusCode::OK);
    assert_eq!(e.json("GET", "/api/files/sources/immich/assets", None).await.0, StatusCode::OK);
    assert_eq!(e.raw("GET", &format!("/api/files/sources/immich/assets/{BEACH}/thumb"), &[], Body::empty()).await.0, StatusCode::OK);
    let (status, body) = e.json("GET", "/api/files/sources/immich/albums", None).await;
    assert_eq!((status, body["error"]["detail"].as_str()), (StatusCode::FORBIDDEN, Some("album.read")));
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH }))).await;
    assert_eq!((status, body["error"]["detail"].as_str()), (StatusCode::FORBIDDEN, Some("asset.download")));
}

const MB: u64 = 1024 * 1024;

#[tokio::test]
async fn a_save_that_cannot_fit_is_refused_before_it_is_fetched() {
    let mock = Mock::default();
    *mock.original.lock().unwrap() = picture();
    let base = serve(mock.clone()).await;
    // Over what the quota leaves (1 MB): 507, and Immich was never asked for the original.
    let e = env_for(USER, |c| c.files_quota_mb = 1);
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);
    mock.size.store(2 * MB, Ordering::SeqCst);
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH }))).await;
    assert_eq!((status, code(&body)), (StatusCode::INSUFFICIENT_STORAGE, "FILES_QUOTA_EXCEEDED"));
    // Over the upload limit: 413, also before.
    let e = env_for(USER, |c| c.files_max_upload_mb = 1);
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH }))).await;
    assert_eq!((status, code(&body)), (StatusCode::PAYLOAD_TOO_LARGE, "FILES_TOO_LARGE"));
    // A folder that is not there: 404, also before.
    mock.size.store(0, Ordering::SeqCst);
    let (status, _) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH, "parent_id": 999 }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(mock.downloads.load(Ordering::SeqCst), 0, "no original was fetched");
}

#[tokio::test]
async fn an_original_streams_into_files_within_the_upload_limit() {
    let mock = Mock::default();
    mock.chunked.store(true, Ordering::SeqCst);
    let base = serve(mock.clone()).await;
    let e = env_for(USER, |c| c.files_max_upload_mb = 1);
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);

    // Under the limit, in chunks without a length: saved whole.
    let data: Vec<u8> = (0..900 * 1024).map(|i| (i % 251) as u8).collect();
    *mock.original.lock().unwrap() = data.clone();
    let (status, f) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH }))).await;
    assert_eq!(status, StatusCode::CREATED, "{f}");
    assert_eq!(f["size"].as_u64(), Some(data.len() as u64));
    let (_, _, bytes) = e.raw("GET", &format!("/api/files/{}/content", f["id"]), &[], Body::empty()).await;
    assert!(bytes == data, "the bytes saved are Immich's");

    // Immich says it is small, then sends more than the limit: stopped while
    // it streams, and nothing is kept.
    *mock.original.lock().unwrap() = vec![7u8; (MB + 300 * 1024) as usize];
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH, "name": "big.jpg" }))).await;
    assert_eq!((status, code(&body)), (StatusCode::PAYLOAD_TOO_LARGE, "FILES_TOO_LARGE"));
    let (_, list) = e.json("GET", &format!("/api/files?parent={}", f["parent_id"]), None).await;
    assert!(!list.to_string().contains("big.jpg"), "{list}");

    // An original that breaks off: Immich's failure, without its address.
    let (status, body) = e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": crate::immich::test_support::BROKEN }))).await;
    assert_eq!((status, code(&body)), (StatusCode::BAD_GATEWAY, "IMMICH_UNREACHABLE"), "{body}");
    assert!(!body.to_string().contains("127.0.0.1"), "{body}");
    let (_, list) = e.json("GET", &format!("/api/files?parent={}", f["parent_id"]), None).await;
    assert!(!list.to_string().contains("broken.jpg"), "{list}");
}

#[tokio::test]
async fn saves_from_immich_take_turns() {
    let mock = Mock::default();
    *mock.original.lock().unwrap() = picture();
    mock.delay_ms.store(300, Ordering::SeqCst);
    let base = serve(mock.clone()).await;
    let e = env_for("carol@example.com", |_| {});
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);
    let saves = (0..5).map(|i| e.json("POST", "/api/files/sources/immich/save", Some(json!({ "asset_id": BEACH, "name": format!("p{i}.jpg"), "allow_duplicate": true }))));
    let done = futures::future::join_all(saves).await;
    assert!(done.iter().all(|(s, _)| *s == StatusCode::CREATED), "{done:?}");
    assert_eq!(mock.downloads.load(Ordering::SeqCst), 5);
    assert_eq!(mock.most.load(Ordering::SeqCst), crate::routes::files_immich::SAVES_PER_USER, "at most two originals at once per user");
}

#[tokio::test]
async fn settings_learn_when_the_key_no_longer_works() {
    let mock = Mock::default();
    let base = serve(mock.clone()).await;
    let e = env(true);
    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);
    let (_, body) = e.json("GET", "/api/files/sources/immich/account?check=1", None).await;
    assert!(body["problem"].is_null() && body["account"].is_object(), "{body}");
    // The key deleted in Immich: Settings (which asks Immich) says so; the
    // plain answer (Files, without asking) does not wait for Immich.
    mock.revoked.store(true, Ordering::SeqCst);
    let (status, body) = e.json("GET", "/api/files/sources/immich/account?check=1", None).await;
    assert_eq!((status, body["problem"].as_str()), (StatusCode::OK, Some("key_rejected")), "{body}");
    assert!(body["account"].is_object(), "still shown, to change the key");
    let (_, body) = e.json("GET", "/api/files/sources/immich/account", None).await;
    assert!(body["problem"].is_null(), "{body}");
}

/// Notes: *Insert image → From Immich* has the server fetch the photo into
/// the note's attachments (the browser never sends it again).
#[tokio::test]
async fn a_photo_is_attached_to_a_note_by_the_server() {
    let mock = Mock::default();
    *mock.original.lock().unwrap() = picture();
    let base = serve(mock.clone()).await;
    let e = env(true);
    let (status, note) = e.json("POST", "/api/notebook/notes", Some(json!({ "title": "Trip", "body": "" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{note}");
    let id = note["id"].as_str().unwrap().to_string();
    let uri = format!("/api/notebook/notes/{id}/attachments/from");
    let (status, body) = e.json("POST", &uri, Some(json!({ "immich_asset_id": BEACH }))).await;
    assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "IMMICH_NOT_CONNECTED"));

    assert_eq!(e.connect(&base, KEY).await.0, StatusCode::OK);
    let (status, a) = e.json("POST", &uri, Some(json!({ "immich_asset_id": BEACH }))).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    assert_eq!((a["name"].as_str(), a["mime"].as_str()), (Some("beach.jpg"), Some("image/jpeg")));
    let (status, _, bytes) = e.raw("GET", &format!("/api/notebook/attachments/{}", a["id"].as_str().unwrap()), &[], Body::empty()).await;
    assert_eq!((status, bytes), (StatusCode::OK, picture()));
    // Not a UUID, or not there.
    let (status, _) = e.json("POST", &uri, Some(json!({ "immich_asset_id": "../server" }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = e.json("POST", &uri, Some(json!({ "immich_asset_id": MISSING }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A key that may not download: the original is refused.
    assert_eq!(e.connect(&base, VIEW_KEY).await.0, StatusCode::OK);
    let (status, body) = e.json("POST", &uri, Some(json!({ "immich_asset_id": BEACH }))).await;
    assert_eq!((status, code(&body)), (StatusCode::FORBIDDEN, "IMMICH_PERMISSION"), "{body}");
}

/// Months to jump to, the people to filter by, and every filter in one search.
#[tokio::test]
async fn months_people_and_filters_together() {
    let mock = Mock::default();
    let base = serve(mock.clone()).await;
    let e = env(true);
    let (_, body) = e.connect(&base, KEY).await;
    assert_eq!(body["account"]["can_people"].as_bool(), Some(true));

    let (status, body) = e.json("GET", "/api/files/sources/immich/timeline", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["months"], json!([{"month": "2026-10", "count": 1}, {"month": "2026-09", "count": 1}]));
    let (_, body) = e.json("GET", &format!("/api/files/sources/immich/timeline?album={ALBUM}&person={PERSON}"), None).await;
    assert_eq!(body["months"], json!([{"month": "2026-10", "count": 1}]));
    let (status, _) = e.json("GET", "/api/files/sources/immich/timeline?person=../x", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = e.json("GET", "/api/files/sources/immich/people", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0], json!({"id": PERSON, "name": "Alex", "favorite": true, "version": "2026-12-01T10:00:00.000Z"}));
    assert_eq!(body["items"].as_array().unwrap().len(), 2, "hidden people are left out");
    assert!(!body.to_string().contains("/data/thumbs"), "Immich's paths stay there");
    let (status, h, bytes) = e.raw("GET", &format!("/api/files/sources/immich/people/{PERSON}/thumb?v=x"), &[], Body::empty()).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, b"face-jpeg".as_slice()));
    assert_eq!((h["content-type"].to_str().unwrap(), h["cache-control"].to_str().unwrap()), ("image/jpeg", "private, max-age=86400"));
    let (status, _, _) = e.raw("GET", &format!("/api/files/sources/immich/people/{MISSING}/thumb"), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A person and a month: only the photo with them, taken before November.
    let nov = 1_793_491_200; // 2026-11-01T00:00:00Z
    let (status, body) = e.json("GET", &format!("/api/files/sources/immich/assets?people={PERSON}&before={nov}&after=1"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect::<Vec<_>>(), [BEACH]);
    let sent = mock.bodies.lock().unwrap().last().unwrap().1.clone();
    assert_eq!((&sent["personIds"], &sent["takenBefore"], &sent["takenAfter"]), (&json!([PERSON]), &json!("2026-11-01T00:00:00.000Z"), &json!("1970-01-01T00:00:01.000Z")));
    // Before October: the beach photo is not there.
    let (_, body) = e.json("GET", &format!("/api/files/sources/immich/assets?people={PERSON}&before=1790812800"), None).await;
    assert_eq!(body["items"].as_array().unwrap().len(), 0);
    // Smart search with people and dates in the same request.
    let (_, body) = e.json("GET", &format!("/api/files/sources/immich/assets?q=sunset&people={PERSON}&after=1"), None).await;
    assert_eq!(body["smart"].as_bool(), Some(true));
    let (kind, sent) = mock.bodies.lock().unwrap().last().unwrap().clone();
    assert_eq!((kind.as_str(), &sent["query"], &sent["personIds"]), ("smart", &json!("sunset"), &json!([PERSON])));
    // Not ids, or too many: refused before Immich is asked.
    let (status, _) = e.json("GET", "/api/files/sources/immich/assets?people=../x", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let many = (0..11).map(|i| format!("00000000-0000-4000-8000-{i:012}")).collect::<Vec<_>>().join(",");
    let (status, _) = e.json("GET", &format!("/api/files/sources/immich/assets?people={many}"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // An album that is not an id: refused, not the whole timeline.
    let asked = mock.bodies.lock().unwrap().len();
    for bad in ["garbage", "../x"] {
        let (status, _) = e.json("GET", &format!("/api/files/sources/immich/assets?album={bad}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(mock.bodies.lock().unwrap().len(), asked, "Immich not asked");
}
