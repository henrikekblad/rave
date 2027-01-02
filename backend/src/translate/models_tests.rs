//! The models' registry and cache against a fake Remote Settings server.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::Path as AxPath;
use axum::routing::get;
use serde_json::json;

use super::*;

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// A file as the fake server has it: its record's fields and the compressed bytes.
struct Fake {
    name: &'static str,
    file_type: &'static str,
    from: &'static str,
    to: &'static str,
    version: &'static str,
    architecture: &'static str,
    filter: &'static str,
    plain: Vec<u8>,
}

impl Fake {
    fn new(from: &'static str, to: &'static str, file_type: &'static str, name: &'static str, plain: &[u8]) -> Self {
        Fake { name, file_type, from, to, version: "3.0", architecture: "tiny", filter: "", plain: plain.to_vec() }
    }

    fn compressed(&self) -> Vec<u8> {
        zstd::encode_all(&self.plain[..], 3).unwrap()
    }

    fn location(&self) -> String {
        format!("main-workspace/translations-models-v2/{}.zst", sha(&self.plain))
    }

    fn record(&self) -> serde_json::Value {
        let c = self.compressed();
        json!({
            "name": self.name,
            "version": self.version,
            "fileType": self.file_type,
            "sourceLanguage": self.from,
            "targetLanguage": self.to,
            "architecture": self.architecture,
            "filter_expression": self.filter,
            "attachment": { "hash": sha(&c), "size": c.len(), "location": self.location(), "filename": format!("{}.zst", self.name) },
            "decompressedHash": sha(&self.plain),
            "decompressedSize": self.plain.len(),
        })
    }
}

const ENGINE: &[u8] = b"\0asm fake engine";

/// The pair sv → en (model, lex, vocab) and en → sv in two versions, of which 3.1 wins.
fn fakes() -> Vec<Fake> {
    vec![
        Fake::new("sv", "en", "model", "model.sven.intgemm.alphas.bin", &[1u8; 4000]),
        Fake::new("sv", "en", "lex", "lex.50.50.sven.s2t.bin", &[2u8; 1000]),
        Fake::new("sv", "en", "vocab", "vocab.sven.spm", &[3u8; 500]),
        Fake::new("en", "sv", "model", "model.ensv.intgemm.alphas.bin", &[4u8; 4000]),
        Fake::new("en", "sv", "vocab", "vocab.ensv.spm", &[5u8; 500]),
        Fake { version: "3.1", architecture: "base-memory", ..Fake::new("en", "sv", "model", "model.ensv.intgemm8.bin", &[6u8; 3000]) },
        Fake { version: "3.1", architecture: "base-memory", ..Fake::new("en", "sv", "vocab", "vocab.ensv.spm", &[7u8; 500]) },
        // Nightly only: left out.
        Fake { version: "3.0", filter: "env.channel == 'nightly'", ..Fake::new("nn", "en", "model", "model.nnen.bin", &[8u8; 100]) },
        Fake { version: "3.0", filter: "env.channel == 'nightly'", ..Fake::new("nn", "en", "vocab", "vocab.nnen.spm", &[9u8; 100]) },
        // No vocabulary: left out.
        Fake::new("fi", "en", "model", "model.fien.bin", &[10u8; 100]),
        // A model version the engine does not read: left out.
        Fake { version: "2.0", ..Fake::new("de", "en", "model", "model.deen.bin", &[11u8; 100]) },
        Fake { version: "2.0", ..Fake::new("de", "en", "vocab", "vocab.deen.spm", &[12u8; 100]) },
    ]
}

fn engine_record() -> serde_json::Value {
    let c = zstd::encode_all(ENGINE, 3).unwrap();
    json!({ "data": [{
        "name": "bergamot-translator",
        "version": "4.0",
        "attachment": { "hash": sha(&c), "size": c.len(), "location": "main-workspace/translations-wasm-v2/engine.zst" },
        "decompressedHash": sha(ENGINE),
        "decompressedSize": ENGINE.len(),
    }]})
}

