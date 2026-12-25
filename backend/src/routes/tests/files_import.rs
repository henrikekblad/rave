//! Imports into Files (`routes::files_import`) through the router: the
//! Files switch, a Takeout archive uploaded and unpacked in the background,
//! the size limit, one import at a time, Stop and Resume, forgetting a
//! finished import, and the Drive import without Google set up.

use super::*;
use serde_json::json;
use std::io::Write;

/// How long an import of the small test archive may take on a loaded
/// machine before a test gives up.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

/// The common `TestEnv` (Files on) with this file's helpers.
struct Env(TestEnv);

impl std::ops::Deref for Env {
    type Target = TestEnv;
    fn deref(&self) -> &TestEnv {
        &self.0
    }
}

/// Each test signs in as its own user: running imports are kept per (user
/// hash, job id) for the whole process (`files_import::ensure`), and job ids
/// start at 1 in every test's database, so tests sharing one user would
/// find, stop or replace each other's tasks.
fn env(change: impl FnOnce(&mut AppConfig)) -> Env {
    Env(TestEnv::builder(&unique_login("import")).files(true).config(change).build())
}

impl Env {
    async fn call(&self, method: &str, uri: &str, ct: &str, body: Body) -> (StatusCode, serde_json::Value) {
        let (status, _, bytes) = self.raw(method, uri, &[("content-type", ct)], body).await;
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    async fn upload(&self, query: &str, bytes: Vec<u8>) -> (StatusCode, serde_json::Value) {
        self.call("POST", &format!("/api/files/import/takeout{query}"), "application/zip", Body::from(bytes)).await
    }

    /// The import once it has left `running` and its background task has
    /// ended (the task still publishes the change after the job is marked
    /// done).
    async fn settled(&self, id: i64) -> serde_json::Value {
        let start = std::time::Instant::now();
        loop {
            let (_, v) = self.json("GET", "/api/files/import", None).await;
            let job = v["jobs"].as_array().unwrap().iter().find(|j| j["id"] == id).cloned().unwrap();
            if job["state"] != "running" && !crate::files_import::is_running(&self.hash, id) {
                return job;
            }
            assert!(start.elapsed() < DEADLINE, "the import did not finish within {DEADLINE:?}: {job}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

fn takeout() -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in [("Takeout/Drive/Work/notes.txt", &b"notes"[..]), ("Takeout/Drive/readme.md", b"# hi"), ("../../escape.txt", b"no")] {
        w.start_file(name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[tokio::test]
async fn off_unless_files_are_enabled() {
    let e = env(|c| c.files_enabled = false);
    let (status, v) = e.json("GET", "/api/files/import", None).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::NOT_FOUND, Some("FILES_DISABLED")));
}

#[tokio::test]
async fn a_takeout_archive_is_unpacked_into_one_folder() {
    let e = env(|_| {});
    let (status, v) = e.upload("?name=takeout-1.zip&folder=Google%20Drive%20(importerad%202026-12-14)", takeout()).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!((v["kind"].as_str(), v["archive_name"].as_str()), (Some("takeout"), Some("takeout-1.zip")));
    let id = v["id"].as_i64().unwrap();
    let job = e.settled(id).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!((job["counts"]["done"].as_i64(), job["reasons"]["unsafe_path"].as_i64()), (Some(2), Some(1)));
    let root = job["root_id"].as_i64().unwrap();
    assert_eq!(job["root_name"], "Google Drive (importerad 2026-12-14)");
    let (_, list) = e.json("GET", &format!("/api/files?parent={root}"), None).await;
    let names: Vec<&str> = list["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Work", "readme.md"]);
    // Forgotten once done; a running one cannot be.
    let (status, _) = e.json("DELETE", &format!("/api/files/import/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = e.json("GET", "/api/files/import", None).await;
    assert_eq!(v["jobs"].as_array().unwrap().len(), 0);
    assert!(!crate::files_import::is_running(&e.hash, id));
}

#[tokio::test]
async fn archives_over_the_upload_limit_are_refused_and_leave_nothing() {
    let e = env(|c| c.files_max_upload_mb = 1);
    let (status, v) = e.upload("?name=big.zip", vec![0u8; 1024 * 1024 + 1]).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::PAYLOAD_TOO_LARGE, Some("FILES_TOO_LARGE")));
    let (_, v) = e.json("GET", "/api/files/import", None).await;
    assert_eq!(v["jobs"].as_array().unwrap().len(), 0);
    assert_eq!(v["max_archive_bytes"], 1024 * 1024);
    let dir = std::path::Path::new(&e.data).join(&e.hash).join("files").join("import");
    assert_eq!(std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0), 0);
}

#[tokio::test]
async fn one_import_at_a_time_stop_and_resume() {
    let e = env(|_| {});
    // A job that stands running (as after a restart, before its task runs).
    let hash = e.hash.clone();
    let id = {
        let conn = test_open_db(&e.data, &hash);
        crate::files_import::db::create_takeout(&conn, "x.zip", "Imported", 1).unwrap().unwrap()
    };
    let (status, v) = e.upload("?name=second.zip", takeout()).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("FILES_IMPORT_BUSY")));
    let (status, v) = e.json("POST", &format!("/api/files/import/{id}/stop"), None).await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("stopped")));
    // Resumed: its archive is not there, so it ends with that error.
    let (status, _) = e.json("POST", &format!("/api/files/import/{id}/resume"), None).await;
    assert_eq!(status, StatusCode::OK);
    let job = e.settled(id).await;
    assert_eq!((job["state"].as_str(), job["error_code"].as_str()), (Some("error"), Some("FILES_IMPORT_NO_ARCHIVE")));
    let (status, _) = e.json("POST", "/api/files/import/999/stop", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_drive_import_needs_google_set_up() {
    let e = env(|_| {});
    let (status, v) = e.json("POST", "/api/files/import/drive", Some(json!({ "account_id": 1 }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("FILES_IMPORT_NO_GOOGLE")));
    let (_, v) = e.json("GET", "/api/files/import", None).await;
    assert_eq!(v["google_configured"], false);
}

#[tokio::test]
async fn a_paperless_import_refuses_private_hosts_and_never_echoes_the_token() {
    crate::files_import::paperless_api::install_for_tests();
    let e = env(|_| {});
    let token = "0123456789abcdef0123456789abcdef01234567";
    let (status, v) = e.json("POST", "/api/files/import/paperless", Some(json!({ "url": "http://10.0.0.5:8000", "token": token }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("FILES_IMPORT_URL_REFUSED")));
    assert!(!v.to_string().contains(token));
    let (status, v) = e.json("POST", "/api/files/import/paperless", Some(json!({ "url": "https://paperless.example.com", "token": "two words" }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("FILES_IMPORT_BAD_TOKEN")));
    let (_, v) = e.json("GET", "/api/files/import", None).await;
    assert_eq!(v["jobs"].as_array().map(Vec::len), Some(0));
    assert_eq!(v["paperless"], true);
}

#[tokio::test]
async fn starting_paperless_imports_is_limited_per_user() {
    crate::files_import::paperless_api::install_for_tests();
    let e = env(|_| {});
    // Nothing listens there: each start asks and fails.
    let body = json!({ "url": "http://127.0.0.1:9", "token": "0123456789abcdef0123456789abcdef01234567" });
    for _ in 0..20 {
        let (status, _) = e.json("POST", "/api/files/import/paperless", Some(body.clone())).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
    }
    let (status, v) = e.json("POST", "/api/files/import/paperless", Some(body)).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("FILES_IMPORT_TOO_MANY")));
}
