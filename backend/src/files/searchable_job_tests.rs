use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::config::AppConfig;
use crate::files::db::{self as fdb, NewContent, OnExisting};
use crate::realtime::events::EventBus;

const USER: &str = "ab12cd34";

struct Fx {
    _tmp: tempfile::TempDir,
    env: Env,
    store: Store,
}

/// A worker that, by what it is given: says a typed PDF has text, a signed
/// one is signed, fails on `broken`, and else makes "a searchable PDF" (a
/// quick look says yes).
const WORKER: &str = r#"d=$(cat); case "$d" in
  *typed*) echo HasText >&2; exit 67;;
  *signed*) echo 'signed PDF' >&2; exit 67;;
  *broken*) exit 3;;
esac
case " $* " in *" --probe "*) exit 0;; esac
printf '%%PDF-1.7 searchable\n%%%%EOF\n'"#;

fn fixture(quota_mb: u64, worker: &str) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let mut config = AppConfig::test_defaults();
    config.data_dir = dir.clone();
    config.files_enabled = true;
    config.files_quota_mb = quota_mb;
    config.ocr_min_image_bytes = 1;
    config.ocr_max_bytes = 4096;
    let store = Store::of(&config, USER).unwrap();
    let ocr = Ocr::new("/bin/sh".into(), vec!["-c".into(), worker.into(), "sh".into()], "/nonexistent".into(), "swe+eng".into(), &config);
    let maker = Maker {
        config: Arc::new(config),
        pools: Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, Duration::from_secs(600), 10)),
        server_db: Arc::new(db::server::ServerDb::open(&dir).unwrap()),
        events: Arc::new(EventBus::new()),
    };
    Fx { _tmp: tmp, env: Env { maker: Arc::new(maker), ocr: Arc::new(ocr), engine: None }, store }
}

impl Fx {
    async fn q<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static) -> T {
        db_call(&self.env, USER, f).await.unwrap()
    }

    /// A file `name` in `parent` with `data`, its blob in the store.
    async fn add(&self, parent: Option<i64>, name: &str, data: &[u8]) -> i64 {
        let sha = crate::files::filter_save::sha256_hex(data);
        let path = self.store.blob_path(&sha);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        let content = NewContent {
            sha256: sha,
            size: data.len() as u64,
            mime: crate::files::kinds::mime_for(name, None),
            created_by: "web".into(),
            note: None,
            source: "upload".into(),
        };
        let name = name.to_string();
        self.q(move |c| fdb::add_file(c, parent, &name, &content, OnExisting::Rename, None, 1000).map(|f| f.0.id).map_err(|e| format!("{e:?}"))).await
    }

    async fn folder(&self, parent: Option<i64>, name: &str) -> i64 {
        let name = name.to_string();
        self.q(move |c| fdb::create_folder(c, parent, &name, 1000).map(|f| f.id).map_err(|e| format!("{e:?}"))).await
    }

    async fn name(&self, id: i64) -> String {
        self.q(move |c| fdb::get(c, id).map(|f| f.name).map_err(|e| format!("{e:?}"))).await
    }

    async fn job(&self, id: &str) -> JobView {
        let id = id.to_string();
        self.q(move |c| job(c, &id)).await.unwrap()
    }
}

#[tokio::test]
async fn what_is_offered() {
    let fx = fixture(0, WORKER);
    let photo = fx.add(None, "receipt.jpg", b"photo of a receipt").await;
    let scan = fx.add(None, "scan.pdf", b"%PDF-1.4 scan").await;
    let typed = fx.add(None, "offer.pdf", b"%PDF-1.4 typed").await;
    let notes = fx.add(None, "notes.txt", b"notes").await;
    let big = fx.add(None, "poster.png", &[7u8; 5000]).await;
    let dir = fx.folder(None, "Receipts").await;
    let found = check(&fx.env, USER, vec![photo, scan, typed, notes, big, dir, 999]).await.unwrap();
    assert_eq!(found[&photo], Status::Candidate);
    // The PDFs were looked at: a scan, and one with text.
    assert_eq!(found[&scan], Status::Candidate);
    assert_eq!(found[&typed], Status::HasText);
    assert_eq!(found[&notes], Status::NotAScan);
    assert_eq!(found[&big], Status::TooLarge);
    assert_eq!(found[&dir], Status::NotAScan);
    assert!(!found.contains_key(&999));
    // What the looks found is kept: a worker that fails now changes nothing.
    let mut broken = fx.env.clone();
    broken.ocr = Arc::new(Ocr::new("/bin/sh".into(), vec!["-c".into(), "exit 3".into(), "sh".into()], "/x".into(), "swe".into(), &fx.env.maker.config));
    let again = check(&broken, USER, vec![scan, typed]).await.unwrap();
    assert_eq!((again[&scan], again[&typed]), (Status::Candidate, Status::HasText));
    // A PDF looked at by a worker that could not start stays unknown (asked again later).
    let other = fx.add(None, "other.pdf", b"%PDF-1.4 other").await;
    let mut missing = fx.env.clone();
    missing.ocr = Arc::new(Ocr::new("/nonexistent/worker".into(), vec![], "/x".into(), "swe".into(), &fx.env.maker.config));
    assert_eq!(check(&missing, USER, vec![other]).await.unwrap()[&other], Status::Unknown);
}

