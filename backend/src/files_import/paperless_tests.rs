//! The Paperless-ngx import against an in-process fake of its REST API:
//! listing in pages, the original and the archive copy as versions, every
//! kind of custom field, notes, tags, types and correspondents made, the
//! ASN conflict, matching rules and saved views, running again (only what
//! is new), Stop and Resume (also between a document's two downloads), the
//! dry run writing nothing, the token refused and never shown, private
//! hosts, the mapping helpers, and V159 keeping the earlier imports.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as AxPath, Query as AxQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use serde_json::{json, Value};

use super::db::{self, item};
use super::paperless::{self as pp, Lists, Matching, PField, PNamed};
use super::paperless_api as pa;
use super::*;
use crate::files::db as fdb;
use crate::files::docs::store as ds;

const USER: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
const TOKEN: &str = "0123456789abcdef0123456789abcdef01234567";
const TOP: &str = "Paperless-ngx (imported 2026-12-22)";

#[derive(Clone)]
struct Doc {
    meta: Value,
    original: Vec<u8>,
    original_type: &'static str,
    archive: Option<Vec<u8>>,
    notes: Vec<Value>,
}

#[derive(Default)]
struct Mock {
    docs: BTreeMap<i64, Doc>,
    lists: HashMap<&'static str, Vec<Value>>,
    page_size: usize,
    /// Document pages asked for (by listings of more than one).
    pages: Vec<u32>,
    /// Downloads per (document, original).
    downloads: HashMap<(i64, bool), u32>,
    /// The next downloads of these (document, original) fail with 503.
    fail_download: Vec<(i64, bool)>,
    /// Every Authorization header seen.
    auth_seen: Vec<String>,
    /// Lists answering 403.
    forbidden: Vec<&'static str>,
    /// The document pages always name a next page (empty past the end).
    endless: bool,
    /// A document's details answer 401 (the token deleted meanwhile).
    refuse_details: bool,
}

type Shared = Arc<Mutex<Mock>>;

fn authorized(st: &mut Mock, h: &HeaderMap) -> bool {
    let a = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    st.auth_seen.push(a.clone());
    a == format!("Token {TOKEN}")
}

fn versioned(v: Value) -> Response {
    let mut r = Json(v).into_response();
    r.headers_mut().insert("x-api-version", "9".parse().unwrap());
    r
}

fn page_of(all: Vec<Value>, q: &HashMap<String, String>, size: usize) -> Value {
    let page: usize = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let size = q.get("page_size").and_then(|p| p.parse::<usize>().ok()).unwrap_or(size).min(size.max(1));
    let start = (page - 1) * size;
    let results: Vec<Value> = all.iter().skip(start).take(size).cloned().collect();
    let next = (start + size < all.len()).then(|| format!("http://elsewhere/api/x/?page={}", page + 1));
    json!({ "count": all.len(), "next": next, "previous": null, "results": results })
}

async fn list(State(st): State<Shared>, h: HeaderMap, AxPath(what): AxPath<String>, AxQuery(q): AxQuery<HashMap<String, String>>) -> Response {
    let mut st = st.lock().unwrap();
    if !authorized(&mut st, &h) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"detail": "Invalid token."}))).into_response();
    }
    if st.forbidden.iter().any(|f| *f == what) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if what == "documents" {
        let mut all: Vec<Value> = st.docs.values().map(|d| d.meta.clone()).collect();
        // As Paperless: `fields=` keeps only those (a field the import
        // forgets to ask for is missing, as it is from a real server).
        if let Some(keep) = q.get("fields") {
            let keep: Vec<&str> = keep.split(',').collect();
            for d in &mut all {
                if let Some(o) = d.as_object_mut() {
                    o.retain(|k, _| keep.contains(&k.as_str()));
                }
            }
        }
        if q.get("page_size").map(String::as_str) == Some("1") {
            return versioned(page_of(all, &q, 1));
        }
        let page: u32 = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
        st.pages.push(page);
        let ps = st.page_size;
        let mut v = page_of(all, &q, ps);
        if st.endless {
            v["next"] = json!(format!("http://elsewhere/api/x/?page={}", page + 1));
        }
        return versioned(v);
    }
    let Some(all) = st.lists.get(what.as_str()).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    versioned(page_of(all, &q, 100))
}

