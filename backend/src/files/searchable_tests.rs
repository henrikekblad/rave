use std::sync::Arc;
use std::time::Duration;

use rusqlite::Connection;

use super::*;
use crate::files::db::{self as fdb, FileRow, NewContent, OnExisting, VersionRow};
use crate::ocr::Ocr;

const USER: &str = "ab12cd34";
const TEXT: &str = "Kvitto ICA Maxi. Summa att betala 214,40 kr. Tack för besöket och välkommen åter!";

struct Fx {
    _tmp: tempfile::TempDir,
    maker: Maker,
    store: Store,
}

fn fixture(quota_mb: u64) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let mut config = AppConfig::test_defaults();
    config.data_dir = dir.clone();
    config.files_enabled = true;
    config.files_quota_mb = quota_mb;
    let store = Store::of(&config, USER).unwrap();
    let maker = Maker {
        config: Arc::new(config),
        pools: Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, Duration::from_secs(600), 10)),
        server_db: Arc::new(db::server::ServerDb::open(&dir).unwrap()),
        events: Arc::new(EventBus::new()),
    };
    Fx { _tmp: tmp, maker, store }
}

/// An OCR whose worker is the shell script `script`.
fn ocr(script: &str) -> Ocr {
    Ocr::new("/bin/sh".into(), vec!["-c".into(), script.into(), "sh".into()], "/nonexistent".into(), "swe+eng".into(), &AppConfig::test_defaults())
}

/// A worker that makes "a searchable PDF" (`%PDF-` and the input's size).
fn maker_ocr() -> Ocr {
    ocr("n=$(wc -c); printf '%%PDF-1.7 searchable of %s bytes\\n%%%%EOF\\n' \"$n\"")
}

fn sha(data: &[u8]) -> String {
    crate::files::filter_save::sha256_hex(data)
}

impl Fx {
    async fn q<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> fdb::R<T> + Send + 'static) -> T {
        db::pool::with_user_db(&self.maker.pools, USER, move |c| Ok::<_, String>(f(c))).await.unwrap().unwrap()
    }

    async fn switch(&self, on: bool) {
        self.q(move |c| Ok(set_enabled(c, on)?)).await;
    }

    /// A file `name` in the top folder with `data` (recorded; the store is
    /// not needed for the original's bytes here).
    async fn add(&self, name: &str, data: &[u8], size: u64) -> FileRow {
        let content = NewContent {
            sha256: sha(data),
            size,
            mime: crate::files::kinds::mime_for(name, None),
            created_by: "web".into(),
            note: None,
            source: "upload".into(),
        };
        let name = name.to_string();
        self.q(move |c| Ok(fdb::add_file(c, None, &name, &content, OnExisting::Rename, None, 1000)?.0)).await
    }

    async fn after_read(&self, data: &[u8], ct: &str, text: &str, ocr: &Ocr) -> Outcome {
        self.maker.after_read(&self.store, Read { user: USER, sha: &sha(data), content_type: ct, data, text }, ocr).await
    }

    async fn file(&self, id: i64) -> (FileRow, Vec<VersionRow>) {
        self.q(move |c| Ok((fdb::get(c, id)?, fdb::versions(c, id)?))).await
    }
}

#[tokio::test]
async fn the_switch_is_off_by_default() {
    let fx = fixture(0);
    assert!(!fx.q(|c| Ok(enabled(c)?)).await);
    fx.switch(true).await;
    assert!(fx.q(|c| Ok(enabled(c)?)).await);
    fx.switch(false).await;
    assert!(!fx.q(|c| Ok(enabled(c)?)).await);
    // Off: a scan read stays as it is.
    let photo = b"photo of a receipt".to_vec();
    let f = fx.add("receipt.jpg", &photo, photo.len() as u64).await;
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Skipped("off, or no file to make searchable".into()));
    assert_eq!(fx.file(f.id).await.1.len(), 1);
}