/// A quick look that crashes or runs out of time is kept as not readable:
/// the PDF is not looked at again on every check (each look holds the
/// server's one look slot for up to its time limit).
#[tokio::test]
async fn a_look_that_crashes_or_times_out_is_kept() {
    let fx = fixture(0, WORKER);
    let crash = fx.add(None, "crash.pdf", b"%PDF-1.4 crash").await;
    let mut broken = fx.env.clone();
    broken.ocr = Arc::new(Ocr::new("/bin/sh".into(), vec!["-c".into(), "kill -SEGV $$".into(), "sh".into()], "/x".into(), "swe".into(), &fx.env.maker.config));
    assert_eq!(check(&broken, USER, vec![crash]).await.unwrap()[&crash], Status::NotReadable);
    // Kept: the worker that works now is not asked.
    assert_eq!(check(&fx.env, USER, vec![crash]).await.unwrap()[&crash], Status::NotReadable);

    let slow = fx.add(None, "slow.pdf", b"%PDF-1.4 slow").await;
    let mut config = (*fx.env.maker.config).clone();
    config.ocr_timeout_secs = 1;
    let mut hung = fx.env.clone();
    hung.ocr = Arc::new(Ocr::new("/bin/sh".into(), vec!["-c".into(), "cat >/dev/null; sleep 30".into(), "sh".into()], "/x".into(), "swe".into(), &config));
    assert_eq!(check(&hung, USER, vec![slow]).await.unwrap()[&slow], Status::NotReadable);
    assert_eq!(check(&fx.env, USER, vec![slow]).await.unwrap()[&slow], Status::NotReadable);
}

#[test]
fn too_little_text_is_a_photo() {
    let config = {
        let mut c = AppConfig::test_defaults();
        c.ocr_min_image_bytes = 1;
        c
    };
    let ocr = Ocr::new("/bin/sh".into(), vec![], "/x".into(), "swe".into(), &config);
    let it = Item {
        id: 1,
        name: "IMG_1.jpg".into(),
        mime: "image/jpeg".into(),
        is_file: true,
        trashed: false,
        sha: Some("aa".into()),
        size: 100,
        made: false,
        look: None,
    };
    assert_eq!(status_of(&it, &ocr, 1 << 30, None), Status::Candidate);
    assert_eq!(status_of(&it, &ocr, 1 << 30, Some("EXIT 12")), Status::NotReadable);
    assert_eq!(status_of(&it, &ocr, 1 << 30, Some("Kvitto ICA Maxi. Summa att betala 214,40 kr. Tack för besöket!")), Status::Candidate);
    assert_eq!(status_of(&it, &ocr, 50, None), Status::TooLarge, "over the largest file");
    assert_eq!(status_of(&Item { made: true, ..it.clone() }, &ocr, 1 << 30, None), Status::Made);
    assert_eq!(status_of(&Item { trashed: true, ..it.clone() }, &ocr, 1 << 30, None), Status::NotAScan);
    let pdf = Item { name: "a.pdf".into(), mime: "application/pdf".into(), ..it };
    assert_eq!(status_of(&pdf, &ocr, 1 << 30, None), Status::Unknown);
    assert_eq!(status_of(&Item { look: Some(Look::Scan), ..pdf.clone() }, &ocr, 1 << 30, None), Status::Candidate);
    assert_eq!(status_of(&Item { look: Some(Look::TooLarge), ..pdf }, &ocr, 1 << 30, None), Status::TooLarge);
}

#[tokio::test]
async fn a_folder_with_or_without_its_subfolders() {
    let fx = fixture(0, WORKER);
    let top = fx.add(None, "top.jpg", b"top photo").await;
    let dir = fx.folder(None, "Receipts").await;
    let a = fx.add(Some(dir), "a.jpg", b"photo a").await;
    let _doc = fx.add(Some(dir), "letter.txt", b"a letter").await;
    let sub = fx.folder(Some(dir), "2026").await;
    let b = fx.add(Some(sub), "b.pdf", b"%PDF-1.4 b").await;
    let of = |scope: Scope| {
        let env = fx.env.clone();
        async move { db_call(&env, USER, move |c| files_of(c, &scope).map_err(|e| e.to_string())).await.unwrap() }
    };
    assert_eq!(of(Scope::Folder { id: Some(dir), subfolders: false }).await, vec![a]);
    assert_eq!(of(Scope::Folder { id: Some(dir), subfolders: true }).await, vec![a, b]);
    assert_eq!(of(Scope::Folder { id: None, subfolders: false }).await, vec![top]);
    assert_eq!(of(Scope::Folder { id: None, subfolders: true }).await, vec![top, a, b]);
    assert_eq!(of(Scope::All).await, vec![top, a, b]);
    // Picked: as they are, a folder with all in it.
    assert_eq!(of(Scope::Files { ids: vec![sub, top, top] }).await, vec![b, top]);
}

