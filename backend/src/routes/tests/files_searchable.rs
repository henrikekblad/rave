//! *Make searchable* on files already in Files (`routes::files_searchable`)
//! through the router: what it is offered on, a file, a folder job's
//! summary, stopping and resuming, files it does nothing for, and *Read
//! the text again*, and a file's read text (`routes::files_text`).

use super::*;
use crate::files::searchable_job as sj;
use serde_json::json;

const USER: &str = "alice@example.com";

/// A worker that, by what it is given: says a typed PDF has text, fails on
/// `broken`, waits on `slow`, on `gate=<path>` marks `<path>.started` and
/// waits until `<path>` is there, and else makes "a searchable PDF" (a
/// quick look says yes).
const WORKER: &str = r#"d=$(cat); case "$d" in
  *typed*) echo HasText >&2; exit 67;;
  *broken*) exit 3;;
esac
case " $* " in *" --probe "*) exit 0;; esac
case "$d" in *slow*) sleep 0.3;; esac
case "$d" in *gate=*) g=${d#*gate=}; g=${g%% *}; : > "$g.started"; while [ ! -e "$g" ]; do sleep 0.01; done;; esac
printf '%%PDF-1.7 searchable\n%%%%EOF\n'"#;

struct Env {
    _data: TempDir,
    _static: TempDir,
    app: Router,
    auth: (String, String, String),
    services: AppServices,
    hash: String,
    data: String,
}

/// Files on, and the OCR a script (`set_test_env`: this test's thread).
fn env(ocr: bool) -> Env {
    let t = TestEnv::builder(USER)
        .config(|c| {
            c.files_enabled = true;
            c.ocr_min_image_bytes = 1;
        })
        .build();
    let s = &t.services;
    let maker = crate::files::searchable::Maker {
        config: s.config.clone(),
        pools: s.db_pool_manager.clone(),
        server_db: s.server_db.clone(),
        events: s.event_bus.clone(),
    };
    let worker = crate::ocr::Ocr::new("/bin/sh".into(), vec!["-c".into(), WORKER.into(), "sh".into()], "/x".into(), "swe+eng".into(), &s.config);
    sj::set_test_env(ocr.then(|| sj::Env { maker: Arc::new(maker), ocr: Arc::new(worker), engine: Some(s.search_engine.clone()) }));
    let app = create_router(t.services.clone());
    Env { _data: t.data_dir, _static: t.static_dir, app, auth: t.auth, services: t.services, hash: t.hash, data: t.data }
}

impl Drop for Env {
    fn drop(&mut self) {
        sj::set_test_env(None);
    }
}

impl Env {
    async fn json(&self, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/json");
        for (name, value) in auth_headers(&self.auth.0, &self.auth.1, &self.auth.2) {
            req = req.header(name, value);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// Upload `name` with `data` into `folder` (the top: `None`); its id.
    async fn upload(&self, folder: Option<i64>, name: &str, data: &[u8]) -> i64 {
        let boundary = "XboundaryX";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut req = Request::builder()
            .method("POST")
            // Copies of a content are wanted here (no duplicate check).
            .uri(folder.map_or_else(|| "/api/files?duplicates=allow".to_string(), |f| format!("/api/files?parent={f}&duplicates=allow")))
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", format!("multipart/form-data; boundary={boundary}"));
        for (n, v) in auth_headers(&self.auth.0, &self.auth.1, &self.auth.2) {
            req = req.header(n, v);
        }
        let res = self.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
        let status = res.status();
        let v: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v["files"][0]["id"].as_i64().unwrap()
    }

    async fn folder(&self, parent: Option<i64>, name: &str) -> i64 {
        let (status, v) = self.json("POST", "/api/files/folders", Some(json!({ "parent_id": parent, "name": name }))).await;
        assert!(status.is_success(), "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn name(&self, id: i64) -> String {
        self.json("GET", &format!("/api/files/{id}"), None).await.1["file"]["name"].as_str().unwrap().to_string()
    }

    /// The job, once it has ended.
    async fn ended(&self, id: &str) -> serde_json::Value {
        for _ in 0..500 {
            let (_, v) = self.json("GET", "/api/files/searchable/jobs", None).await;
            let job = v["jobs"].as_array().unwrap().iter().find(|j| j["id"] == id).cloned().unwrap();
            if job["state"] != "running" {
                return job;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the job did not end");
    }
}

#[tokio::test]
async fn offered_on_scans_and_pictures_only() {
    let e = env(true);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let scan = e.upload(None, "scan.pdf", b"%PDF-1.4 scan").await;
    let typed = e.upload(None, "offer.pdf", b"%PDF-1.4 typed").await;
    let notes = e.upload(None, "notes.txt", b"notes").await;
    let dir = e.folder(None, "Receipts").await;
    let (status, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [photo, scan, typed, notes, dir] }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["candidates"], json!([photo, scan]));
    assert_eq!(v["unknown"], json!([]));
    assert_eq!(v["status"][typed.to_string()], "has_text");
    assert_eq!(v["status"][notes.to_string()], "not_a_scan");
    assert_eq!(v["status"][dir.to_string()], "not_a_scan");

    // Made: no longer offered.
    let (status, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "files", "ids": [photo] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{job}");
    assert_eq!(job["title"], "receipt.jpg");
    let job = e.ended(job["id"].as_str().unwrap()).await;
    assert_eq!(job["counts"]["made"], 1, "{job}");
    assert_eq!(e.name(photo).await, "receipt.pdf");
    let (_, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [photo] }))).await;
    assert_eq!((v["candidates"].clone(), v["status"][photo.to_string()].clone()), (json!([]), json!("made")));
    assert_eq!(v["rereadable"], json!([photo]), "its text can still be read again");
    let (_, v) = e.json("GET", &format!("/api/files/{photo}/versions"), None).await;
    assert_eq!(v["versions"].as_array().unwrap().len(), 2, "{v}");
}

#[tokio::test]
async fn without_ocr_nothing_is_offered_or_started() {
    let e = env(false);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let (status, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [photo] }))).await;
    assert_eq!((status, v["candidates"].clone()), (StatusCode::OK, json!([])));
    let (status, v) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "all" }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("FILES_NO_OCR")));
    let (_, v) = e.json("GET", "/api/files/searchable/jobs", None).await;
    assert_eq!((v["ocr"].clone(), v["jobs"].clone()), (json!(false), json!([])));
}

