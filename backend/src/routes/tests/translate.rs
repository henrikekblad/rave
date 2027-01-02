//! Translating messages through the router: off, Bergamot's models from the
//! cache, LibreTranslate against a fake server, the administrators' view.

use super::*;
use serde_json::{Value, json};
use sha2::Digest;

use crate::translate::models::{ENGINE_SHA256, FileRef, Pair, Registry};

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

const MODEL: &[u8] = b"model bytes of sv-en";

/// A fresh registry saved where the server reads it (no request to Mozilla),
/// with the sv → en pair and its model file kept.
fn seed_registry(data: &str) {
    let dir = std::path::Path::new(data).join("translate");
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let file = |file_type: &str, name: &str, plain: &[u8]| FileRef {
        file_type: file_type.into(),
        name: name.into(),
        location: format!("main-workspace/{name}.zst"),
        size: 10,
        sha256: "0".repeat(64),
        decompressed_size: plain.len() as u64,
        decompressed_sha256: sha(plain),
    };
    let registry = Registry {
        fetched_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
        engine: Some(FileRef { decompressed_sha256: ENGINE_SHA256.into(), ..file("wasm", "bergamot-translator.wasm", b"x") }),
        pairs: vec![Pair {
            from: "sv".into(),
            to: "en".into(),
            files: vec![file("model", "model.sven.intgemm.alphas.bin", MODEL), file("vocab", "vocab.sven.spm", b"vocab")],
        }],
    };
    std::fs::write(dir.join("registry.json"), serde_json::to_vec(&registry).unwrap()).unwrap();
    std::fs::write(dir.join("files").join(sha(MODEL)), MODEL).unwrap();
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

#[tokio::test]
async fn translation_off_answers_not_found_everywhere() {
    let t = TestEnv::builder("alice@example.com").config(|c| c.translate_enabled = false).build();
    for (method, path, body) in [
        ("GET", "/api/translate", None),
        ("GET", "/api/translate/models/sv/en", None),
        ("GET", &format!("/api/translate/files/{ENGINE_SHA256}"), None),
        ("POST", "/api/translate/text", Some(json!({ "from": "sv", "to": "en", "format": "text", "texts": ["Hej"] }))),
    ] {
        let (status, v) = t.json(method, path, body).await;
        assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_DISABLED"), "{method} {path}");
    }
}

#[tokio::test]
async fn bergamot_offers_the_registrys_pairs_and_serves_kept_files() {
    let t = TestEnv::builder("alice@example.com").build();
    seed_registry(&t.data);

    let (status, info) = t.json("GET", "/api/translate", None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["engine"], "bergamot");
    assert_eq!(info["pairs"], json!([{ "from": "sv", "to": "en" }]));
    assert_eq!(info["engine_file"], ENGINE_SHA256);

    let (status, files) = t.json("GET", "/api/translate/models/sv/en", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(files["files"][0], json!({ "file_type": "model", "name": "model.sven.intgemm.alphas.bin", "sha256": sha(MODEL), "size": MODEL.len() }));
    assert_eq!(files["files"][1]["file_type"], "vocab");

    let (status, v) = t.json("GET", "/api/translate/models/en/fi", None).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_NO_MODEL"));
    let (status, v) = t.json("GET", "/api/translate/models/..%2F/en", None).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_NO_MODEL"));

    // A kept file: its bytes, kept by the browser for good.
    let (status, headers, body) = t.raw("GET", &format!("/api/translate/files/{}", sha(MODEL)), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, MODEL);
    assert_eq!(headers["cache-control"], "private, max-age=31536000, immutable");
    assert_eq!(headers["content-type"], "application/octet-stream");
    // Not in the registry: not fetched from anywhere.
    let (status, _, _) = t.raw("GET", &format!("/api/translate/files/{}", sha(b"other")), &[], Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // LibreTranslate's route is not Bergamot's.
    let (status, v) = t.json("POST", "/api/translate/text", Some(json!({ "from": "sv", "to": "en", "format": "text", "texts": ["Hej"] }))).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_DISABLED"));
}

#[derive(Clone, Default)]
struct Logs(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Logs {
    type Writer = Logs;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// A fake LibreTranslate: reverses each text; 500 for a text that says "fail".
async fn libre_server() -> String {
    use axum::routing::{get, post};
    let app = axum::Router::new()
        .route(
            "/languages",
            get(|| async {
                axum::Json(json!([
                    { "code": "en", "name": "English", "targets": ["sv"] },
                    { "code": "sv", "name": "Swedish", "targets": ["en"] },
                ]))
            }),
        )
        .route(
            "/translate",
            post(|axum::Json(body): axum::Json<Value>| async move {
                let q: Vec<String> = body["q"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
                if q.iter().any(|t| t.contains("fail")) {
                    return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "error": format!("cannot translate {}", q[0]) })));
                }
                let out: Vec<String> = q.iter().map(|t| t.chars().rev().collect()).collect();
                (StatusCode::OK, axum::Json(json!({ "translatedText": out })))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn libretranslate_translates_and_nothing_of_the_text_is_logged() {
    let url = libre_server().await;
    let t = TestEnv::builder("alice@example.com").config(|c| c.translate_url = Some(url)).build();
    let logs = Logs::default();
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_writer(logs.clone()).finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let (status, info) = t.json("GET", "/api/translate", None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["engine"], "libretranslate");
    assert_eq!(info["pairs"], json!([{ "from": "en", "to": "sv" }, { "from": "sv", "to": "en" }]));
    assert!(info["engine_file"].is_null());

    let (status, out) = t
        .json("POST", "/api/translate/text", Some(json!({ "from": "sv", "to": "en", "format": "html", "texts": ["hemlig text", "<b>två</b>"] })))
        .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["texts"], json!(["txet gilmeh", ">b/<åvt>b<"]));

    // The server fails: said so, without the text.
    let (status, v) = t.json("POST", "/api/translate/text", Some(json!({ "from": "sv", "to": "en", "format": "text", "texts": ["hemlig fail"] }))).await;
    assert_eq!((status, code(&v)), (StatusCode::BAD_GATEWAY, "TRANSLATE_UNAVAILABLE"));
    assert!(!v.to_string().contains("hemlig"), "{v}");
    // A language it does not have.
    let (status, v) = t.json("POST", "/api/translate/text", Some(json!({ "from": "fi", "to": "en", "format": "text", "texts": ["x"] }))).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_NO_MODEL"));
    // Too much at once.
    let many: Vec<String> = (0..=crate::routes::translate::MAX_TEXTS).map(|i| i.to_string()).collect();
    let (status, _) = t.json("POST", "/api/translate/text", Some(json!({ "from": "sv", "to": "en", "format": "text", "texts": many }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Bergamot's routes are not LibreTranslate's.
    let (status, v) = t.json("GET", "/api/translate/models/sv/en", None).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "TRANSLATE_DISABLED"));

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(!output.contains("hemlig") && !output.contains("txet"), "no message text in the log: {output}");
}

#[tokio::test]
async fn administrators_see_the_engine_and_clear_the_models() {
    let t = TestEnv::builder("alice@example.com")
        .config(|c| {
            c.user_directory_command = Some("true".into());
            c.rave_admins = "alice@example.com".into();
            c.rave_admin_require_2fa = false;
            c.translate_cache_mb = 7;
        })
        .build();
    let account_id = t.auth.1.clone();
    t.services.admin.stamp_ago(&account_id, std::time::Duration::from_secs(1));
    seed_registry(&t.data);

    let (status, v) = t.json("GET", "/api/admin/translate", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["engine"], "bergamot");
    assert_eq!((v["cache_files"].as_u64(), v["cache_bytes"].as_u64()), (Some(1), Some(MODEL.len() as u64)));
    assert_eq!(v["cache_limit"].as_u64(), Some(7 * 1024 * 1024));

    let (status, _) = t.json("DELETE", "/api/admin/translate/cache", None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = t.json("GET", "/api/admin/translate", None).await;
    assert_eq!(v["cache_files"].as_u64(), Some(0));

    // Not an administrator: refused.
    let (bob, _) = t.add_user("bob@example.com");
    let (status, _) = t.json_as(&bob, "DELETE", "/api/admin/translate/cache", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