async fn doc(State(st): State<Shared>, h: HeaderMap, AxPath((id, rest)): AxPath<(i64, String)>, AxQuery(q): AxQuery<HashMap<String, String>>) -> Response {
    let mut st = st.lock().unwrap();
    if !authorized(&mut st, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if st.refuse_details {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(d) = st.docs.get(&id).cloned() else { return (StatusCode::NOT_FOUND, Json(json!({"detail": "No Document matches the given query."}))).into_response() };
    match rest.as_str() {
        "" => {
            let mut m = d.meta.clone();
            if m.get("content").is_none() {
                m["content"] = json!(format!("Text of {}", d.meta["title"].as_str().unwrap_or_default()));
            }
            versioned(m)
        }
        "notes" => versioned(Value::Array(d.notes.clone())),
        "metadata" => versioned(json!({
            "original_size": d.original.len(),
            "original_mime_type": d.original_type,
            "has_archive_version": d.archive.is_some(),
            "archive_size": d.archive.as_ref().map(|a| a.len()),
        })),
        "download" => {
            let original = q.get("original").map(String::as_str) == Some("true");
            *st.downloads.entry((id, original)).or_default() += 1;
            if let Some(at) = st.fail_download.iter().position(|x| *x == (id, original)) {
                st.fail_download.remove(at);
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            match (original, &d.archive) {
                (false, Some(a)) => ([("content-type", "application/pdf")], a.clone()).into_response(),
                _ => ([("content-type", d.original_type)], d.original.clone()).into_response(),
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn doc_root(st: State<Shared>, h: HeaderMap, AxPath(id): AxPath<i64>, q: AxQuery<HashMap<String, String>>) -> Response {
    doc(st, h, AxPath((id, String::new())), q).await
}

async fn serve(mock: Mock) -> (String, Shared) {
    let shared: Shared = Arc::new(Mutex::new(mock));
    let app = axum::Router::new()
        .route("/sub/api/{what}/", get(list))
        .route("/sub/api/documents/{id}/", get(doc_root))
        .route("/sub/api/documents/{id}/{rest}/", get(doc))
        .with_state(Arc::clone(&shared));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}/sub"), shared)
}

fn pdf(tag: &str) -> Vec<u8> {
    format!("%PDF-1.4 {tag}").into_bytes()
}

/// Three documents (two pages of two): an invoice PDF with an archive copy,
/// every field kind, tags, a note and ASN 1; a JPEG receipt with an archive
/// copy; a text without one.
fn paperless() -> Mock {
    let mut m = Mock { page_size: 2, ..Mock::default() };
    m.lists.insert(
        "tags",
        vec![
            json!({"id": 1, "name": "Bills", "color": "#a6cee3", "match": "invoice \"due date\"", "matching_algorithm": 1, "is_insensitive": true}),
            json!({"id": 2, "name": "Home", "color": "#1f78b4", "match": "", "matching_algorithm": 0, "is_insensitive": true}),
            json!({"id": 3, "name": "Guess", "color": "#b2df8a", "match": "", "matching_algorithm": 6, "is_insensitive": true}),
        ],
    );
    m.lists.insert(
        "correspondents",
        vec![json!({"id": 5, "name": "Example Power Ltd", "match": "^Example Power", "matching_algorithm": 4, "is_insensitive": true})],
    );
    m.lists.insert(
        "document_types",
        vec![
            json!({"id": 7, "name": "Invoice", "match": "invoice total", "matching_algorithm": 2, "is_insensitive": false}),
            json!({"id": 8, "name": "Receipt", "match": "recipt", "matching_algorithm": 5, "is_insensitive": true}),
        ],
    );
    m.lists.insert(
        "custom_fields",
        vec![
            json!({"id": 11, "name": "Invoice number", "data_type": "string"}),
            json!({"id": 12, "name": "Pages", "data_type": "integer"}),
            json!({"id": 13, "name": "Weight", "data_type": "float"}),
            json!({"id": 14, "name": "Amount", "data_type": "monetary", "extra_data": {"default_currency": "SEK"}}),
            json!({"id": 15, "name": "Due", "data_type": "date"}),
            json!({"id": 16, "name": "Paid", "data_type": "boolean"}),
            json!({"id": 17, "name": "Portal", "data_type": "url"}),
            json!({"id": 18, "name": "Category", "data_type": "select", "extra_data": {"select_options": [{"id": "aa1", "label": "Energy"}, {"id": "bb2", "label": "Water"}]}}),
            json!({"id": 19, "name": "Related", "data_type": "documentlink"}),
            json!({"id": 20, "name": "Summary", "data_type": "longtext"}),
        ],
    );
    m.lists.insert("storage_paths", vec![json!({"id": 1, "name": "By year", "path": "{created_year}/{title}"})]);
    m.lists.insert(
        "saved_views",
        vec![
            json!({"id": 1, "name": "Power bills", "filter_rules": [{"rule_type": 6, "value": "1"}, {"rule_type": 3, "value": "5"}, {"rule_type": 9, "value": "2026-01-01"}]}),
            json!({"id": 2, "name": "Inbox", "filter_rules": [{"rule_type": 5, "value": "true"}]}),
        ],
    );
    let long = "x".repeat(2500);
    m.docs.insert(
        1,
        Doc {
            meta: json!({
                "id": 1, "title": "Power bill March", "correspondent": 5, "document_type": 7, "storage_path": 1, "tags": [1, 2],
                "created": "2026-03-04", "modified": "2026-03-05T10:00:00+01:00", "archive_serial_number": 1,
                "original_file_name": "scan_0001.PDF", "archived_file_name": "2026-03-04 Power bill March.pdf",
                "custom_fields": [
                    {"field": 11, "value": "INV-42"}, {"field": 12, "value": 3}, {"field": 13, "value": 1.5},
                    {"field": 14, "value": "SEK123.45"}, {"field": 15, "value": "2026-04-01"}, {"field": 16, "value": true},
                    {"field": 17, "value": "https://portal.example.com/inv/42"}, {"field": 18, "value": "aa1"},
                    {"field": 19, "value": [2]}, {"field": 20, "value": long}
                ],
                "notes": [{"id": 9, "note": "Paid by card", "created": "2026-03-06T08:30:00Z", "user": {"id": 1, "username": "alex", "first_name": "Alex", "last_name": "Example"}}]
            }),
            original: pdf("original 1"),
            original_type: "application/pdf",
            archive: Some(pdf("archive 1")),
            notes: vec![],
        },
    );
    m.docs.insert(
        2,
        Doc {
            meta: json!({
                "id": 2, "title": "Coffee receipt", "correspondent": null, "document_type": 8, "tags": [], "created": "2026-02-01T09:00:00+01:00",
                "modified": "2026-02-01T09:00:00+01:00", "archive_serial_number": null, "original_file_name": "IMG_2001.jpg",
                "archived_file_name": "Coffee receipt.pdf", "custom_fields": []
            }),
            original: b"\xff\xd8\xff jpeg receipt".to_vec(),
            original_type: "image/jpeg",
            archive: Some(pdf("archive 2")),
            notes: vec![],
        },
    );
    m.docs.insert(
        3,
        Doc {
            meta: json!({
                "id": 3, "title": "Notes/plain", "content": "", "correspondent": null, "document_type": null, "tags": [3], "created": "2025-12-24",
                "modified": "2025-12-24T09:00:00Z", "archive_serial_number": null, "original_file_name": "notes.txt", "archived_file_name": null,
                "custom_fields": [{"field": 18, "value": null}]
            }),
            original: b"plain notes".to_vec(),
            original_type: "text/plain",
            archive: None,
            // An older server: notes asked for on their own.
            notes: vec![json!({"id": 4, "note": "Kept for the holidays", "created": "2025-12-25T10:00:00Z", "user": 1})],
        },
    );
    m
}

struct Fx {
    _tmp: tempfile::TempDir,
    env: Env,
    mock: Shared,
    url: String,
}

async fn fixture(mock: Mock) -> Fx {
    let (url, mock) = serve(mock).await;
    pa::install_for_tests();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let pools = Arc::new(crate::db::pool::DbPoolManager::new(dir.clone(), 2, Duration::from_secs(600), 10));
    let mut config = crate::config::AppConfig::test_defaults();
    config.data_dir = dir.clone();
    config.files_enabled = true;
    config.files_max_upload_mb = 5;
    let env = Env {
        config: Arc::new(config),
        pools,
        server_db: Arc::new(crate::db::server::ServerDb::open(&dir).unwrap()),
        events: Arc::new(EventBus::new()),
        google: None,
        drive_api: String::new(),
        http: reqwest::Client::new(),
    };
    Fx { _tmp: tmp, env, mock, url }
}

impl Fx {
    async fn q<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static) -> T {
        crate::db::pool::with_user_db(&self.env.pools, USER, f).await.unwrap()
    }

    async fn start_with(&self, options: pp::PaperlessOptions, dry: bool, root: Option<i64>, token: &str) -> i64 {
        let pl = pa::global().unwrap();
        let base = pl.check_url(&self.url).unwrap();
        let source = pa::source_of(&base);
        let start = db::PaperlessStart {
            token_enc: pl.seal(USER, &source, token),
            source,
            url: base.as_str().trim_end_matches('/').to_string(),
            options: serde_json::to_string(&options).unwrap(),
            root_id: root,
            root_name: TOP.to_string(),
            dry_run: dry,
            keep_root: root.is_none(),
        };
        self.q(move |c| db::start_paperless(c, &start, now())).await.unwrap().id
    }

    async fn start(&self) -> i64 {
        self.start_with(pp::PaperlessOptions::default(), false, None, TOKEN).await
    }

    async fn run(&self, id: i64) -> Outcome {
        run_once(&self.env, USER, id, &mut RunState::default(), &AtomicBool::new(false)).await
    }

    async fn view(&self, id: i64) -> FilesImportView {
        self.q(move |c| view(c, &db::job(c, id)?.unwrap())).await
    }

    async fn job(&self, id: i64) -> db::Job {
        self.q(move |c| db::job(c, id)).await.unwrap()
    }

    /// Every live item in Files by its path.
    async fn tree(&self) -> BTreeMap<String, fdb::FileRow> {
        let rows = self.q(|c| fdb::all(c).map_err(|e| format!("{e:?}"))).await;
        let by_id: HashMap<i64, fdb::FileRow> = rows.iter().map(|r| (r.id, r.clone())).collect();
        rows.into_iter()
            .filter(|r| r.trashed_at.is_none())
            .map(|r| {
                let mut parts = vec![r.name.clone()];
                let mut up = r.parent_id;
                while let Some(p) = up.and_then(|id| by_id.get(&id)) {
                    parts.push(p.name.clone());
                    up = p.parent_id;
                }
                parts.reverse();
                (parts.join("/"), r)
            })
            .collect()
    }

    /// The versions' bytes, oldest first, with their pinned mark and maker.
    async fn versions(&self, id: i64) -> Vec<(Vec<u8>, bool, String)> {
        let mut v = self.q(move |c| fdb::versions(c, id).map_err(|e| format!("{e:?}"))).await;
        v.reverse();
        let store = crate::files::store::Store::of(&self.env.config, USER).unwrap();
        v.into_iter().map(|v| (std::fs::read(store.blob_path(&v.sha256)).unwrap(), v.pinned, v.created_by)).collect()
    }

    fn downloads(&self, id: i64, original: bool) -> u32 {
        self.mock.lock().unwrap().downloads.get(&(id, original)).copied().unwrap_or(0)
    }
}

fn p(s: &str) -> String {
    format!("{TOP}/{s}")
}

fn rules_of(c: &Connection) -> Result<Vec<crate::files::docs::rules::DocRule>, String> {
    crate::files::docs::rules::list(c).map_err(|e| format!("{e:?}"))
}

#[tokio::test]
async fn imports_documents_with_versions_fields_tags_and_notes() {
    let fx = fixture(paperless()).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    let names: Vec<&str> = tree.keys().map(String::as_str).collect();
    for want in ["Power bill March.pdf", "Coffee receipt.pdf", "Notes_plain.txt"] {
        assert!(tree.contains_key(&p(want)), "{want} missing in {names:?}");
    }
    // Pages of two were read in turn.
    assert_eq!(fx.mock.lock().unwrap().pages, [1, 2]);

    // The original first (pinned), the archive copy current; a picture's name ends in .pdf.
    let bill = &tree[&p("Power bill March.pdf")];
    let v = fx.versions(bill.id).await;
    assert_eq!(v.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), [pdf("original 1"), pdf("archive 1")]);
    assert!(v[0].1, "the original is pinned");
    assert_eq!(v[1].2, crate::files::searchable::CREATED_BY);
    let receipt = &tree[&p("Coffee receipt.pdf")];
    assert_eq!(receipt.mime, "application/pdf");
    let v = fx.versions(receipt.id).await;
    assert_eq!(v[0].0, b"\xff\xd8\xff jpeg receipt");
    assert_eq!(v.len(), 2);
    let plain = &tree[&p("Notes_plain.txt")];
    assert_eq!(fx.versions(plain.id).await.len(), 1);
    assert_eq!(bill.modified_at, chrono::DateTime::parse_from_rfc3339("2026-03-05T10:00:00+01:00").unwrap().timestamp());

    // Document fields.
    let bid = bill.id;
    let d = fx.q(move |c| ds::document(c, bid).map_err(|e| format!("{e:?}"))).await;
    assert_eq!(d.summary.date.as_deref(), Some("2026-03-04"));
    assert_eq!(d.summary.correspondent.as_deref(), Some("Example Power Ltd"));
    assert_eq!(d.summary.doc_type.as_deref(), Some("Invoice"));
    assert_eq!(d.summary.asn, Some(1));
    let values: BTreeMap<String, (String, String)> = d.fields.iter().map(|f| (f.name.clone(), (f.value.clone(), f.currency.clone()))).collect();
    let val = |n: &str| values.get(n).map(|v| v.0.as_str());
    assert_eq!(val("Invoice number"), Some("INV-42"));
    assert_eq!(val("Pages"), Some("3"));
    assert_eq!(val("Weight"), Some("1.5"));
    assert_eq!(values.get("Amount"), Some(&("123.45".to_string(), "SEK".to_string())));
    assert_eq!(val("Due"), Some("2026-04-01"));
    assert_eq!(val("Paid"), Some("true"));
    assert_eq!(val("Portal"), Some("https://portal.example.com/inv/42"));
    assert_eq!(val("Category"), Some("Energy"));
    assert!(val("Related").is_none() && val("Summary").is_none());
    // The date was set by hand: date reading leaves it; the rules do not run.
    let (auto, processed): (i64, Option<i64>) = fx
        .q(move |c| c.query_row("SELECT date_auto, processed_at FROM file_documents WHERE file_id = ?1", [bid], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string()))
        .await;
    assert_eq!(auto, 0);
    assert!(processed.is_some_and(|t| t > 0), "processed with Paperless' text");
    // No text at Paperless: Rave's rules run once text is read here.
    let pid = plain.id;
    assert!(fx.q(move |c| ds::is_awaiting_text(c, pid).map_err(|e| format!("{e:?}"))).await);
    // Notes: who and when in the text; a long text field became a note.
    let notes: Vec<String> = d.notes.iter().map(|n| n.body.clone()).collect();
    assert!(notes.iter().any(|n| n.starts_with("Paid by card") && n.contains("Alex Example, 2026-03-06 08:30 UTC")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("Summary:\nxxx")), "{notes:?}");
    assert!(d.notes.iter().all(|n| n.author == "import"));
    let pid = plain.id;
    let pnotes = fx.q(move |c| ds::notes(c, pid).map_err(|e| format!("{e:?}"))).await;
    assert_eq!(pnotes.len(), 1);
    assert!(pnotes[0].body.starts_with("Kept for the holidays"));
    assert_eq!(pnotes[0].created_at, chrono::DateTime::parse_from_rfc3339("2025-12-25T10:00:00Z").unwrap().timestamp());

    // Tags with their colours.
    let tags = fx.q(move |c| fdb::tags_of(c, &[bid]).map_err(|e| format!("{e:?}"))).await;
    let mut t: Vec<(String, String)> = tags[&bid].iter().map(|t| (t.name.clone(), t.color.clone())).collect();
    t.sort();
    assert_eq!(t, [("Bills".to_string(), "#a6cee3".to_string()), ("Home".to_string(), "#1f78b4".to_string())]);

    // Rules: made turned off; fuzzy and auto listed. Saved views; storage paths.
    let rules = fx.q(rules_of).await;
    let by_name: BTreeMap<String, &crate::files::docs::rules::DocRule> = rules.iter().map(|r| (r.name.clone(), r)).collect();
    let bills = by_name["Paperless tag: Bills"];
    assert!(!bills.enabled && !bills.match_all);
    assert_eq!(bills.conditions.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(), ["invoice", "due date"]);
    let power = by_name["Paperless correspondent: Example Power Ltd"];
    assert_eq!((power.conditions[0].kind.as_str(), power.conditions[0].value.as_str()), ("regex", "^Example Power"));
    assert!(by_name["Paperless document type: Invoice"].match_all);
    assert_eq!(rules.len(), 3);
    let v = fx.view(id).await;
    let r = v.report.clone().unwrap();
    let left: BTreeMap<String, Option<String>> = r.rules.iter().map(|x| (x.name.clone(), x.reason.clone())).collect();
    assert_eq!(left["Paperless tag: Guess"].as_deref(), Some("auto"));
    assert_eq!(left["Paperless document type: Receipt"].as_deref(), Some("fuzzy"));
    assert_eq!(left["Paperless document type: Invoice"].as_deref(), Some("case_insensitive_here"));
    let views = fx
        .q(|c| {
            let mut st = c.prepare("SELECT name, query FROM saved_searches WHERE kind = 'files'").map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
        })
        .await;
    assert_eq!(views, [("Power bills".to_string(), "tag:Bills correspondent:\"Example Power Ltd\" after:2026-01-01".to_string())]);
    assert!(r.saved_views.iter().any(|v| v.name == "Inbox" && v.reason.as_deref() == Some("unsupported_filter")));
    assert_eq!(r.storage_paths, ["By year"]);
    assert!(r.fields_left_out.iter().any(|f| f.name == "Related" && f.reason == "documentlink"));
    assert_eq!(r.tags.new, ["Bills", "Home", "Guess"]);
    assert_eq!(r.notes, 2);
    assert_eq!((v.counts.done, v.counts.skipped, v.counts.failed), (3, 0, 0));
    assert_eq!(v.state, "done");
    // The token is gone once the import is done.
    assert!(fx.job(id).await.token_enc.is_none());
    assert!(!v.needs_token, "a done import needs nothing");
    let seen = fx.mock.lock().unwrap().auth_seen.clone();
    assert!(seen.iter().all(|a| a == &format!("Token {TOKEN}")));
}

#[tokio::test]
async fn a_folder_per_type_and_originals_only() {
    let fx = fixture(paperless()).await;
    let target = fx.q(|c| fdb::create_folder(c, None, "Archive", now()).map(|f| f.id).map_err(|e| format!("{e:?}"))).await;
    let id = fx.start_with(pp::PaperlessOptions { archive_current: false, per_type: true, ..Default::default() }, false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    let names: Vec<&str> = tree.keys().map(String::as_str).collect();
    for want in ["Archive/Invoice/Power bill March.pdf", "Archive/Receipt/Coffee receipt.jpg", "Archive/Notes_plain.txt"] {
        assert!(tree.contains_key(want), "{want} missing in {names:?}");
    }
    let receipt = &tree["Archive/Receipt/Coffee receipt.jpg"];
    assert_eq!(fx.versions(receipt.id).await.len(), 1);
    assert_eq!(fx.downloads(1, false), 0, "no archive copy asked for");
}

#[tokio::test]
async fn an_asn_another_file_has_is_kept_there_and_reported() {
    let fx = fixture(paperless()).await;
    fx.q(|c| {
        let content = fdb::NewContent { sha256: "ab".repeat(32), size: 3, mime: "text/plain".into(), created_by: "web".into(), note: None, source: "upload".into() };
        let (f, _) = fdb::add_file(c, None, "binder.txt", &content, fdb::OnExisting::Rename, None, now()).map_err(|e| format!("{e:?}"))?;
        ds::apply(c, f.id, &ds::DocChange { asn: Some(Some(1)), ..Default::default() }, now()).map_err(|e| format!("{e:?}"))
    })
    .await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let r = fx.view(id).await.report.unwrap();
    assert_eq!(r.asn_conflicts.len(), 1);
    assert_eq!((r.asn_conflicts[0].asn, r.asn_conflicts[0].title.as_str(), r.asn_conflicts[0].other.as_str()), (1, "Power bill March", "binder.txt"));
    let tree = fx.tree().await;
    let bid = tree[&p("Power bill March.pdf")].id;
    let d = fx.q(move |c| ds::document(c, bid).map_err(|e| format!("{e:?}"))).await;
    assert_eq!(d.summary.asn, None);
    assert_eq!(d.summary.doc_type.as_deref(), Some("Invoice"), "the rest is set");
}

#[tokio::test]
async fn running_again_brings_only_new_documents() {
    let fx = fixture(paperless()).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let files = fx.tree().await.len();
    assert_eq!(fx.start().await, id, "the same job runs again");
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.tree().await.len(), files);
    assert_eq!(fx.downloads(1, true), 1);
    assert_eq!(fx.q(rules_of).await.len(), 3, "rules are not made twice");
    // A new document at the source: only it comes.
    {
        let mut m = fx.mock.lock().unwrap();
        let mut d = m.docs[&3].clone();
        d.meta["id"] = json!(4);
        d.meta["title"] = json!("Later letter");
        d.original = b"a later letter".to_vec();
        m.docs.insert(4, d);
    }
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    assert_eq!(tree.len(), files + 1);
    assert!(tree.contains_key(&p("Later letter.txt")));
    assert_eq!(fx.downloads(1, true), 1);
    // The import forgotten, its files still here: skipped as duplicates.
    assert!(fx.q(move |c| db::delete_job(c, id)).await);
    let id2 = fx.start().await;
    assert_eq!(fx.run(id2).await, Outcome::Done);
    assert_eq!(fx.tree().await.len(), files + 1);
    assert_eq!(fx.view(id2).await.reasons.get(super::DUPLICATE), Some(&4));
}

#[tokio::test]
async fn running_again_goes_into_the_earlier_folder_unless_another_is_asked_for() {
    let fx = fixture(paperless()).await;
    let target = fx.q(|c| fdb::create_folder(c, None, "Archive", now()).map(|f| f.id).map_err(|e| format!("{e:?}"))).await;
    let id = fx.start_with(pp::PaperlessOptions::default(), false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let again = |keep_root: bool, name: &str| {
        let pl = pa::global().unwrap();
        let base = pl.check_url(&fx.url).unwrap();
        let source = pa::source_of(&base);
        db::PaperlessStart {
            token_enc: pl.seal(USER, &source, TOKEN),
            source,
            url: base.as_str().trim_end_matches('/').to_string(),
            options: "{}".into(),
            root_id: None,
            root_name: name.to_string(),
            dry_run: false,
            keep_root,
        }
    };
    // No folder chosen: the one of the first run, not a new dated one.
    let s = again(true, "Paperless-ngx (imported 2027-01-05)");
    fx.q(move |c| db::start_paperless(c, &s, now())).await.unwrap();
    let j = fx.job(id).await;
    assert_eq!((j.root_id, j.root_name.as_deref()), (Some(target), Some(TOP)));
    {
        let mut m = fx.mock.lock().unwrap();
        let mut d = m.docs[&3].clone();
        d.meta["id"] = json!(4);
        d.meta["title"] = json!("Later letter");
        d.original = b"a later letter".to_vec();
        m.docs.insert(4, d);
    }
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert!(fx.tree().await.contains_key("Archive/Later letter.txt"));
    // A new folder asked for.
    let s = again(false, "Paperless-ngx (imported 2027-01-05)");
    fx.q(move |c| db::start_paperless(c, &s, now())).await.unwrap();
    let j = fx.job(id).await;
    assert_eq!((j.root_id, j.root_name.as_deref()), (None, Some("Paperless-ngx (imported 2027-01-05)")));
}

#[tokio::test]
async fn rules_and_views_deleted_after_an_import_are_not_made_again() {
    let fx = fixture(paperless()).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    // The user deletes a rule and the saved view the import made.
    fx.q(|c| {
        let bills = rules_of(c)?.into_iter().find(|r| r.name == "Paperless tag: Bills").unwrap();
        crate::files::docs::rules::delete(c, bills.id).map_err(|e| format!("{e:?}"))?;
        c.execute("DELETE FROM saved_searches WHERE kind = 'files'", []).map_err(|e| e.to_string())
    })
    .await;
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let names: Vec<String> = fx.q(rules_of).await.into_iter().map(|r| r.name).collect();
    assert!(!names.contains(&"Paperless tag: Bills".to_string()), "{names:?}");
    assert_eq!(names.len(), 2);
    let views: i64 = fx.q(|c| c.query_row("SELECT COUNT(*) FROM saved_searches WHERE kind = 'files'", [], |r| r.get(0)).map_err(|e| e.to_string())).await;
    assert_eq!(views, 0);
    let r = fx.view(id).await.report.unwrap();
    assert!(r.rules.iter().any(|x| x.name == "Paperless tag: Bills" && x.reason.as_deref() == Some("deleted")));
    assert!(r.saved_views.iter().any(|x| x.name == "Power bills" && x.reason.as_deref() == Some("deleted")));
    // A dry run says so too.
    let dry = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    assert_eq!(fx.run(dry).await, Outcome::Done);
    let r = fx.view(dry).await.report.unwrap();
    assert!(r.rules.iter().any(|x| x.name == "Paperless tag: Bills" && x.reason.as_deref() == Some("deleted")));
    // The choices still read as they were.
    assert_eq!(fx.view(id).await.options, Some(pp::PaperlessOptions::default()));
}

/// A file `name` in `parent` with these bytes (as an upload or an earlier import made it).
async fn file_with(fx: &Fx, parent: Option<i64>, name: &'static str, bytes: &'static [u8], mime: &'static str) -> i64 {
    fx.q(move |c| {
        let sha = crate::files::filter_save::sha256_hex(bytes);
        let content = fdb::NewContent { sha256: sha, size: bytes.len() as u64, mime: mime.into(), created_by: "web".into(), note: None, source: "upload".into() };
        let (f, _) = fdb::add_file(c, parent, name, &content, fdb::OnExisting::Rename, None, now()).map_err(|e| format!("{e:?}"))?;
        Ok(f.id)
    })
    .await
}

async fn folder(fx: &Fx, parent: Option<i64>, name: &'static str) -> i64 {
    fx.q(move |c| fdb::create_folder(c, parent, name, now()).map(|f| f.id).map_err(|e| format!("{e:?}"))).await
}

#[tokio::test]
async fn a_document_already_in_the_target_folder_fills_in_what_the_file_lacks() {
    let fx = fixture(paperless()).await;
    let target = folder(&fx, None, "Archive").await;
    let below = folder(&fx, Some(target), "Older").await;
    // The receipt's original is a file in the target (a folder below it), with a correspondent of its own.
    let existing = file_with(&fx, Some(below), "receipt.jpg", b"\xff\xd8\xff jpeg receipt", "image/jpeg").await;
    fx.q(move |c| {
        let mine = ds::find_or_add(c, ds::List::Correspondents, "Corner Cafe", now()).map_err(|e| format!("{e:?}"))?;
        ds::apply(c, existing, &ds::DocChange { correspondent_id: Some(Some(mine)), ..Default::default() }, now()).map_err(|e| format!("{e:?}"))
    })
    .await;
    fx.mock.lock().unwrap().docs.get_mut(&2).unwrap().meta["correspondent"] = json!(5);
    let id = fx.start_with(pp::PaperlessOptions::default(), false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    assert!(!tree.contains_key("Archive/Coffee receipt.pdf"), "not brought again");
    let d = fx.q(move |c| ds::document(c, existing).map_err(|e| format!("{e:?}"))).await;
    assert_eq!(d.summary.correspondent.as_deref(), Some("Corner Cafe"), "what was set stays");
    assert_eq!(d.summary.doc_type.as_deref(), Some("Receipt"), "what was empty is filled in");
    assert_eq!(d.summary.date.as_deref(), Some("2026-02-01"));
    let processed: Option<i64> =
        fx.q(move |c| c.query_row("SELECT processed_at FROM file_documents WHERE file_id = ?1", [existing], |r| r.get(0)).map_err(|e| e.to_string())).await;
    assert_eq!(processed, None, "whether the rules ran stays as it was");
    let v = fx.view(id).await;
    let r = v.report.unwrap();
    assert_eq!((r.matched_existing, r.also_elsewhere), (1, 0));
    assert_eq!(v.reasons.get(super::DUPLICATE), Some(&1));
    let it = fx.q(move |c| db::get_item(c, id, "doc:2")).await.unwrap();
    assert_eq!(it.local_id, Some(existing));
    // Run again: still skipped, nothing more made.
    let files = tree.len();
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.tree().await.len(), files);
    assert_eq!(fx.downloads(2, true), 1, "a skip for the folder's own file is not tried again");
}

#[tokio::test]
async fn a_document_whose_content_is_elsewhere_is_added_to_the_target_on_the_same_bytes() {
    let fx = fixture(paperless()).await;
    let drive = folder(&fx, None, "Drive").await;
    let target = folder(&fx, None, "Archive").await;
    // The receipt's original came with another import, into another folder.
    let elsewhere = file_with(&fx, Some(drive), "IMG_2001.jpg", b"\xff\xd8\xff jpeg receipt", "image/jpeg").await;
    let sha = crate::files::filter_save::sha256_hex(b"\xff\xd8\xff jpeg receipt");
    let used_before = fx.q(|c| fdb::usage(c).map(|u| u.used as i64).map_err(|e| format!("{e:?}"))).await;
    let id = fx.start_with(pp::PaperlessOptions::default(), false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    let names: Vec<&str> = tree.keys().map(String::as_str).collect();
    let made = tree.get("Archive/Coffee receipt.pdf").unwrap_or_else(|| panic!("not in the target: {names:?}"));
    // Its original is the same stored bytes: one blob, used twice.
    let v = fx.versions(made.id).await;
    assert_eq!(v[0].0, b"\xff\xd8\xff jpeg receipt");
    let s2 = sha.clone();
    let (rows, refs): (i64, i64) =
        fx.q(move |c| c.query_row("SELECT COUNT(*), COALESCE(SUM(refcount), 0) FROM file_blobs WHERE sha256 = ?1", [&s2], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())).await;
    assert_eq!((rows, refs), (1, 2));
    // The quota counts the bytes once: what grew is the other documents and the archive copies.
    let used_after = fx.q(|c| fdb::usage(c).map(|u| u.used as i64).map_err(|e| format!("{e:?}"))).await;
    let others = (pdf("original 1").len() + pdf("archive 1").len() + pdf("archive 2").len() + b"plain notes".len()) as i64;
    assert_eq!(used_after - used_before, others);
    // The document's fields are on the new file; the file elsewhere is as it was.
    let mid = made.id;
    let d = fx.q(move |c| ds::document(c, mid).map_err(|e| format!("{e:?}"))).await;
    assert_eq!((d.summary.doc_type.as_deref(), d.summary.date.as_deref()), (Some("Receipt"), Some("2026-02-01")));
    let o = fx.q(move |c| ds::document(c, elsewhere).map_err(|e| format!("{e:?}"))).await;
    assert_eq!((o.summary.doc_type.as_deref(), o.summary.date.as_deref()), (None, None), "left as it was");
    assert_eq!(tree["Drive/IMG_2001.jpg"].id, elsewhere);
    // Counted as brought, with where the content was.
    let view = fx.view(id).await;
    assert_eq!((view.counts.done, view.counts.skipped), (3, 0));
    assert!(view.not_imported.is_empty());
    let r = view.report.unwrap();
    assert_eq!((r.matched_existing, r.also_elsewhere), (0, 1));
    let e = &r.elsewhere[0];
    assert_eq!((e.title.as_str(), e.file_id, e.other_id, e.other_name.as_str()), ("Coffee receipt", made.id, elsewhere, "IMG_2001.jpg"));
    assert_eq!((e.other_folder_id, e.other_folder.as_str()), (Some(drive), "Drive"));
    let it = fx.q(move |c| db::get_item(c, id, "doc:2")).await.unwrap();
    assert_eq!((it.state.as_str(), it.local_id), (item::DONE, Some(made.id)));

    // Run again: the ledger knows the file it made; nothing new.
    let files = fx.tree().await.len();
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.tree().await.len(), files);
    assert_eq!(fx.downloads(2, true), 1);
    // The copy deleted here: not brought again, as any document deleted after its import.
    fx.q(move |c| fdb::trash(c, mid, now()).map(|_| ()).map_err(|e| format!("{e:?}"))).await;
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert!(!fx.tree().await.contains_key("Archive/Coffee receipt.pdf"));
    assert_eq!(fx.downloads(2, true), 1);
}

#[tokio::test]
async fn documents_an_earlier_version_skipped_for_content_elsewhere_come_on_the_next_run() {
    let fx = fixture(paperless()).await;
    let drive = folder(&fx, None, "Drive").await;
    let target = folder(&fx, None, "Archive").await;
    let elsewhere = file_with(&fx, Some(drive), "IMG_2001.jpg", b"\xff\xd8\xff jpeg receipt", "image/jpeg").await;
    let id = fx.start_with(pp::PaperlessOptions::default(), false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    // As an earlier version left it: the copy not made, the document skipped for the file elsewhere.
    let made = fx.tree().await["Archive/Coffee receipt.pdf"].id;
    fx.q(move |c| {
        fdb::trash(c, made, now()).map_err(|e| format!("{e:?}"))?;
        c.execute(
            "UPDATE files_import_items SET state = 'skipped', reason = 'duplicate', local_id = ?2, imported_modified = NULL, imported_md5 = NULL WHERE job_id = ?1 AND item_id = 'doc:2'",
            rusqlite::params![id, elsewhere],
        )
        .map_err(|e| e.to_string())
    })
    .await;
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert!(fx.tree().await.contains_key("Archive/Coffee receipt.pdf"), "brought into the folder now");
    let v = fx.view(id).await;
    assert_eq!((v.counts.done, v.counts.skipped), (3, 0));
    assert_eq!(v.report.unwrap().also_elsewhere, 1);
}

#[tokio::test]
async fn stop_and_resume_also_between_the_two_downloads() {
    let fx = fixture(paperless()).await;
    // The archive copy of the first document fails once: the job waits.
    fx.mock.lock().unwrap().fail_download.push((1, false));
    let id = fx.start().await;
    match fx.run(id).await {
        Outcome::Wait { reason, .. } => assert_eq!(reason, "backoff"),
        o => panic!("{o:?}"),
    }
    // Its original is in, the ledger knows; nothing else yet.
    let it = fx.q(move |c| db::get_item(c, id, "doc:1")).await.unwrap();
    assert_eq!((it.state.as_str(), it.imported_modified.as_deref()), (item::PENDING, Some("original")));
    // Stop: Resume goes on where it stood.
    fx.q(move |c| db::stop(c, id, now())).await;
    assert_eq!(fx.run(id).await, Outcome::Stopped);
    let v = fx.view(id).await;
    assert_eq!(v.state, "stopped");
    assert!(!v.needs_token, "a stopped import keeps its token");
    assert!(fx.q(move |c| db::resume(c, id, now())).await);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.downloads(1, true), 1, "the original came once");
    assert_eq!(fx.downloads(1, false), 2);
    let tree = fx.tree().await;
    let bill = &tree[&p("Power bill March.pdf")];
    assert_eq!(fx.versions(bill.id).await.len(), 2);
    assert_eq!(tree.len(), 4);
}

#[tokio::test]
async fn a_document_gone_before_its_archive_copy_came_stays_imported() {
    let fx = fixture(paperless()).await;
    fx.mock.lock().unwrap().fail_download.push((1, false));
    let id = fx.start().await;
    assert!(matches!(fx.run(id).await, Outcome::Wait { .. }));
    fx.mock.lock().unwrap().docs.remove(&1);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let it = fx.q(move |c| db::get_item(c, id, "doc:1")).await.unwrap();
    assert_eq!((it.state.as_str(), it.reason.as_deref(), it.imported_modified.as_deref()), (item::DONE, None, None));
    let tree = fx.tree().await;
    assert_eq!(it.local_id, Some(tree[&p("Power bill March.pdf")].id));
    assert_eq!(fx.view(id).await.counts.done, 3);
}

#[tokio::test]
async fn a_dry_run_reports_and_writes_nothing() {
    let fx = fixture(paperless()).await;
    let before = fx.q(|c| crate::db::tags::all_tags(c).map(|t| t.len()).map_err(String::from)).await;
    let id = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let v = fx.view(id).await;
    assert!(v.dry_run);
    let r = v.report.unwrap();
    assert_eq!((r.documents, r.listed, r.with_archive, r.already_imported), (3, 3, 2, 0));
    let bytes = (pdf("original 1").len() + pdf("archive 1").len() + b"\xff\xd8\xff jpeg receipt".len() + pdf("archive 2").len() + b"plain notes".len()) as u64;
    assert_eq!(r.bytes, bytes);
    assert_eq!(r.notes, 1, "the notes the listing names");
    assert_eq!(r.tags.new, ["Bills", "Home", "Guess"]);
    assert!(r.nested_tags.is_empty());
    assert_eq!(r.types.new, ["Invoice", "Receipt"]);
    assert_eq!(r.fields.new.len(), 9);
    assert!(r.rules.iter().any(|x| x.name == "Paperless tag: Bills" && !x.created && x.reason.is_none()));
    assert!(r.saved_views.iter().any(|x| x.name == "Power bills" && !x.created && x.query.is_some()));
    // Nothing written.
    let counts: (i64, i64, i64, i64, i64) = fx
        .q(|c| {
            c.query_row(
                "SELECT (SELECT COUNT(*) FROM files), (SELECT COUNT(*) FROM doc_types), (SELECT COUNT(*) FROM doc_field_defs),
                        (SELECT COUNT(*) FROM doc_rules), (SELECT COUNT(*) FROM saved_searches WHERE kind = 'files')",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|e| e.to_string())
        })
        .await;
    assert_eq!(counts, (0, 0, 0, 0, 0));
    assert_eq!(fx.q(|c| crate::db::tags::all_tags(c).map(|t| t.len()).map_err(String::from)).await, before);
    assert_eq!(fx.downloads(1, true) + fx.downloads(1, false), 0);
    let items: i64 = fx.q(move |c| c.query_row("SELECT COUNT(*) FROM files_import_items WHERE job_id = ?1", [id], |r| r.get(0)).map_err(|e| e.to_string())).await;
    assert_eq!(items, 0);
    // After an import, a dry run counts what was brought; the old dry run went.
    let real = fx.start().await;
    assert_eq!(fx.run(real).await, Outcome::Done);
    assert!(fx.q(move |c| db::job(c, id)).await.is_none());
    let dry = fx.start_with(pp::PaperlessOptions { archive_current: false, per_type: false, ..Default::default() }, true, None, TOKEN).await;
    assert_eq!(fx.run(dry).await, Outcome::Done);
    let r = fx.view(dry).await.report.unwrap();
    assert_eq!((r.already_imported, r.bytes, r.tags.new.len()), (3, 0, 0));
}

#[tokio::test]
async fn a_refused_token_stops_the_job_and_is_never_shown() {
    let fx = fixture(paperless()).await;
    let wrong = "ffffffffffffffffffffffffffffffffffffffff";
    let id = fx.start_with(pp::PaperlessOptions::default(), false, None, wrong).await;
    assert!(matches!(fx.run(id).await, Outcome::Failed(_)));
    let v = fx.view(id).await;
    assert_eq!((v.state.as_str(), v.error_code.as_deref()), ("error", Some(pa::codes::BAD_TOKEN)));
    assert!(v.needs_token, "the refused token is forgotten");
    let shown = serde_json::to_string(&v).unwrap();
    assert!(!shown.contains(wrong) && !shown.contains(TOKEN));
    assert!(!v.error.unwrap_or_default().contains("127.0.0.1"));
    // Start again with the right token: the same job goes on.
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let conn = pa::Conn { base: url::Url::parse("https://paperless.example.com").unwrap(), token: TOKEN.into(), version: None };
    assert!(!format!("{conn:?}").contains(TOKEN));
    // Sealed, the token is not in the row.
    let pl = pa::global().unwrap();
    let sealed = pl.seal(USER, "paperless:https://p.example.com", TOKEN);
    assert!(!sealed.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()));
    assert_eq!(pl.open(USER, "paperless:https://p.example.com", &sealed).as_deref(), Some(TOKEN));
    assert_eq!(pl.open(USER, "paperless:https://other.example.com", &sealed), None, "bound to its server");
}

#[tokio::test]
async fn a_server_that_always_names_a_next_page_does_not_keep_the_listing_going() {
    let mut m = paperless();
    m.endless = true;
    let fx = fixture(m).await;
    let id = fx.start().await;
    let done = tokio::time::timeout(Duration::from_secs(30), fx.run(id)).await.expect("the listing ends");
    assert_eq!(done, Outcome::Done);
    assert_eq!(fx.view(id).await.counts.done, 3);
    let dry = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    assert_eq!(tokio::time::timeout(Duration::from_secs(30), fx.run(dry)).await.expect("the dry run ends"), Outcome::Done);
}

#[tokio::test]
async fn a_token_refused_while_the_import_runs_is_forgotten_too() {
    let mut m = paperless();
    m.refuse_details = true;
    let fx = fixture(m).await;
    let id = fx.start().await;
    assert!(matches!(fx.run(id).await, Outcome::Failed(_)));
    let v = fx.view(id).await;
    assert_eq!(v.error_code.as_deref(), Some(pa::codes::BAD_TOKEN));
    assert!(fx.job(id).await.token_enc.is_none(), "the refused token is not kept");
    assert!(v.needs_token);
}

#[tokio::test]
async fn a_token_that_cannot_be_opened_any_more_is_asked_for_again() {
    let fx = fixture(paperless()).await;
    let id = fx.start().await;
    // Sealed with another key (the key file replaced).
    fx.q(move |c| c.execute("UPDATE files_import_jobs SET token_enc = ?2 WHERE id = ?1", rusqlite::params![id, vec![2u8; 60]]).map_err(|e| e.to_string())).await;
    assert!(matches!(fx.run(id).await, Outcome::Failed(_)));
    let v = fx.view(id).await;
    assert_eq!(v.error_code.as_deref(), Some(pa::codes::TOKEN_NEEDED));
    assert!(v.needs_token, "Resume would only fail again");
}

#[tokio::test]
async fn a_stopped_imports_token_is_forgotten_after_a_week() {
    let fx = fixture(paperless()).await;
    let id = fx.start().await;
    fx.q(move |c| db::stop(c, id, now())).await;
    let age = |days: i64| {
        move |c: &Connection| c.execute("UPDATE files_import_jobs SET updated_at = ?2 WHERE id = ?1", rusqlite::params![id, now() - days * 24 * 3600]).map_err(|e| e.to_string())
    };
    fx.q(age(6)).await;
    let v = fx.q(views).await;
    assert!(!v[0].needs_token, "six days: kept");
    fx.q(age(8)).await;
    let v = fx.q(views).await;
    assert!(v[0].needs_token, "eight days: forgotten");
    assert!(fx.job(id).await.token_enc.is_none());
    // A running import keeps it, however old.
    let other = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    fx.q(move |c| c.execute("UPDATE files_import_jobs SET updated_at = 1 WHERE id = ?1", [other]).map_err(|e| e.to_string())).await;
    fx.q(views).await;
    assert!(fx.job(other).await.token_enc.is_some());
}

#[tokio::test]
async fn tags_with_a_slash_become_nested_tags_and_the_dry_run_says_so() {
    let mut m = paperless();
    m.lists.get_mut("tags").unwrap().push(json!({"id": 4, "name": "Home/Insurance", "color": "#33a02c", "match": "", "matching_algorithm": 0}));
    m.docs.get_mut(&2).unwrap().meta["tags"] = json!([4]);
    let fx = fixture(m).await;
    let dry = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    assert_eq!(fx.run(dry).await, Outcome::Done);
    assert_eq!(fx.view(dry).await.report.unwrap().nested_tags, ["Home/Insurance"]);
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.view(id).await.report.unwrap().nested_tags, ["Home/Insurance"]);
    let names: Vec<String> = fx.q(|c| crate::db::tags::all_tags(c).map_err(String::from)).await.into_iter().map(|t| t.name).collect();
    assert!(names.contains(&"Home/Insurance".to_string()) && names.contains(&"Home".to_string()));
}

#[tokio::test]
async fn lists_the_token_may_not_read_are_reported() {
    let mut m = paperless();
    m.forbidden.push("saved_views");
    m.forbidden.push("custom_fields");
    let fx = fixture(m).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let v = fx.view(id).await;
    assert_eq!(v.report.unwrap().not_readable, ["custom_fields", "saved_views"]);
    assert_eq!(v.counts.done, 3);
}

#[tokio::test]
async fn a_download_that_takes_too_long_in_all_breaks_off() {
    use futures::StreamExt;
    // A byte, then a long pause (shorter than the wait for each next bytes).
    let slow = || async {
        let s = futures::stream::unfold(0u8, |n| async move {
            if n > 0 {
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
            Some((Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"x")), n + 1))
        });
        axum::body::Body::from_stream(s)
    };
    let app = axum::Router::new().route("/slow", get(slow));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let resp = reqwest::get(format!("http://{addr}/slow")).await.unwrap();
    let mut body = pa::body_stream(resp, Duration::from_millis(400));
    assert!(body.next().await.unwrap().is_ok());
    let started = std::time::Instant::now();
    let e = body.next().await.unwrap().unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(e.to_string().contains("too long"), "{e}");
    assert!(body.next().await.is_none());
    assert_eq!(pa::DOWNLOAD_TIMEOUT, Duration::from_secs(600));
    // Every unreachable reason reads alike, the redirect too.
    assert_eq!(pa::ApiError::Unreachable("redirect".into()).fail().message, "Paperless-ngx could not be reached (redirect)");
}

/// Four bills of one title (Paperless allows that), two of them of one
/// day, one from a correspondent; no archive copies.
fn bills() -> Mock {
    let mut m = Mock { page_size: 10, ..Mock::default() };
    m.lists.insert("correspondents", vec![json!({"id": 5, "name": "Example Net AB", "match": "", "matching_algorithm": 0})]);
    for (id, created, corr) in [(1, "2026-01-10", json!(5)), (2, "2026-02-10", json!(null)), (3, "2026-02-10", json!(null)), (4, "2026-03-10", json!(5))] {
        m.docs.insert(
            id,
            Doc {
                meta: json!({
                    "id": id, "title": "Broadband", "correspondent": corr, "document_type": null, "tags": [], "created": created,
                    "modified": "2026-03-11T10:00:00Z", "archive_serial_number": null, "original_file_name": "scan.pdf", "archived_file_name": null,
                    "custom_fields": []
                }),
                original: pdf(&format!("bill {id}")),
                original_type: "application/pdf",
                archive: None,
                notes: vec![],
            },
        );
    }
    m
}

fn names_in(tree: &BTreeMap<String, fdb::FileRow>, folder: &str) -> Vec<String> {
    tree.keys().filter_map(|k| k.strip_prefix(&format!("{folder}/"))).filter(|k| !k.contains('/')).map(str::to_string).collect()
}

fn with_names(names: pp::NameScheme) -> pp::PaperlessOptions {
    pp::PaperlessOptions { names, ..Default::default() }
}

#[tokio::test]
async fn a_taken_title_gets_the_date_then_a_number() {
    let fx = fixture(bills()).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let got = names_in(&fx.tree().await, TOP);
    assert_eq!(got, ["Broadband 2026-02-10 (2).pdf", "Broadband 2026-02-10.pdf", "Broadband 2026-03-10.pdf", "Broadband.pdf"]);
    // A file the user had there already counts as taken too.
    let fx = fixture(bills()).await;
    let target = folder(&fx, None, "Bills").await;
    file_with(&fx, Some(target), "Broadband.pdf", b"mine", "application/pdf").await;
    let id = fx.start_with(pp::PaperlessOptions::default(), false, Some(target), TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let got = names_in(&fx.tree().await, "Bills");
    assert!(got.contains(&"Broadband 2026-01-10.pdf".to_string()) && got.contains(&"Broadband.pdf".to_string()), "{got:?}");
    assert_eq!(got.len(), 5);
}

#[tokio::test]
async fn title_and_date_always_and_paperless_style_names() {
    let fx = fixture(bills()).await;
    let id = fx.start_with(with_names(pp::NameScheme::TitleDate), false, None, TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let got = names_in(&fx.tree().await, TOP);
    assert_eq!(got, ["Broadband 2026-01-10.pdf", "Broadband 2026-02-10 (2).pdf", "Broadband 2026-02-10.pdf", "Broadband 2026-03-10.pdf"]);
    assert_eq!(fx.view(id).await.options.unwrap().names, pp::NameScheme::TitleDate, "kept with the job's choices");

    let fx = fixture(bills()).await;
    let id = fx.start_with(with_names(pp::NameScheme::DateCorrespondentTitle), false, None, TOKEN).await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let got = names_in(&fx.tree().await, TOP);
    assert_eq!(
        got,
        ["2026-01-10 - Example Net AB - Broadband.pdf", "2026-02-10 - Broadband (2).pdf", "2026-02-10 - Broadband.pdf", "2026-03-10 - Example Net AB - Broadband.pdf"]
    );
}

#[test]
fn names_keep_the_extension_and_stay_within_limits() {
    let dn = pp::DocName { stem: "a/b: report".into(), ext: Some("pdf".into()), date: None, correspondent: None };
    assert_eq!(dn.candidates(pp::NameScheme::Title), ["a_b_ report.pdf"]);
    assert_eq!(dn.candidates(pp::NameScheme::DateCorrespondentTitle), ["a_b_ report.pdf"]);
    let long = pp::DocName { stem: "x".repeat(400), ext: Some("pdf".into()), date: Some("2026-01-02".into()), correspondent: Some("y".repeat(300)) };
    for scheme in [pp::NameScheme::Title, pp::NameScheme::TitleDate, pp::NameScheme::DateCorrespondentTitle] {
        for n in long.candidates(scheme) {
            assert!(n.ends_with(".pdf") && n.len() <= crate::files::names::MAX_NAME_BYTES, "{n}");
        }
    }
    assert!(long.candidates(pp::NameScheme::TitleDate)[0].ends_with(" 2026-01-02.pdf"));
    assert_eq!(pp::name_parts("Report.PDF", "x.pdf", "application/pdf"), ("Report".to_string(), Some("pdf".to_string())));
    let plain = pp::DocName { stem: "Note".into(), ext: None, date: Some("2026-01-02".into()), correspondent: None };
    assert_eq!(plain.candidates(pp::NameScheme::Title), ["Note", "Note 2026-01-02"]);
    assert!(plain.fits(pp::NameScheme::Title, "Note 2026-01-02 (3)"));
    assert!(!plain.fits(pp::NameScheme::Title, "Note (3)"));
}

#[tokio::test]
async fn running_again_renames_the_files_it_named_and_leaves_those_the_user_renamed() {
    let fx = fixture(bills()).await;
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    let id_of = |n: &str| tree[&p(n)].id;
    let (a, b, c3, d) = (id_of("Broadband.pdf"), id_of("Broadband 2026-02-10.pdf"), id_of("Broadband 2026-02-10 (2).pdf"), id_of("Broadband 2026-03-10.pdf"));
    // As an earlier version named them (numbers, no name kept in the ledger), and one renamed by the user.
    fx.q(move |c| {
        for (fid, name) in [(b, "Broadband (2).pdf"), (c3, "Broadband (3).pdf"), (d, "Phone and net.pdf")] {
            fdb::rename_move(c, fid, Some(name), None, now()).map_err(|e| format!("{e:?}"))?;
        }
        c.execute("UPDATE files_import_items SET imported_md5 = NULL WHERE job_id = ?1", [id]).map_err(|e| e.to_string())
    })
    .await;
    let modified_before = fx.tree().await[&p("Broadband (2).pdf")].modified_at;
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let tree = fx.tree().await;
    assert_eq!(names_in(&tree, TOP), ["Broadband 2026-02-10 (2).pdf", "Broadband 2026-02-10.pdf", "Broadband.pdf", "Phone and net.pdf"]);
    assert_eq!(tree[&p("Broadband.pdf")].id, a);
    assert_eq!(tree[&p("Phone and net.pdf")].id, d, "the user's name stays");
    assert_eq!(tree[&p("Broadband 2026-02-10.pdf")].id, b);
    assert_eq!(tree[&p("Broadband 2026-02-10.pdf")].modified_at, modified_before, "a rename by the import is no change");
    assert_eq!(fx.view(id).await.report.unwrap().renamed, 2);
    assert_eq!(fx.downloads(1, true), 1, "nothing downloaded again");

    // Another way chosen: the files the import named follow it; the user's own name stays.
    fx.q(move |c| fdb::rename_move(c, a, Some("Broadband first.pdf"), None, now()).map(|_| ()).map_err(|e| format!("{e:?}"))).await;
    let again = fx.start_with(with_names(pp::NameScheme::DateCorrespondentTitle), false, None, TOKEN).await;
    assert_eq!(again, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let got = names_in(&fx.tree().await, TOP);
    assert_eq!(got, ["2026-02-10 - Broadband (2).pdf", "2026-02-10 - Broadband.pdf", "Broadband first.pdf", "Phone and net.pdf"]);
    assert_eq!(fx.view(id).await.report.unwrap().renamed, 2);
    // Once more: nothing to rename.
    assert_eq!(fx.start_with(with_names(pp::NameScheme::DateCorrespondentTitle), false, None, TOKEN).await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    assert_eq!(fx.view(id).await.report.unwrap().renamed, 0);
}

#[tokio::test]
async fn the_dry_run_shows_the_names() {
    let fx = fixture(bills()).await;
    let dry = fx.start_with(pp::PaperlessOptions::default(), true, None, TOKEN).await;
    assert_eq!(fx.run(dry).await, Outcome::Done);
    let r = fx.view(dry).await.report.unwrap();
    assert_eq!(r.names, pp::NameScheme::Title);
    assert_eq!(r.name_collisions, 3);
    assert_eq!(r.name_examples, ["Broadband.pdf", "Broadband 2026-02-10.pdf", "Broadband 2026-02-10 (2).pdf", "Broadband 2026-03-10.pdf"]);
    assert!(fx.tree().await.is_empty(), "nothing written");
}

#[tokio::test]
async fn saved_views_of_one_name_each_get_a_name_of_their_own() {
    let mut m = paperless();
    m.lists.insert(
        "saved_views",
        vec![
            json!({"id": 1, "name": "This month", "filter_rules": [{"rule_type": 9, "value": "2026-12-01"}]}),
            json!({"id": 2, "name": "This month", "filter_rules": [{"rule_type": 9, "value": "2026-11-01"}]}),
            json!({"id": 3, "name": "Same again", "filter_rules": [{"rule_type": 9, "value": "2026-12-01"}]}),
        ],
    );
    let fx = fixture(m).await;
    // The user has a view of a name Paperless uses, with another search.
    fx.q(|c| crate::routes::saved_searches::insert(c, "Bills", "tag:Mine", "files")).await;
    fx.mock.lock().unwrap().lists.get_mut("saved_views").unwrap().push(json!({"id": 4, "name": "Bills", "filter_rules": [{"rule_type": 6, "value": "1"}]}));
    let id = fx.start().await;
    assert_eq!(fx.run(id).await, Outcome::Done);
    let r = fx.view(id).await.report.unwrap();
    let of = |n: &str| r.saved_views.iter().find(|v| v.name == n).map(|v| (v.created, v.reason.clone())).unwrap_or_else(|| panic!("{n}: {:?}", r.saved_views));
    assert_eq!(of("This month"), (true, None));
    assert_eq!(of("This month (2)"), (true, None));
    assert_eq!(of("Same again"), (false, Some("same_search".into())));
    assert_eq!(of("Bills"), (false, Some("name_exists".into())));
    assert!(r.saved_views.iter().all(|v| v.reason.as_deref() != Some("deleted")), "{:?}", r.saved_views);
    // Run again: they are there; none is taken for deleted.
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let r = fx.view(id).await.report.unwrap();
    let reasons: Vec<(String, Option<String>)> = r.saved_views.iter().map(|v| (v.name.clone(), v.reason.clone())).collect();
    assert!(reasons.contains(&("This month".into(), Some("search_exists".into()))), "{reasons:?}");
    assert!(reasons.contains(&("This month (2)".into(), Some("search_exists".into()))), "{reasons:?}");
    // The second deleted here: that one is not made again; the first is still there.
    fx.q(|c| c.execute("DELETE FROM saved_searches WHERE name = 'This month (2)'", []).map_err(|e| e.to_string())).await;
    assert_eq!(fx.start().await, id);
    assert_eq!(fx.run(id).await, Outcome::Done);
    let r = fx.view(id).await.report.unwrap();
    let reasons: Vec<(String, Option<String>)> = r.saved_views.iter().map(|v| (v.name.clone(), v.reason.clone())).collect();
    assert!(reasons.contains(&("This month (2)".into(), Some("deleted".into()))), "{reasons:?}");
    assert!(reasons.contains(&("This month".into(), Some("search_exists".into()))), "{reasons:?}");
}

#[test]
fn private_hosts_need_the_allowlist() {
    let none = crate::calendar::http::PrivateHosts::parse_for("", "FILES_IMPORT_ALLOWED_PRIVATE_HOSTS").unwrap();
    assert!(matches!(pa::check_url(&none, "http://192.168.1.5:8000"), Err(pa::ApiError::Url(_))));
    assert!(matches!(pa::check_url(&none, "https://10.1.2.3"), Err(pa::ApiError::Url(_))));
    assert!(matches!(pa::check_url(&none, "http://paperless.example.com"), Err(pa::ApiError::Url(_))), "plain http to a public host");
    assert!(pa::check_url(&none, "https://paperless.example.com/api/").is_ok());
    let lan = crate::calendar::http::PrivateHosts::parse_for("192.168.1.0/24", "FILES_IMPORT_ALLOWED_PRIVATE_HOSTS").unwrap();
    let u = pa::check_url(&lan, "http://192.168.1.5:8000/paperless/api/").unwrap();
    assert_eq!(u.as_str().trim_end_matches('/'), "http://192.168.1.5:8000/paperless");
    assert!(matches!(pa::check_url(&lan, "http://192.168.1.5:8000/?x=1"), Err(pa::ApiError::Url(_))));
    assert!(matches!(pa::check_url(&lan, "http://user:pw@192.168.1.5"), Err(pa::ApiError::Url(_))));
}

#[test]
fn mapping_helpers() {
    assert_eq!(pp::match_words("invoice \"due date\"  total"), ["invoice", "due date", "total"]);
    let m = |text: &str, algorithm| Matching { text: text.into(), algorithm, insensitive: true };
    assert!(pp::rule_conditions(&m("", 1)).is_none());
    assert!(pp::rule_conditions(&m("x", 0)).is_none());
    assert!(pp::rule_conditions(&m("a b", 2)).unwrap().unwrap().1);
    assert_eq!(pp::rule_conditions(&m("a b", 3)).unwrap().unwrap().0[0].value, "a b");
    assert_eq!(pp::rule_conditions(&m("x", 5)).unwrap().unwrap_err(), "fuzzy");
    assert_eq!(pp::rule_conditions(&m("x", 6)).unwrap().unwrap_err(), "auto");
    let many = (0..21).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
    assert_eq!(pp::rule_conditions(&m(&many, 1)).unwrap().unwrap_err(), "too_many_words");

    let old = PField { name: "C".into(), data_type: "select".into(), options: vec![("0".into(), "Red".into()), ("1".into(), "Blue".into())], currency: String::new() };
    assert_eq!(pp::field_value(&old, &json!(1)).as_deref(), Some("Blue"));
    let new = PField { options: vec![("x9".into(), "Red".into())], ..old.clone() };
    assert_eq!(pp::field_value(&new, &json!("x9")).as_deref(), Some("Red"));
    let money = PField { name: "M".into(), data_type: "monetary".into(), options: vec![], currency: String::new() };
    assert_eq!(pp::field_value(&money, &json!("EUR12.50")).as_deref(), Some("EUR12.50"));
    assert_eq!(pp::field_value(&money, &Value::Null), None);
    assert_eq!(pp::field_kind("float"), Ok("number"));
    assert_eq!(pp::field_kind("documentlink"), Err("documentlink"));
    assert_eq!(pp::field_kind("someday"), Err("unsupported_type"));
    // Older servers: options as text, the colour a number (not kept).
    let (_, f) = pp::field_of(&json!({"id": 1, "name": "C", "data_type": "select", "extra_data": {"select_options": ["Red", "Blue"]}})).unwrap();
    assert_eq!(f.options, [("0".to_string(), "Red".to_string()), ("1".to_string(), "Blue".to_string())]);
    let (_, t) = pp::named_of(&json!({"id": 1, "name": "T", "colour": 3})).unwrap();
    assert_eq!(t.color, None);

    assert_eq!(pp::created_date(&json!("2026-03-04T00:00:00+01:00")).as_deref(), Some("2026-03-04"));
    assert_eq!(pp::created_date(&json!("2026-03-04")).as_deref(), Some("2026-03-04"));
    assert_eq!(pp::created_date(&json!("soon")), None);

    assert_eq!(pp::file_name("Power bill", "scan.PDF", "application/pdf"), "Power bill.pdf");
    assert_eq!(pp::file_name("Report.pdf", "x.pdf", "application/pdf"), "Report.pdf");
    assert_eq!(pp::file_name("a/b", "", "image/jpeg"), "a_b.jpg");
    assert_eq!(pp::file_name("", "IMG_1.png", "image/png"), "IMG_1.png");

    let mut lists = Lists::default();
    lists.tags.insert(1, PNamed { name: "Two words".into(), color: None, matching: None });
    lists.tags.insert(2, PNamed { name: "Bad\"quote".into(), color: None, matching: None });
    let view = |rules: Value| json!({"name": "v", "filter_rules": rules});
    assert_eq!(pp::view_query(&view(json!([{"rule_type": 6, "value": "1"}, {"rule_type": 0, "value": "bill"}])), &lists).unwrap(), "tag:\"Two words\" name:bill");
    assert_eq!(pp::view_query(&view(json!([{"rule_type": 22, "value": "1"}, {"rule_type": 22, "value": "1"}])), &lists).unwrap_err(), "rule 22");
    assert!(pp::view_query(&view(json!([{"rule_type": 6, "value": "2"}])), &lists).is_err(), "a quote in the name");
    assert!(pp::view_query(&view(json!([])), &lists).is_err());

    assert_eq!(pa::base_of(" https://p.example.com/api/ "), "https://p.example.com");
}

#[test]
fn a_views_free_text_never_reads_as_a_search_operator() {
    let lists = Lists::default();
    let view = |text: &str| json!({"name": "v", "filter_rules": [{"rule_type": 20, "value": text}]});
    assert_eq!(pp::view_query(&view("power bill"), &lists).unwrap(), "power bill");
    assert_eq!(pp::view_query(&view("-draft"), &lists).unwrap(), "-draft", "a minus is text there");
    // Quotes do not keep these text in the Files search: left out instead.
    for text in ["in:trash", "tag:Secret", "amount>100", "power in:trash", "\"quoted\""] {
        assert_eq!(pp::view_query(&view(text), &lists).unwrap_err(), "rule 20", "{text}");
    }
    assert!(pp::view_query(&json!({"name": "v", "filter_rules": [{"rule_type": 19, "value": "sort:name"}]}), &lists).is_err());
}

#[test]
fn a_views_date_filters_become_files_date_ranges() {
    let lists = Lists::default();
    let one = |t: i64, v: &str| pp::view_query(&json!({"name": "v", "filter_rules": [{"rule_type": t, "value": v}]}), &lists);
    // Paperless's relative dates sit in the full-text query, comma-separated.
    assert_eq!(one(20, "created:[-1 month to now]").unwrap(), "created:[-1 month to now]");
    assert_eq!(one(20, "power bill,added:[-1 week to now]").unwrap(), "added:[-1 week to now] power bill");
    assert_eq!(one(20, "created:\"previous quarter\",added:\"this year\"").unwrap(), "created:\"previous quarter\" added:\"this year\"");
    assert_eq!(one(20, "created:[soon to now]").unwrap_err(), "rule 20");
    // Before and after leave the day out, as Paperless does; to and from keep it.
    assert_eq!(one(13, "2026-03-01").unwrap(), "added:[* to 2026-02-28]");
    assert_eq!(one(14, "2026-12-31").unwrap(), "added:[2027-01-01 to *]");
    assert_eq!(one(15, "2026-03-01").unwrap(), "modified:[* to 2026-02-28]");
    assert_eq!(one(16, "2026-03-01").unwrap(), "modified:[2026-03-02 to *]");
    assert_eq!(one(43, "2026-03-01").unwrap(), "created:[* to 2026-03-01]");
    assert_eq!(one(44, "2026-03-01T00:00:00+01:00").unwrap(), "created:[2026-03-01 to *]");
    assert_eq!(one(45, "2026-03-01").unwrap(), "added:[* to 2026-03-01]");
    assert_eq!(one(46, "2026-03-01").unwrap(), "added:[2026-03-01 to *]");
    assert_eq!(one(46, "soon").unwrap_err(), "rule 46");
    // The ranges read back as the Files search has them.
    let q = crate::files::query::parse("added:[* to 2026-02-28] created:[2026-03-01 to *]");
    assert!(q.added.is_some() && q.date.is_some() && q.words.is_empty());
}

#[test]
fn paperless_text_is_cut_to_what_the_index_keeps() {
    assert_eq!(pp::index_text("ab".into(), "  \n "), None);
    assert_eq!(pp::index_text("ab".into(), "Total 12"), Some(("ab".to_string(), "Total 12".to_string())));
    let book = "word ".repeat(crate::search::files::MAX_TEXT);
    let (_, t) = pp::index_text("ab".into(), &book).unwrap();
    assert!(t.len() <= crate::search::files::MAX_TEXT);
}

/// V159 rebuilds the Files import tables (kind `paperless`) without losing
/// earlier Drive and Takeout imports or their ledgers.
#[test]
fn v159_keeps_earlier_imports() {
    use crate::auth::user_data::test_template::MIGRATIONS;
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    for &(_, sql) in MIGRATIONS.iter().filter(|(v, _)| *v < 159) {
        conn.execute_batch(sql).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO files_import_jobs (id, kind, source, account_email, state, phase, run, root_id, root_name, created_at, updated_at, shared_left_out)
           VALUES (3, 'drive', 'gdrive:alice@example.com', 'alice@example.com', 'done', 'files', 2, 40, 'Google Drive (imported 2026-12-14)', 10, 20, 5);
         INSERT INTO files_import_jobs (id, kind, source, archive_name, archive_size, state, phase, run, created_at, updated_at)
           VALUES (7, 'takeout', 'takeout', 'takeout-1.zip', 1234, 'stopped', 'files', 1, 30, 40);
         INSERT INTO files_import_items (job_id, item_id, kind, name, state, local_id, md5, bytes, updated_at)
           VALUES (3, 'f1', 'folder', 'Work', 'done', 41, NULL, 0, 21), (3, 'a', 'file', 'a.txt', 'done', 42, 'm5', 5, 22),
                  (7, 'Takeout/Drive/x.txt', 'file', 'x.txt', 'pending', NULL, '3:abc', 0, 41);",
    )
    .unwrap();
    let (_, v159) = MIGRATIONS.iter().find(|(v, _)| *v == 159).unwrap();
    conn.execute_batch(v159).unwrap();
    type Row = (i64, String, String, i64, Option<String>, String, i64);
    let jobs: Vec<Row> = conn
        .prepare("SELECT id, kind, state, run, root_name, options, dry_run FROM files_import_jobs ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        jobs,
        [
            (3, "drive".into(), "done".into(), 2, Some("Google Drive (imported 2026-12-14)".into()), "{}".into(), 0),
            (7, "takeout".into(), "stopped".into(), 1, None, "{}".into(), 0)
        ]
    );
    let items: Vec<(i64, String, Option<i64>, Option<String>)> = conn
        .prepare("SELECT job_id, item_id, local_id, md5 FROM files_import_items ORDER BY job_id, item_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0], (3, "a".to_string(), Some(42), Some("m5".to_string())));
    let left: i64 = conn.query_row("SELECT shared_left_out FROM files_import_jobs WHERE id = 3", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 5);
    // The ledger still goes with its job, and Paperless jobs fit.
    conn.execute("DELETE FROM files_import_jobs WHERE id = 7", []).unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM files_import_items", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    conn.execute("INSERT INTO files_import_jobs (kind, source, state, created_at, updated_at) VALUES ('paperless', 'paperless:https://p.example.com', 'running', 1, 1)", [])
        .unwrap();
    let next: i64 = conn.query_row("SELECT MAX(id) FROM files_import_jobs", [], |r| r.get(0)).unwrap();
    assert_eq!(next, 8, "ids go on after the kept ones");
    // One import per server; dry runs beside it.
    assert!(conn.execute("INSERT INTO files_import_jobs (kind, source, state, created_at, updated_at) VALUES ('paperless', 'paperless:https://p.example.com', 'done', 1, 1)", []).is_err());
    conn.execute("INSERT INTO files_import_jobs (kind, source, state, created_at, updated_at, dry_run) VALUES ('paperless', 'paperless:https://p.example.com', 'done', 1, 1, 1)", [])
        .unwrap();
    assert!(conn.execute("INSERT INTO files_import_jobs (kind, source, state, created_at, updated_at) VALUES ('other', 'x', 'done', 1, 1)", []).is_err());
    // The drive index is still there.
    assert!(conn.execute("INSERT INTO files_import_jobs (kind, source, state, created_at, updated_at) VALUES ('drive', 'gdrive:alice@example.com', 'done', 1, 1)", []).is_err());
}