#[tokio::test]
async fn a_folder_job_says_how_each_scan_ended() {
    let e = env(true);
    let dir = e.folder(None, "Receipts").await;
    let a = e.upload(Some(dir), "a.jpg", b"photo a").await;
    let typed = e.upload(Some(dir), "offer.pdf", b"%PDF-1.4 typed").await;
    let broken = e.upload(Some(dir), "broken.jpg", b"broken photo").await;
    let _letter = e.upload(Some(dir), "letter.txt", b"a letter").await;
    let sub = e.folder(Some(dir), "2026").await;
    let b = e.upload(Some(sub), "b.png", b"photo b").await;

    // Without its subfolders: the folder's own scans only, the text file not counted.
    let (status, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "folder", "id": dir, "subfolders": false }))).await;
    assert_eq!(status, StatusCode::CREATED, "{job}");
    assert_eq!(job["title"], "Receipts");
    let job = e.ended(job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done");
    assert_eq!((job["total"].clone(), job["done"].clone()), (json!(3), json!(3)));
    assert_eq!(job["counts"], json!({ "made": 1, "already_text": 1, "not_readable": 0, "quota_full": 0, "too_large": 0, "failed": 1 }));
    assert_eq!((e.name(a).await, e.name(typed).await, e.name(broken).await, e.name(b).await), ("a.pdf".into(), "offer.pdf".into(), "broken.jpg".into(), "b.png".into()));

    // With them: what was made is not made again; the failed one is tried again.
    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "folder", "id": dir, "subfolders": true }))).await;
    let job = e.ended(job["id"].as_str().unwrap()).await;
    assert_eq!(job["counts"], json!({ "made": 1, "already_text": 2, "not_readable": 0, "quota_full": 0, "too_large": 0, "failed": 1 }));
    assert_eq!(e.name(b).await, "b.pdf");

    // Dismissed once ended.
    let id = job["id"].as_str().unwrap();
    let (status, _) = e.json("DELETE", &format!("/api/files/searchable/jobs/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = e.json("GET", "/api/files/searchable/jobs", None).await;
    assert_eq!(v["jobs"].as_array().unwrap().len(), 1);
    // A folder that is not one.
    let (status, _) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "folder", "id": a, "subfolders": true }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn files_it_does_nothing_for_are_skipped() {
    let e = env(true);
    let notes = e.upload(None, "notes.txt", b"notes").await;
    let typed = e.upload(None, "offer.pdf", b"%PDF-1.4 typed").await;
    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "files", "ids": [notes, typed, 9999] }))).await;
    let job = e.ended(job["id"].as_str().unwrap()).await;
    assert_eq!((job["total"].clone(), job["title"].clone()), (json!(2), json!("")));
    assert_eq!(job["counts"], json!({ "made": 0, "already_text": 1, "not_readable": 1, "quota_full": 0, "too_large": 0, "failed": 0 }));
    let (_, v) = e.json("GET", &format!("/api/files/{notes}/versions"), None).await;
    assert_eq!(v["versions"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn stop_and_resume() {
    let e = env(true);
    let mut ids = Vec::new();
    for i in 0..6 {
        ids.push(e.upload(None, &format!("slow {i}.jpg"), format!("slow photo {i}").as_bytes()).await);
    }
    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "all" }))).await;
    let id = job["id"].as_str().unwrap().to_string();
    let (status, v) = e.json("POST", &format!("/api/files/searchable/jobs/{id}/stop"), None).await;
    assert_eq!((status, v["cancel_requested"].clone()), (StatusCode::OK, json!(true)));
    let job = e.ended(&id).await;
    assert_eq!(job["state"], "cancelled");
    let stopped_at = job["done"].as_u64().unwrap();
    assert!(stopped_at < 6, "{job}");
    // A running job cannot be dismissed; a stopped one resumes where it stood.
    let (status, v) = e.json("POST", &format!("/api/files/searchable/jobs/{id}/resume"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, _) = e.json("DELETE", &format!("/api/files/searchable/jobs/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let job = e.ended(&id).await;
    assert_eq!((job["state"].clone(), job["done"].clone(), job["counts"]["made"].clone()), (json!("done"), json!(6), json!(6)));
    for id in ids {
        assert!(e.name(id).await.ends_with(".pdf"));
    }
}

/// *Read the text again*: offered on scans and pictures, made or not, with
/// text or not; their contents are queued for the Files search's reader
/// (the OCR) before the backfill, copies too.
#[tokio::test]
async fn read_the_text_again() {
    let e = env(true);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let copy = e.upload(None, "receipt copy.jpg", b"photo of a receipt").await;
    let typed = e.upload(None, "offer.pdf", b"%PDF-1.4 typed").await;
    let notes = e.upload(None, "notes.txt", b"notes").await;
    // The Files search has read them (what the reader does at a change).
    let ix = crate::files::text::Indexer::new(e.services.search_engine.clone(), e.services.db_pool_manager.clone(), e.data.clone(), None);
    ix.sync(&e.hash, crate::search::files::PRIO_BACKFILL).await.unwrap();
    let files = e.services.search_engine.open_files_index(&e.hash).unwrap();
    for d in files.due(i64::MAX, 100).unwrap() {
        files.set_result(&d.sha, &crate::search::files::Outcome::Text("blurred".into())).unwrap();
    }
    assert!(files.due(i64::MAX, 100).unwrap().is_empty());

    let (status, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [photo, typed, notes] }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["rereadable"], json!([photo, typed]), "{v}");

    let (status, v) = e.json("POST", "/api/files/searchable/read-again", Some(json!({ "ids": [photo, typed, notes, 9999] }))).await;
    assert_eq!((status, v["queued"].clone()), (StatusCode::OK, json!(3)), "{v}");
    let mut due: Vec<(i64, u64)> = files.due(i64::MAX, 100).unwrap().iter().map(|d| (d.file_id, d.prio)).collect();
    due.sort_unstable();
    let change = crate::search::files::PRIO_CHANGE;
    assert_eq!(due, [(photo, change), (copy, change), (typed, change)]);
}

#[tokio::test]
async fn read_the_text_again_needs_the_ocr() {
    let e = env(false);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let (_, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [photo] }))).await;
    assert_eq!(v["rereadable"], json!([]));
    let (status, v) = e.json("POST", "/api/files/searchable/read-again", Some(json!({ "ids": [photo] }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("FILES_NO_OCR")));
}