#[tokio::test]
async fn a_photo_becomes_a_pdf_version_and_its_restore_brings_the_picture_back() {
    let fx = fixture(0);
    fx.switch(true).await;
    let photo = b"photo of a receipt".to_vec();
    let f = fx.add("receipt.jpg", &photo, photo.len() as u64).await;
    // Too little text: a photo, not a document.
    assert_eq!(fx.after_read(&photo, "image/jpeg", "EXIT 12", &maker_ocr()).await, Outcome::Skipped("too little text".into()));

    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Made(1));
    let (now, versions) = fx.file(f.id).await;
    assert_eq!((now.name.as_str(), now.mime.as_str()), ("receipt.pdf", "application/pdf"));
    assert_eq!(versions.len(), 2);
    let (pdf_v, orig_v) = (&versions[0], &versions[1]);
    assert_eq!(now.current_version_id, Some(pdf_v.id));
    assert_eq!((pdf_v.created_by.as_str(), pdf_v.note.as_deref()), (CREATED_BY, Some("receipt.jpg")));
    assert!(orig_v.pinned, "the original is kept");
    assert_eq!(orig_v.sha256, sha(&photo));
    // The PDF is in the store.
    let pdf = std::fs::read(fx.store.blob_path(&pdf_v.sha256)).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7 searchable of 18 bytes"));

    // Once: neither the original's bytes nor the PDF's are made again.
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Skipped("off, or no file to make searchable".into()));
    assert_eq!(fx.after_read(&pdf, "application/pdf", TEXT, &maker_ocr()).await, Outcome::Skipped("off, or no file to make searchable".into()));

    // The original, downloaded: its own name and type.
    let (id, ov) = (f.id, orig_v.clone());
    let as_orig = fx.q(move |c| as_version(c, fdb::get(c, id)?, &ov)).await;
    assert_eq!((as_orig.name.as_str(), as_orig.mime.as_str()), ("receipt.jpg", "image/jpeg"));

    // Restored: the picture again, as receipt.jpg; and never made again.
    let ov = orig_v.id;
    let restored = fx.q(move |c| fdb::restore_version(c, id, ov, "web", 2000)).await;
    assert_eq!((restored.name.as_str(), restored.mime.as_str()), ("receipt.jpg", "image/jpeg"));
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Skipped("off, or no file to make searchable".into()));
    // The PDF restored: receipt.pdf again.
    let pv = pdf_v.id;
    let again = fx.q(move |c| fdb::restore_version(c, id, pv, "web", 3000)).await;
    assert_eq!((again.name.as_str(), again.mime.as_str()), ("receipt.pdf", "application/pdf"));
}

#[tokio::test]
async fn names_taken_scanned_pdfs_and_copies() {
    let fx = fixture(0);
    fx.switch(true).await;
    // receipt.pdf is taken: the photo becomes another name.
    let other = fx.add("receipt.pdf", b"another pdf", 11).await;
    let photo = b"photo of a receipt".to_vec();
    let f = fx.add("receipt.jpg", &photo, photo.len() as u64).await;
    // A copy of the same photo gets the same PDF.
    let copy = fx.add("Copy of receipt.JPEG", &photo, photo.len() as u64).await;
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Made(2));
    let (now, _) = fx.file(f.id).await;
    assert!(now.name.ends_with(".pdf") && now.name != "receipt.pdf", "{}", now.name);
    assert_eq!(fx.file(other.id).await.0.name, "receipt.pdf");
    assert_eq!(fx.file(copy.id).await.0.name, "Copy of receipt.pdf");
    assert_eq!(fx.file(f.id).await.0.current_version_id.map(|_| ()), Some(()));

    // A scanned PDF keeps its name.
    let scan = b"%PDF-1.4 scanned".to_vec();
    let s = fx.add("scan.pdf", &scan, scan.len() as u64).await;
    assert_eq!(fx.after_read(&scan, "application/pdf", TEXT, &maker_ocr()).await, Outcome::Made(1));
    let (now, versions) = fx.file(s.id).await;
    assert_eq!((now.name.as_str(), versions.len()), ("scan.pdf", 2));
    // Restoring the scan: still scan.pdf.
    let (id, ov) = (s.id, versions[1].id);
    assert_eq!(fx.q(move |c| fdb::restore_version(c, id, ov, "web", 2000)).await.name, "scan.pdf");

    // Nothing to make (a PDF with text, signed, ...): the file stays.
    let typed = b"%PDF-1.4 typed".to_vec();
    let t = fx.add("offer.pdf", &typed, typed.len() as u64).await;
    let skip = ocr("cat >/dev/null; echo HasText >&2; exit 67");
    assert_eq!(fx.after_read(&typed, "application/pdf", TEXT, &skip).await, Outcome::Skipped("HasText".into()));
    // What the worker found is kept: *Make searchable* is not offered on it.
    let typed_sha = sha(&typed);
    assert_eq!(fx.q(move |c| Ok(look(c, &typed_sha)?)).await, Some(Look::Text));
    let failing = ocr("cat >/dev/null; exit 3");
    assert!(matches!(fx.after_read(&typed, "application/pdf", TEXT, &failing).await, Outcome::Failed(_)));
    assert_eq!(fx.file(t.id).await.1.len(), 1);
    // Not a picture or PDF.
    assert!(matches!(fx.after_read(b"text", "text/plain", TEXT, &maker_ocr()).await, Outcome::Skipped(_)));
}