async fn run_to_end(fx: &Fx, id: &str) -> JobView {
    run(&fx.env, USER, id).await;
    fx.job(id).await
}

#[tokio::test]
async fn a_job_counts_how_each_file_ended() {
    let fx = fixture(0, WORKER);
    let photo = fx.add(None, "receipt.jpg", b"photo of a receipt").await;
    let typed = fx.add(None, "offer.pdf", b"%PDF-1.4 typed").await;
    let signed = fx.add(None, "contract.pdf", b"%PDF-1.4 signed").await;
    let broken = fx.add(None, "broken.jpg", b"broken photo").await;
    let big = fx.add(None, "poster.png", &[7u8; 5000]).await;
    let notes = fx.add(None, "notes.txt", b"notes").await;
    let ids = vec![photo, typed, signed, broken, big, notes];
    let id = fx.q(move |c| start(c, Scope::Files { ids: ids.clone() }, "", ids)).await;
    let v = run_to_end(&fx, &id).await;
    assert_eq!(v.state, "done");
    assert_eq!((v.total, v.done), (6, 6));
    assert_eq!(v.counts, Counts { made: 1, already_text: 1, not_readable: 2, quota_full: 0, too_large: 1, failed: 1 });
    assert_eq!(fx.name(photo).await, "receipt.pdf");
    // Once: a second job finds it made, and the typed PDF known.
    let ids = vec![photo, typed];
    let id = fx.q(move |c| start(c, Scope::Files { ids: ids.clone() }, "", ids)).await;
    assert_eq!(run_to_end(&fx, &id).await.counts, Counts { already_text: 2, ..Counts::default() });
    let views = fx.q(views).await;
    assert_eq!(views.len(), 2);
}

#[tokio::test]
async fn over_the_quota_the_original_stays() {
    let fx = fixture(1, WORKER);
    // Nearly 1 MB taken.
    let filler = vec![1u8; (1 << 20) - 16];
    fx.add(None, "filler.bin", &filler).await;
    let photo = fx.add(None, "receipt.jpg", b"photo of a receipt").await;
    let id = fx.q(move |c| start(c, Scope::Files { ids: vec![photo] }, "receipt.jpg", vec![photo])).await;
    let v = run_to_end(&fx, &id).await;
    assert_eq!(v.counts, Counts { quota_full: 1, ..Counts::default() });
    assert_eq!(fx.name(photo).await, "receipt.jpg");
}

#[tokio::test]
async fn a_second_start_adds_to_the_running_job_and_a_round_counts_once() {
    let fx = fixture(0, WORKER);
    let a = fx.add(None, "a.jpg", b"photo a").await;
    let b = fx.add(None, "b.jpg", b"photo b").await;
    let first = fx.q(move |c| start(c, Scope::Files { ids: vec![a] }, "a.jpg", vec![a])).await;
    let second = fx.q(move |c| start(c, Scope::Folder { id: None, subfolders: false }, "", vec![a, b])).await;
    assert_eq!(first, second, "one job per user");
    let v = fx.job(&first).await;
    assert_eq!((v.total, v.title.as_str()), (2, ""));
    // A round saved twice (a restart between) counts once.
    let one = Counts { made: 1, ..Counts::default() };
    let (id, c1) = (first.clone(), one.clone());
    fx.q(move |c| save_round(c, &id, 0, 1, &c1, Some("a.jpg"), &[])).await;
    let (id, c1) = (first.clone(), one.clone());
    fx.q(move |c| save_round(c, &id, 0, 1, &c1, Some("a.jpg"), &[])).await;
    let v = fx.job(&first).await;
    assert_eq!((v.done, v.counts.made, v.current.as_deref()), (1, 1, Some("a.jpg")));
    // Stopped: it ends cancelled where it stood, and resumes from there.
    let id = first.clone();
    fx.q(move |c| jobs::request_cancel(c, &id).map_err(String::from)).await;
    let v = run_to_end(&fx, &first).await;
    assert_eq!((v.state.as_str(), v.done), ("cancelled", 1));
    let id = first.clone();
    fx.q(move |c| jobs::set_state(c, &id, state::RUNNING, None).map_err(String::from)).await;
    let v = run_to_end(&fx, &first).await;
    assert_eq!((v.state.as_str(), v.done, v.counts.made), ("done", 2, 2));
    assert_eq!(fx.name(b).await, "b.pdf");
}