struct Server {
    base: String,
    hits: Arc<AtomicUsize>,
    /// Requests for the registry.
    registry_hits: Arc<AtomicUsize>,
}

/// The fake server with these files; `tamper` changes what the attachments
/// answer (a different file than the record says).
async fn server(files: Vec<Fake>, tamper: bool) -> Server {
    let records = json!({ "data": files.iter().map(Fake::record).collect::<Vec<_>>() }).to_string();
    let engine = engine_record().to_string();
    let mut blobs: HashMap<String, Vec<u8>> = files.iter().map(|f| (f.location(), f.compressed())).collect();
    blobs.insert("main-workspace/translations-wasm-v2/engine.zst".into(), zstd::encode_all(ENGINE, 3).unwrap());
    let blobs = Arc::new(blobs);
    let hits = Arc::new(AtomicUsize::new(0));
    let registry_hits = Arc::new(AtomicUsize::new(0));
    let (h, rh, rh2) = (Arc::clone(&hits), Arc::clone(&registry_hits), Arc::clone(&registry_hits));
    let app = axum::Router::new()
        .route(
            "/v1/buckets/main/collections/translations-models-v2/records",
            get(move || {
                rh.fetch_add(1, Ordering::Relaxed);
                let r = records.clone();
                async move { r }
            }),
        )
        .route(
            "/v1/buckets/main/collections/translations-wasm-v2/records",
            get(move || {
                rh2.fetch_add(1, Ordering::Relaxed);
                let e = engine.clone();
                async move { e }
            }),
        )
        .route(
            "/attachments/{*path}",
            get(move |AxPath(path): AxPath<String>| {
                h.fetch_add(1, Ordering::Relaxed);
                let blobs = Arc::clone(&blobs);
                async move {
                    match blobs.get(&path) {
                        Some(b) if tamper => {
                            let mut b = b.clone();
                            let last = b.len() - 1;
                            b[last] ^= 1;
                            Ok(b)
                        }
                        Some(b) => Ok(b.clone()),
                        None => Err(axum::http::StatusCode::NOT_FOUND),
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Server { base: format!("http://{addr}"), hits, registry_hits }
}

fn models(dir: &tempfile::TempDir, s: &Server, cap: u64) -> Models {
    Models::new(dir.path().join("translate"), cap, Sources::local(&s.base, &sha(ENGINE))).unwrap()
}

#[test]
fn the_registry_offers_complete_pairs_of_the_newest_version() {
    let files = fakes();
    let records = json!({ "data": files.iter().map(Fake::record).collect::<Vec<_>>() }).to_string();
    let r = Registry::from_records(records.as_bytes(), engine_record().to_string().as_bytes(), &sha(ENGINE), 1).unwrap();
    let pairs: Vec<(&str, &str)> = r.pairs.iter().map(|p| (p.from.as_str(), p.to.as_str())).collect();
    assert_eq!(pairs, vec![("en", "sv"), ("sv", "en")], "nightly-only, incomplete and other major versions left out");
    let en_sv = r.pair("en", "sv").unwrap();
    assert_eq!(en_sv.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["model.ensv.intgemm8.bin", "vocab.ensv.spm"]);
    assert_eq!(en_sv.files[0].decompressed_sha256, sha(&[6u8; 3000]), "version 3.1 over 3.0");
    let sv_en = r.pair("sv", "en").unwrap();
    assert_eq!(sv_en.files.iter().map(|f| f.file_type.as_str()).collect::<Vec<_>>(), vec!["model", "lex", "vocab"]);
    assert_eq!(r.engine.as_ref().unwrap().decompressed_sha256, sha(ENGINE));

    // Another engine build than the glue's: none.
    let other = Registry::from_records(records.as_bytes(), engine_record().to_string().as_bytes(), &"0".repeat(64), 1).unwrap();
    assert!(other.engine.is_none());
}

#[test]
fn records_pointing_elsewhere_or_with_bad_hashes_are_left_out() {
    let mut bad = Fake::new("sv", "en", "model", "m.bin", &[1u8; 10]).record();
    bad["attachment"]["location"] = json!("../../etc/passwd");
    let mut bad_hash = Fake::new("sv", "en", "vocab", "v.spm", &[2u8; 10]).record();
    bad_hash["decompressedHash"] = json!("not-a-hash");
    let mut bad_lang = Fake::new("sv", "en", "model", "m.bin", &[1u8; 10]).record();
    bad_lang["sourceLanguage"] = json!("sv\"><script>");
    let records = json!({ "data": [bad, bad_hash, bad_lang] }).to_string();
    let r = Registry::from_records(records.as_bytes(), b"{\"data\":[]}", ENGINE_SHA256, 1).unwrap();
    assert!(r.pairs.is_empty());
    assert!(is_location("main-workspace/x/1.zst"));
    for l in ["/abs", "a/../b", "a//b", "a/./b", "a?b", "https://example.com/x", ""] {
        assert!(!is_location(l), "{l}");
    }
}

#[test]
fn only_mozillas_hosts_over_https_are_allowed() {
    let s = Sources::mozilla();
    assert!(s.check(&url::Url::parse("https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/a.zst").unwrap()).is_ok());
    assert!(s.check(&url::Url::parse("https://firefox.settings.services.mozilla.com/v1/").unwrap()).is_ok());
    for bad in [
        "http://firefox-settings-attachments.cdn.mozilla.net/a",
        "https://example.com/a",
        "https://firefox-settings-attachments.cdn.mozilla.net.example.com/a",
        "https://127.0.0.1/a",
        "https://user:pw@firefox.settings.services.mozilla.com/v1/",
    ] {
        assert_eq!(s.check(&url::Url::parse(bad).unwrap()), Err(ModelsError::Refused), "{bad}");
    }
}

#[tokio::test]
async fn a_host_outside_the_list_is_never_contacted() {
    let s = server(fakes(), false).await;
    let dir = tempfile::TempDir::new().unwrap();
    // Mozilla's list of hosts, pointed at the fake server: refused before any request.
    let mut sources = Sources::local(&s.base, &sha(ENGINE));
    sources.hosts = Sources::mozilla().hosts;
    let m = Models::new(dir.path().join("translate"), 1 << 20, sources).unwrap();
    assert_eq!(m.registry().await.unwrap_err(), ModelsError::Refused);
    assert_eq!(s.registry_hits.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn files_are_downloaded_once_checked_and_kept() {
    let s = server(fakes(), false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let m = models(&dir, &s, 1 << 20);
    let registry = m.registry().await.unwrap();
    let model = registry.pair("sv", "en").unwrap().files[0].clone();

    let (path, file) = m.file(&model.decompressed_sha256).await.unwrap();
    assert_eq!(file.name, "model.sven.intgemm.alphas.bin");
    assert_eq!(std::fs::read(&path).unwrap(), vec![1u8; 4000], "kept uncompressed");
    assert_eq!(s.hits.load(Ordering::Relaxed), 1);
    // Again: from the cache.
    m.file(&model.decompressed_sha256).await.unwrap();
    assert_eq!(s.hits.load(Ordering::Relaxed), 1);
    assert_eq!(m.usage().await, Usage { files: 1, bytes: 4000 });

    // The engine too.
    let (path, _) = m.file(&sha(ENGINE)).await.unwrap();
    assert_eq!(std::fs::read(path).unwrap(), ENGINE);

    // Not in the registry: never fetched.
    assert_eq!(m.file(&sha(b"something else")).await.unwrap_err(), ModelsError::NotListed);
    assert_eq!(m.file("../registry.json").await.unwrap_err(), ModelsError::NotListed);
    assert_eq!(s.hits.load(Ordering::Relaxed), 2);

    // Cleared: gone, and fetched again when asked for.
    m.clear().await.unwrap();
    assert_eq!(m.usage().await, Usage::default());
    m.file(&model.decompressed_sha256).await.unwrap();
    assert_eq!(s.hits.load(Ordering::Relaxed), 3);
    // The registry was read once.
    assert_eq!(s.registry_hits.load(Ordering::Relaxed), 2, "one request per collection");
}

#[tokio::test]
async fn a_file_that_does_not_match_its_hash_is_not_kept() {
    let s = server(fakes(), true).await;
    let dir = tempfile::TempDir::new().unwrap();
    let m = models(&dir, &s, 1 << 20);
    let registry = m.registry().await.unwrap();
    let model = registry.pair("sv", "en").unwrap().files[0].clone();
    assert_eq!(m.file(&model.decompressed_sha256).await.unwrap_err(), ModelsError::Integrity);
    assert_eq!(m.usage().await, Usage::default());
    assert!(!dir.path().join("translate/files").join(format!("{}.part", model.decompressed_sha256)).exists());
}

#[test]
fn a_decompressed_file_larger_than_listed_is_refused() {
    let plain = vec![1u8; 100];
    let c = zstd::encode_all(&plain[..], 3).unwrap();
    let mut f = FileRef {
        file_type: "model".into(),
        name: "m".into(),
        location: "a".into(),
        size: c.len() as u64,
        sha256: sha(&c),
        decompressed_size: 99,
        decompressed_sha256: sha(&plain[..99]),
    };
    assert_eq!(verify(&c, &f).unwrap_err(), ModelsError::Integrity);
    f.decompressed_size = 100;
    f.decompressed_sha256 = sha(&plain);
    assert_eq!(verify(&c, &f).unwrap(), plain);
}

#[tokio::test]
async fn the_cache_keeps_to_its_size_removing_the_least_recently_used() {
    let s = server(fakes(), false).await;
    let dir = tempfile::TempDir::new().unwrap();
    // Room for the 4000-byte model and a little more.
    let m = models(&dir, &s, 5000);
    let r = m.registry().await.unwrap();
    let sv_en: Vec<String> = r.pair("sv", "en").unwrap().files.iter().map(|f| f.decompressed_sha256.clone()).collect();
    let en_sv_model = r.pair("en", "sv").unwrap().files[0].decompressed_sha256.clone();

    m.file(&sv_en[0]).await.unwrap(); // 4000
    std::thread::sleep(Duration::from_millis(20));
    m.file(&sv_en[1]).await.unwrap(); // 1000: 5000 in all
    assert_eq!(m.usage().await.bytes, 5000);
    std::thread::sleep(Duration::from_millis(20));
    m.file(&en_sv_model).await.unwrap(); // 3000: the oldest (the 4000) goes
    let u = m.usage().await;
    assert!(u.bytes <= 5000, "{u:?}");
    assert!(!dir.path().join("translate/files").join(&sv_en[0]).exists());
    assert!(dir.path().join("translate/files").join(&en_sv_model).exists());

    // Larger than the whole cache: refused, not fetched.
    let small_dir = tempfile::TempDir::new().unwrap();
    let small = models(&small_dir, &s, 100);
    let before = s.hits.load(Ordering::Relaxed);
    assert_eq!(small.file(&sv_en[0]).await.unwrap_err(), ModelsError::TooLarge);
    assert_eq!(s.hits.load(Ordering::Relaxed), before);
}

#[tokio::test]
async fn the_last_registry_is_used_when_mozilla_cannot_be_reached() {
    let s = server(fakes(), false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let m = models(&dir, &s, 1 << 20);
    let first = m.registry().await.unwrap();
    // Saved, a day old: a new cache with nothing listening at the address reads it.
    let path = dir.path().join("translate/registry.json");
    let mut old: Registry = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    old.fetched_at -= REGISTRY_TTL.as_secs() + 1;
    std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let gone = Models::new(dir.path().join("translate"), 1 << 20, Sources::local("http://127.0.0.1:9", &sha(ENGINE))).unwrap();
    let r = gone.registry().await.unwrap();
    assert_eq!(r.pairs, first.pairs);

    // Nothing saved and nothing listening: unavailable.
    let empty = tempfile::TempDir::new().unwrap();
    let none = Models::new(empty.path().join("translate"), 1 << 20, Sources::local("http://127.0.0.1:9", &sha(ENGINE))).unwrap();
    assert!(matches!(none.registry().await.unwrap_err(), ModelsError::Unavailable(_)));
}