#[tokio::test]
async fn over_the_quota_the_original_stays() {
    let fx = fixture(1);
    fx.switch(true).await;
    let photo = b"photo of a receipt".to_vec();
    // The photo takes all but a few bytes of the 1 MB quota.
    let f = fx.add("receipt.jpg", &photo, (1 << 20) - 8).await;
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::QuotaFull);
    let (now, versions) = fx.file(f.id).await;
    assert_eq!((now.name.as_str(), versions.len()), ("receipt.jpg", 1));
    assert!(!versions[0].pinned);
}

#[test]
fn extensions() {
    assert_eq!(with_ext("receipt.jpg", "pdf"), "receipt.pdf");
    assert_eq!(with_ext("IMG_0001.HEIC", "pdf"), "IMG_0001.pdf");
    assert_eq!(with_ext("scan", "pdf"), "scan.pdf");
    assert_eq!(with_ext(".hidden", "pdf"), ".hidden.pdf");
    assert_eq!(with_ext("receipt.pdf", ""), "receipt");
    assert_eq!(ext_of("a.b.TIFF"), "TIFF");
}

#[test]
fn what_the_worker_says_it_skipped() {
    assert_eq!(Look::of_skip("HasText"), Look::Text);
    assert_eq!(Look::of_skip("page 2: bad image\nTooManyPages"), Look::TooLarge);
    assert_eq!(Look::of_skip("the PDF is over 100 bytes"), Look::TooLarge);
    for why in ["signed PDF", "encrypted PDF", "NoScans", "no text found", ""] {
        assert_eq!(Look::of_skip(why), Look::NotReadable, "{why}");
    }
    for l in [Look::Scan, Look::Text, Look::NotReadable, Look::TooLarge] {
        assert_eq!(Look::parse(l.as_str()), Some(l));
    }
    assert_eq!(Look::parse("other"), None);
}

/// What a look found goes with the bytes: a file deleted for good leaves no
/// `files_searchable_look:` key behind (they were only cleared when a job
/// started, so a user who never starts one kept them all).
#[tokio::test]
async fn a_look_goes_with_the_bytes() {
    let fx = fixture(0);
    let typed = b"%PDF-1.4 typed".to_vec();
    let f = fx.add("offer.pdf", &typed, typed.len() as u64).await;
    let s = sha(&typed);
    let s2 = s.clone();
    fx.q(move |c| Ok(set_look(c, &s2, Look::Text)?)).await;
    let id = f.id;
    fx.q(move |c| {
        fdb::trash(c, id, 1000)?;
        fdb::purge(c, &[id])
    })
    .await;
    assert_eq!(fx.q(move |c| Ok(look(c, &s)?)).await, None);
}

/// The user's upload slots all taken (a big upload going): the searchable
/// PDF waits for one rather than failing (the OCR's work thrown away), for
/// a while.
#[tokio::test]
async fn a_searchable_pdf_waits_for_an_upload_slot() {
    let fx = fixture(0);
    fx.switch(true).await;
    let photo = b"photo of a receipt".to_vec();
    let f = fx.add("receipt.jpg", &photo, photo.len() as u64).await;
    let full = || (0..crate::files::store::MAX_UPLOADS).map(|_| crate::files::store::begin_upload(&fx.store).unwrap()).collect::<Vec<_>>();
    let slots = full();
    let freed = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(slots);
    });
    assert_eq!(fx.after_read(&photo, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Made(1));
    freed.await.unwrap();
    assert_eq!(fx.file(f.id).await.0.name, "receipt.pdf");

    // Busy past the wait: it fails (tried again later), the original as it was.
    let other = b"photo of another receipt".to_vec();
    let g = fx.add("other.jpg", &other, other.len() as u64).await;
    let _slots = full();
    assert_eq!(fx.after_read(&other, "image/jpeg", TEXT, &maker_ocr()).await, Outcome::Failed("the user's uploads are busy".into()));
    assert_eq!(fx.file(g.id).await.0.name, "other.jpg");
}