/// A check keeps to its budget: while another check's look holds the
/// worker, its own PDFs stay unknown (asked again later) rather than the
/// request waiting for the other one to end.
#[tokio::test]
async fn a_check_does_not_wait_behind_another_look() {
    let fx = fixture(0, WORKER);
    let scan = fx.add(None, "scan.pdf", b"%PDF-1.4 scan").await;
    let held = probing().lock_owned().await;
    let started = std::time::Instant::now();
    let found = tokio::time::timeout(PROBE_BUDGET * 3, check(&fx.env, USER, vec![scan])).await.expect("the check waited on the other look").unwrap();
    assert_eq!(found[&scan], Status::Unknown);
    assert!(started.elapsed() < PROBE_BUDGET * 2);
    drop(held);
    assert_eq!(check(&fx.env, USER, vec![scan]).await.unwrap()[&scan], Status::Candidate);
}

/// Files added to a job asked to stop (it has not yet): it goes on with
/// them rather than ending cancelled with them left undone.
#[tokio::test]
async fn files_added_while_stopping_are_made() {
    let fx = fixture(0, WORKER);
    let a = fx.add(None, "a.jpg", b"photo a").await;
    let b = fx.add(None, "b.jpg", b"photo b").await;
    let first = fx.q(move |c| start(c, Scope::Files { ids: vec![a] }, "a.jpg", vec![a])).await;
    let id = first.clone();
    fx.q(move |c| jobs::request_cancel(c, &id).map_err(String::from)).await;
    let second = fx.q(move |c| start(c, Scope::Files { ids: vec![b] }, "b.jpg", vec![b])).await;
    assert_eq!(first, second);
    assert!(!fx.job(&first).await.cancel_requested);
    let v = run_to_end(&fx, &first).await;
    assert_eq!((v.state.as_str(), v.done, v.counts.made), ("done", 2, 2));
}

/// A folder in a selection counts its scans only, as *Make searchable* on
/// the folder does; a file picked counts whatever it is.
#[tokio::test]
async fn a_folder_picked_with_files_counts_its_scans_only() {
    let fx = fixture(0, WORKER);
    let dir = fx.folder(None, "Receipts").await;
    let a = fx.add(Some(dir), "a.jpg", b"photo a").await;
    let _letter = fx.add(Some(dir), "letter.txt", b"a letter").await;
    let notes = fx.add(None, "notes.txt", b"notes").await;
    let scope = Scope::Files { ids: vec![dir, notes] };
    let files = fx.q(move |c| files_of(c, &scope).map_err(|e| e.to_string())).await;
    assert_eq!(files, vec![a, notes]);
}

/// *Resume* on a job that ended tries its failed files again, and only
/// those; with none failed there is nothing to resume.
#[tokio::test]
async fn resume_tries_the_failed_files_again() {
    let fx = fixture(0, WORKER);
    let photo = fx.add(None, "receipt.jpg", b"photo of a receipt").await;
    let broken = fx.add(None, "broken.jpg", b"broken photo").await;
    let notes = fx.add(None, "notes.txt", b"notes").await;
    let ids = vec![photo, broken, notes];
    let id = fx.q(move |c| start(c, Scope::Files { ids: ids.clone() }, "", ids)).await;
    let v = run_to_end(&fx, &id).await;
    assert_eq!((v.state.as_str(), v.counts.made, v.counts.failed, v.counts.not_readable), ("done", 1, 1, 1));

    // The worker works now: only the failed one is made, the summary adds up.
    let mut fixed = fx.env.clone();
    fixed.ocr = Arc::new(Ocr::new("/bin/sh".into(), vec!["-c".into(), "cat >/dev/null; printf '%%PDF-1.7 searchable\\n'".into(), "sh".into()], "/x".into(), "swe".into(), &fx.env.maker.config));
    let i = id.clone();
    assert!(fx.q(move |c| ready_to_resume(c, &i)).await);
    let i = id.clone();
    fx.q(move |c| jobs::set_state(c, &i, state::RUNNING, None).map_err(String::from)).await;
    run(&fixed, USER, &id).await;
    let v = fx.job(&id).await;
    assert_eq!((v.state.as_str(), v.total, v.done), ("done", 3, 3));
    assert_eq!(v.counts, Counts { made: 2, not_readable: 1, ..Counts::default() });
    assert_eq!(fx.name(broken).await, "broken.pdf");
    // Nothing failed: nothing to resume.
    let i = id.clone();
    assert!(!fx.q(move |c| ready_to_resume(c, &i)).await);
}