/// Four photos the worker holds at `gate` (see [`WORKER`]), a job started
/// on them, and its id once the worker is on its first file.
async fn gated_job(e: &Env, gate: &std::path::Path) -> String {
    for i in 0..4 {
        e.upload(None, &format!("held {i}.jpg"), format!("gate={} photo {i}", gate.display()).as_bytes()).await;
    }
    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "all" }))).await;
    let started = gate.with_extension("started");
    for _ in 0..1000 {
        if started.exists() {
            return job["id"].as_str().unwrap().to_string();
        }
        // Listing starts it, when another test's job (the same user) held
        // the worker as it was started.
        e.json("GET", "/api/files/searchable/jobs", None).await;
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the worker did not start");
}

impl Env {
    async fn stop(&self, id: &str) {
        let (_, v) = self.json("POST", &format!("/api/files/searchable/jobs/{id}/stop"), None).await;
        assert_eq!(v["cancel_requested"], json!(true), "{v}");
    }

    async fn resume(&self, id: &str) -> serde_json::Value {
        let (status, v) = self.json("POST", &format!("/api/files/searchable/jobs/{id}/resume"), None).await;
        assert_eq!((status, v["cancel_requested"].clone()), (StatusCode::OK, json!(false)), "{v}");
        v
    }

    async fn ends_done(&self, id: &str) {
        let job = self.ended(id).await;
        assert_eq!((job["state"].clone(), job["done"].clone()), (json!("done"), json!(4)), "{job}");
    }
}

/// *Resume* while a job is still stopping (the files under way not done
/// yet): it goes on to the end rather than stopping anyway.
#[tokio::test]
async fn resume_while_stopping_goes_on() {
    let e = env(true);
    let dir = TempDir::new().unwrap();
    let gate = dir.path().join("open");
    let id = gated_job(&e, &gate).await;
    e.stop(&id).await;
    e.resume(&id).await;
    std::fs::write(&gate, b"").unwrap();
    e.ends_done(&id).await;
}

/// *Resume* once the stopping job has ended: started again, it goes on
/// where it stood.
#[tokio::test]
async fn resume_after_stopping_goes_on() {
    let e = env(true);
    let dir = TempDir::new().unwrap();
    let gate = dir.path().join("open");
    let id = gated_job(&e, &gate).await;
    e.stop(&id).await;
    std::fs::write(&gate, b"").unwrap();
    assert_eq!(e.ended(&id).await["state"], "cancelled");
    e.resume(&id).await;
    e.ends_done(&id).await;
}

/// *Resume* just as the stopping job ends (the worker has read that it is
/// to stop and is about to record it): either it goes on or it is started
/// again, never answered OK and then left stopped (card #255).
#[tokio::test]
async fn resume_as_stopping_ends_goes_on() {
    let e = env(true);
    let dir = TempDir::new().unwrap();
    let gate = dir.path().join("open");
    let id = gated_job(&e, &gate).await;
    e.stop(&id).await;
    sj::HOLD_END.insert(id.clone(), std::time::Duration::from_millis(300));
    std::fs::write(&gate, b"").unwrap();
    for _ in 0..500 {
        if !sj::HOLD_END.contains_key(&id) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(!sj::HOLD_END.contains_key(&id), "the worker did not reach the job's end");
    e.resume(&id).await;
    e.ends_done(&id).await;
}

/// What a look found (a PDF whose quick look crashed, kept as not
/// readable) is forgotten by *Read the text again*: it is looked at anew.
#[tokio::test]
async fn read_again_forgets_a_failed_look() {
    let e = env(true);
    let scan = e.upload(None, "scan.pdf", b"%PDF-1.4 scan").await;
    let ix = crate::files::text::Indexer::new(e.services.search_engine.clone(), e.services.db_pool_manager.clone(), e.data.clone(), None);
    ix.sync(&e.hash, crate::search::files::PRIO_BACKFILL).await.unwrap();
    let sha = crate::files::filter_save::sha256_hex(b"%PDF-1.4 scan");
    let s = sha.clone();
    crate::db::pool::with_user_db(&e.services.db_pool_manager, &e.hash, move |c| {
        crate::files::searchable::set_look(c, &s, crate::files::searchable::Look::NotReadable).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (_, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [scan] }))).await;
    assert_eq!(v["status"][scan.to_string()], "not_readable", "{v}");
    let (status, _) = e.json("POST", "/api/files/searchable/read-again", Some(json!({ "ids": [scan] }))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = e.json("POST", "/api/files/searchable/check", Some(json!({ "ids": [scan] }))).await;
    assert_eq!(v["status"][scan.to_string()], "candidate", "looked at anew: {v}");
}

/// *Try the failed ones again* (Resume on a done job): refused when none
/// failed, else the failed files go back in line.
#[tokio::test]
async fn resume_on_a_done_job_needs_failed_files() {
    let e = env(true);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let broken = e.upload(None, "broken.jpg", b"broken photo").await;
    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "files", "ids": [photo] }))).await;
    let id = job["id"].as_str().unwrap().to_string();
    assert_eq!(e.ended(&id).await["state"], "done");
    let (status, _) = e.json("POST", &format!("/api/files/searchable/jobs/{id}/resume"), None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (_, job) = e.json("POST", "/api/files/searchable/jobs", Some(json!({ "kind": "files", "ids": [broken] }))).await;
    let id = job["id"].as_str().unwrap().to_string();
    assert_eq!(e.ended(&id).await["counts"]["failed"], 1);
    let (status, v) = e.json("POST", &format!("/api/files/searchable/jobs/{id}/resume"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // It fails again (the worker still does), counted once.
    let job = e.ended(&id).await;
    assert_eq!((job["state"].clone(), job["done"].clone(), job["counts"]["failed"].clone()), (json!("done"), json!(1), json!(1)), "{job}");
}

/// A file's read text (`GET /api/files/{id}/text`): waiting before the
/// Files search read it, then the text of the current version (or none
/// found); the old text while it is read again; nothing for a folder; 404
/// for a file that is not there.
#[tokio::test]
async fn a_files_read_text() {
    use crate::search::files::Outcome;
    let e = env(true);
    let photo = e.upload(None, "receipt.jpg", b"photo of a receipt").await;
    let blank = e.upload(None, "blank.png", b"blank picture").await;
    let folder = e.folder(None, "Receipts").await;

    let (status, v) = e.json("GET", &format!("/api/files/{photo}/text"), None).await;
    assert_eq!((status, v["state"].as_str()), (StatusCode::OK, Some("pending")), "{v}");

    let ix = crate::files::text::Indexer::new(e.services.search_engine.clone(), e.services.db_pool_manager.clone(), e.data.clone(), None);
    ix.sync(&e.hash, crate::search::files::PRIO_BACKFILL).await.unwrap();
    let files = e.services.search_engine.open_files_index(&e.hash).unwrap();
    let sha = |b: &[u8]| crate::files::filter_save::sha256_hex(b);
    files.set_result(&sha(b"photo of a receipt"), &Outcome::Text("Total 12.50".into())).unwrap();
    files.set_result(&sha(b"blank picture"), &Outcome::Nothing).unwrap();

    let (_, versions) = e.json("GET", &format!("/api/files/{photo}/versions"), None).await;
    let current = versions["versions"].as_array().unwrap().iter().find(|v| v["current"] == json!(true)).unwrap().clone();
    let (_, v) = e.json("GET", &format!("/api/files/{photo}/text"), None).await;
    assert_eq!(v["state"], "ready", "{v}");
    assert_eq!(v["text"], "Total 12.50");
    assert_eq!((v["truncated"].clone(), v["total_bytes"].clone(), v["reading_again"].clone()), (json!(false), json!(11), json!(false)));
    assert_eq!((v["version_id"].clone(), v["version_created_at"].clone()), (current["id"].clone(), current["created_at"].clone()));

    let (_, v) = e.json("GET", &format!("/api/files/{blank}/text"), None).await;
    assert_eq!((v["state"].as_str(), v["text"].clone()), (Some("none"), json!(null)), "{v}");
    let (_, v) = e.json("GET", &format!("/api/files/{folder}/text"), None).await;
    assert_eq!(v["state"], "none", "{v}");
    let (status, _) = e.json("GET", "/api/files/9999/text", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Read again: the text read before until the new one is in.
    let (status, _) = e.json("POST", "/api/files/searchable/read-again", Some(json!({ "ids": [photo] }))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = e.json("GET", &format!("/api/files/{photo}/text"), None).await;
    assert_eq!((v["state"].as_str(), v["text"].as_str(), v["reading_again"].clone()), (Some("ready"), Some("Total 12.50"), json!(true)), "{v}");
}
