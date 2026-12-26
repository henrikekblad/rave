//! Import mail from a file: a Google Takeout archive or its
//! `.mbox`, any other mbox (Thunderbird, Apple Mail, mutt), or an Outlook
//! `.pst` file, into the mailbox here, in the background.
//!
//! - **Sources** (`source`): one [`source::MailSource`] per kind of file,
//!   each a list of folders and one message after another from a position.
//!   The file is uploaded in chunks (resumable), picked in Files, or put on
//!   the server by the administrator (`uploads`).
//! - **Where mail goes**: a message with Takeout's `X-Gmail-Labels` goes
//!   where the whole-account Gmail import puts it (`gmail::map_message`):
//!   Inbox, Sent or Archive, labels as tags, inbox categories to Archive
//!   tagged, starred as `\Flagged`, read unless labelled Unread; Spam, Trash,
//!   chats and drafts are not imported. Any other message goes by its
//!   folder: the source's folders are planned as an IMAP server's are
//!   (`import_plan`: Inbox, Sent, Archive, Junk, Trash to the folders here
//!   with that use; others by name, optionally under a prefix; Junk and
//!   Trash only when chosen; Drafts not imported). Read, flagged and
//!   answered states and keywords come from the file (`mbox::Marks`,
//!   Outlook's flags), its original arrival time too.
//! - **Storing, the same as every import** (`import_store`): IMAP APPEND
//!   with the user's own login, keywords where the folder here takes them,
//!   quiet marks so imported mail is not new mail.
//! - **Not twice**: a message is skipped when the user's fetching has it
//!   already, when the mailbox here has a copy (`matching`: by Message-ID,
//!   sender, Date and size), when the user deleted it here on purpose, or
//!   when this import stored the same Message-ID before; so it can run next
//!   to or after an IMAP import of the same account. Each message carries
//!   `X-Rave-Import-Id:` (keyed on the job and the message's place in the
//!   file), by which the first message after a restart is looked for, as it
//!   may have arrived before the position was saved.
//! - **The job** is a row of `tag_jobs` (kind [`KIND`]; its plan is
//!   [`Plan`] as JSON, with the position in the file, so a restart, Stop or
//!   a lost login resumes where it stood), one running per user, apart
//!   from the tag and bulk jobs. Stop ends it after the current message
//!   (state `cancelled`, resumable); a full mailbox or a damaged file fails
//!   it (resumable after the cause is fixed). A dry run reads the file and
//!   counts what it would bring, by folder and reason, without storing.
//! - **Room**: starting needs the file's size free in the mailbox (when it
//!   has a quota), unless the user says go anyway (duplicates may make it
//!   fit).

pub mod mbox;
pub mod pst;
pub mod source;
pub mod uploads;
#[cfg(test)]
mod e2e;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};

use self::mbox::Skip;
use self::source::{Format, Item, MailSource, Position, SourceError, Unit};
use self::uploads::SourceRef;
use super::gmail::{self, Place};
use super::import_plan::{self, Here, Role};
use super::import_store::{self as store, Find, Keywords, Targets};
use super::matching::{local_copies, same_message};
use super::remote::{RemoteFolder, RemoteMeta};
use super::{FetchError, FetchService};
use crate::db;
use crate::db::tag_jobs::{self as jobs, JobFailure};
use crate::imap::client::ImapCredentials;

/// The `tag_jobs.kind` of a mail import.
pub const KIND: &str = "mail_import";
/// The header that finds a message this import stored (see the module comment).
pub const IMPORT_ID_HEADER: &str = super::import_imap::IMPORT_ID_HEADER;
/// Messages looked up and counted together.
const BATCH: usize = 50;
/// Bytes of messages read ahead of storing at most (one larger message
/// alone takes all of it): the file is read far faster than mail is stored.
const IN_FLIGHT_BYTES: usize = if cfg!(test) { 4096 } else { 64 << 20 };
/// Message-IDs this run stored, kept to skip a second copy in the file.
const MAX_SEEN: usize = 500_000;
/// Folders of a source at most.
pub const MAX_UNITS: usize = 5_000;
/// Longest reason in the failures list.
const FAILURE_TEXT: usize = 160;
/// The job's error while it waits for the user's login here.
pub const WAITING_FOR_LOGIN: &str = "Waiting for your login here: the import goes on once you are signed in";

/// What the server-side job needs: the fetch service (storing, lookups)
/// and where the files are.
#[derive(Clone)]
pub struct Env {
    pub svc: Arc<FetchService>,
    pub data_dir: PathBuf,
    pub files_dir: Option<String>,
}

impl Env {
    pub fn dir(&self, user: &str) -> Option<PathBuf> {
        uploads::user_dir(&self.data_dir, user)
    }

    pub fn path(&self, user: &str, source: &SourceRef) -> Option<PathBuf> {
        uploads::path_of(&self.data_dir, self.files_dir.as_deref(), user, source)
    }
}

static ENV: OnceLock<Env> = OnceLock::new();

/// Set up with the fetch service (`fetch::init`).
pub fn init(env: Env) {
    let _ = ENV.set(env);
}

/// The server's mail import, when other accounts are on.
pub fn env() -> Option<&'static Env> {
    ENV.get()
}

/// How many messages ended how.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportCounts"))]
pub struct Counts {
    /// Stored here (in a dry run: would be).
    pub imported: u32,
    /// Here already (fetched, imported, or a copy in the mailbox).
    pub already_here: u32,
    /// Deleted here on purpose before: not brought back.
    pub deleted_here: u32,
    pub drafts: u32,
    /// Gmail's Spam and Trash.
    pub spam_trash: u32,
    /// Google Chat conversations.
    pub chats: u32,
    /// Marked deleted in the file (not compacted away yet).
    pub deleted: u32,
    /// Contacts, appointments, tasks, notes (Outlook).
    pub not_mail: u32,
    /// Larger than the server takes (`FETCH_MAX_MESSAGE_MB`).
    pub too_large: u32,
    /// Could not be read or stored (see the job's failures).
    pub failed: u32,
}

impl Counts {
    fn skip(&mut self, s: Skip) {
        match s {
            Skip::Draft => self.drafts += 1,
            Skip::SpamTrash => self.spam_trash += 1,
            Skip::Chat => self.chats += 1,
            Skip::Deleted => self.deleted += 1,
            Skip::NotMail => self.not_mail += 1,
        }
    }
}

/// One folder of the source, where it goes here and whether it is imported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportFolder"))]
pub struct Folder {
    /// Its path in the file (levels joined by `/`): the id the browser sends back.
    pub name: String,
    /// `inbox`, `sent`, `archive`, `drafts`, `junk`, `trash` or `other`.
    pub role: String,
    /// The folder here (decoded, levels joined by `/`); `None`: not imported (drafts).
    pub target: Option<String>,
    /// Its messages carry Gmail's labels (Takeout): they go by those, not by `target`.
    pub labels: bool,
    pub chosen: bool,
    /// Made here when the import reaches it.
    pub new_here: bool,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes: u64,
    pub messages: Option<u32>,
    /// The folder here, raw (modified UTF-7, the delimiter here).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(skip))]
    pub target_raw: Option<String>,
}

/// A mail import's plan, kept as JSON in `tag_jobs.plan`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub source: SourceRef,
    /// The file's name (shown).
    pub name: String,
    pub format: Format,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub prefix: Option<String>,
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub pos: Position,
    #[serde(default)]
    pub counts: Counts,
    /// Bytes of the chosen folders (mbox), and how far reading got.
    #[serde(default)]
    pub bytes_total: u64,
    #[serde(default)]
    pub bytes_done: u64,
    /// Messages from `pos` on may have been stored after the position was
    /// last saved (a restart): the first [`BATCH`] of the next run are looked
    /// for before they are stored again. Set (and saved) before the first
    /// message of a batch is stored, cleared when the batch's end is saved.
    #[serde(default)]
    pub check_first: bool,
}

/// The folders of a source planned like an IMAP server's (`import_plan`).
/// `labelled`: units whose messages carry Gmail's labels.
pub fn plan_folders(units: &[Unit], labelled: &[bool], here: &Here, prefix: Option<&str>, choices: &HashMap<String, bool>) -> Vec<Folder> {
    let remote: Vec<RemoteFolder> = units
        .iter()
        .map(|u| RemoteFolder {
            name: crate::imap_utf7::encode(&u.name),
            attributes: u.special.iter().cloned().collect(),
            delimiter: Some("/".into()),
        })
        .collect();
    let choices_raw: HashMap<String, bool> = choices.iter().map(|(k, v)| (crate::imap_utf7::encode(k), *v)).collect();
    let planned = import_plan::plan(&remote, here, prefix, &choices_raw);
    units
        .iter()
        .zip(labelled)
        .map(|(u, labels)| {
            let raw = crate::imap_utf7::encode(&u.name);
            let p = planned.iter().find(|p| p.name == raw);
            let role = p.map_or(Role::Other, |p| p.role);
            let chosen = match (p, labels) {
                // Takeout's mbox holds Spam and Trash too: they are skipped by label.
                (_, true) => choices.get(&u.name).copied().unwrap_or(true),
                (Some(p), false) => p.chosen,
                (None, false) => false,
            };
            Folder {
                name: u.name.clone(),
                role: serde_json::to_value(role).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "other".into()),
                target: if *labels { None } else { p.and_then(|p| p.target_display.clone()) },
                target_raw: if *labels { None } else { p.and_then(|p| p.target.clone()) },
                labels: *labels,
                chosen,
                new_here: !*labels && p.is_some_and(|p| p.new_here),
                bytes: u.bytes,
                messages: u.messages,
            }
        })
        .collect()
}

/// Whether an mbox unit's first message carries Gmail's labels (Takeout).
/// `zip`: the archive, opened once for all its units.
fn labelled(path: &Path, zip: Option<&mut zip::ZipArchive<std::fs::File>>, unit: &Unit) -> bool {
    use std::io::Read;
    let mut head = vec![0u8; 16 * 1024];
    let n = match (&unit.entry, zip) {
        (None, _) => std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0),
        (Some(_), None) => 0,
        (Some(entry), Some(zip)) => (|| {
            let mut e = zip.by_name(entry).ok()?;
            let mut n = 0;
            while n < head.len() {
                match e.read(&mut head[n..]) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => n += k,
                }
            }
            Some(n)
        })()
        .unwrap_or(0),
    };
    // Takeout puts the labels among the first header fields.
    String::from_utf8_lossy(&head[..n]).to_ascii_lowercase().contains("\nx-gmail-labels:")
}

/// Open a source file as its format says. Runs on a blocking thread.
pub fn open_source(path: &Path, format: Format, name: &str, max: usize) -> Result<Box<dyn MailSource>, SourceError> {
    if !path.exists() {
        return Err(SourceError::Gone);
    }
    Ok(match format {
        Format::Mbox => Box::new(source::MboxSource::file(path, name, max)?),
        Format::Zip => Box::new(source::MboxSource::zip(path, max)?),
        Format::Pst => Box::new(pst::PstSource::open(path, max)?),
    })
}

/// What looking at a file before an import finds: its format and folders
/// (whether each is labelled by Gmail). Runs on a blocking thread.
pub fn inspect(path: &Path, name: &str, max: usize) -> Result<(Format, Vec<Unit>, Vec<bool>), SourceError> {
    let format = source::sniff(path)?;
    let src = open_source(path, format, name, max)?;
    let units = src.units().to_vec();
    if units.len() > MAX_UNITS {
        return Err(SourceError::Bad(format!("The file has more than {MAX_UNITS} folders")));
    }
    // The archive's directory is read once, not once per folder.
    let mut zip = if format == Format::Zip { std::fs::File::open(path).ok().and_then(|f| zip::ZipArchive::new(f).ok()) } else { None };
    let labels = units.iter().map(|u| format != Format::Pst && labelled(path, zip.as_mut(), u)).collect();
    Ok((format, units, labels))
}

/// The folders here, listed with the user's login (two tries, as the IMAP
/// import does), or none without one (a dry run plans with defaults).
pub async fn here(svc: &FetchService, creds: Option<&ImapCredentials>) -> Here {
    let Some(creds) = creds else { return Here::from_list(&[]) };
    for _ in 0..2 {
        if let Ok(f) = svc.local_imap.list_folders(creds).await {
            return Here::from_list(&f);
        }
    }
    Here::from_list(&[])
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

/// How one run of a job ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done,
    /// Stopped (the user, or the job is gone).
    Stopped,
    /// Failed for now; the job is `failed` and can be resumed.
    Failed(String),
    /// The user's login here is not known: the job stays running and goes
    /// on when they sign in (`resume_pending`).
    NeedsLogin,
}

/// Users with a mail import running in this process → (job, stop).
static RUNNING: LazyLock<DashMap<String, (String, Arc<AtomicBool>)>> = LazyLock::new(DashMap::new);

struct Running(String);

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.remove(&self.0);
    }
}

/// The mail import running for the user in this process, if any.
pub fn running(user: &str) -> Option<String> {
    RUNNING.get(user).map(|r| r.0.clone())
}

/// Run the job in the background. False when one runs for the user already.
pub fn spawn(env: Env, user: &str, job_id: &str) -> bool {
    use dashmap::mapref::entry::Entry;
    let stop = Arc::new(AtomicBool::new(false));
    match RUNNING.entry(user.to_string()) {
        Entry::Occupied(_) => return false,
        Entry::Vacant(e) => {
            e.insert((job_id.to_string(), Arc::clone(&stop)));
        }
    }
    let (user, job) = (user.to_string(), job_id.to_string());
    tokio::spawn(async move {
        let _guard = Running(user.clone());
        let out = run_once(&env, &user, &job, &stop).await;
        tracing::info!(job = %job, outcome = ?outcome_name(&out), "Mail import: run ended");
    });
    true
}

fn outcome_name(o: &Outcome) -> &'static str {
    match o {
        Outcome::Done => "done",
        Outcome::Stopped => "stopped",
        Outcome::Failed(_) => "failed",
        Outcome::NeedsLogin => "needs_login",
    }
}

/// Stop the user's job after the message it is on.
pub fn signal_stop(user: &str, job_id: &str) {
    if let Some(r) = RUNNING.get(user)
        && r.0 == job_id
    {
        r.1.store(true, Ordering::Relaxed);
    }
}

/// Start the user's mail import a restart (or a missing login) left
/// `running`, unless one runs already. Called by the sync worker, which
/// runs while the user's login is known.
pub async fn resume_pending(user: &str) {
    let Some(env) = env() else { return };
    if RUNNING.contains_key(user) {
        return;
    }
    match db::pool::with_user_db(&env.svc.db, user, |c| Ok::<_, String>(jobs::running_of_kind(c, KIND)?)).await {
        Ok(Some(id)) => {
            tracing::info!(job = %id, "Resuming a mail import");
            spawn(env.clone(), user, &id);
        }
        Ok(None) => {}
        Err(e) => tracing::debug!(error = %e, "Could not look for mail imports to resume"),
    }
}

async fn dbq<T: Send + 'static>(env: &Env, user: &str, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    db::pool::with_user_db(&env.svc.db, user, f).await
}

/// One run of a job: until it is done, stopped or cannot go on.
pub async fn run_once(env: &Env, user: &str, job_id: &str, stop: &AtomicBool) -> Outcome {
    let out = run(env, user, job_id, stop).await;
    let id = job_id.to_string();
    let ended = match &out {
        Outcome::Done => Some((jobs::state::DONE, None)),
        Outcome::Stopped => {
            // Stopped by the user: cancelled (resumable); gone: nothing to note.
            Some((jobs::state::CANCELLED, None))
        }
        Outcome::Failed(why) => Some((jobs::state::FAILED, Some(why.clone()))),
        Outcome::NeedsLogin => None,
    };
    if let Some((state, error)) = ended {
        let _ = dbq(env, user, move |c| match jobs::get_job(c, &id)? {
            Some(j) if j.job.state == jobs::state::RUNNING => jobs::set_state(c, &id, state, error.as_deref()),
            _ => Ok(()),
        })
        .await;
    }
    if out == Outcome::Done {
        // A finished import's upload is not needed any more (a dry run's is: the import follows).
        let id = job_id.to_string();
        if let Ok(Some(row)) = dbq(env, user, move |c| jobs::get_job(c, &id)).await
            && let Ok(plan) = serde_json::from_str::<Plan>(&row.plan)
            && !plan.dry_run
            && let (SourceRef::Upload { id }, Some(dir)) = (&plan.source, env.dir(user))
        {
            uploads::remove(&dir, id).await;
        }
    }
    out
}

/// What one run keeps.
struct Run<'a> {
    env: &'a Env,
    user: &'a str,
    job_id: String,
    plan: Plan,
    creds: Option<ImapCredentials>,
    stop: &'a AtomicBool,
    keywords: Keywords,
    /// Gmail's targets here, once a labelled message needs them.
    gmail: Option<(Targets, bool)>,
    /// Folders here made or checked this run → they take new keywords.
    ready: HashMap<String, bool>,
    own: HashSet<String>,
    /// Message-IDs stored this run.
    seen: HashSet<String>,
    /// Folder (unit) names by index, for progress.
    current: Option<u32>,
    /// Messages still to look for before storing them (a restart: see `Plan::check_first`).
    check_left: usize,
}

async fn run(env: &Env, user: &str, job_id: &str, stop: &AtomicBool) -> Outcome {
    let id = job_id.to_string();
    let row = match dbq(env, user, move |c| jobs::get_job(c, &id)).await {
        Ok(Some(r)) => r,
        Ok(None) => return Outcome::Stopped,
        Err(e) => return Outcome::Failed(e),
    };
    if row.job.state != jobs::state::RUNNING || row.job.cancel_requested {
        return Outcome::Stopped;
    }
    let plan: Plan = match serde_json::from_str(&row.plan) {
        Ok(p) => p,
        Err(e) => return Outcome::Failed(format!("Unreadable job plan: {e}")),
    };
    let creds = env.svc.local_login(user);
    if creds.is_none() && !plan.dry_run {
        let id = job_id.to_string();
        let _ = dbq(env, user, move |c| jobs::set_state(c, &id, jobs::state::RUNNING, Some(WAITING_FOR_LOGIN))).await;
        return Outcome::NeedsLogin;
    }
    if row.job.error.is_some() {
        let id = job_id.to_string();
        let _ = dbq(env, user, move |c| jobs::set_state(c, &id, jobs::state::RUNNING, None)).await;
    }
    let Some(path) = env.path(user, &plan.source) else { return Outcome::Failed("Not a user".into()) };
    let check_left = if plan.check_first { BATCH } else { 0 };
    let mut r = Run {
        env,
        user,
        job_id: job_id.to_string(),
        plan,
        creds,
        stop,
        keywords: Keywords::default(),
        gmail: None,
        ready: HashMap::new(),
        own: HashSet::new(),
        seen: HashSet::new(),
        current: None,
        check_left,
    };
    match r.go(path).await {
        Ok(o) => o,
        Err(e) => {
            let _ = r.save().await;
            e
        }
    }
}

/// A short reason for the failures list (no message content).
fn short(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(FAILURE_TEXT).collect::<String>().trim().to_string()
}

/// A message's Message-ID as Rave's cache keeps it (with angle brackets).
fn message_id(h: &craft_mime::Headers) -> Option<String> {
    let v = h.get("Message-ID")?.trim();
    let v = v.split_whitespace().next()?;
    if v.len() < 3 || v.len() > 998 {
        return None;
    }
    Some(if v.starts_with('<') { v.to_string() } else { format!("<{v}>") })
}

/// What the duplicate checks need of a message.
fn meta_of(item: &Item, h: &craft_mime::Headers) -> RemoteMeta {
    RemoteMeta {
        uid: 0,
        size: item.size.min(u64::from(u32::MAX)) as u32,
        internal_date: item.date,
        flags: Vec::new(),
        message_id: message_id(h),
        date: h.get("Date").unwrap_or("").to_string(),
        from: craft_mime::decode_words(h.get("From").unwrap_or("")),
        subject: String::new(),
    }
}

/// Where one message goes and with which tags, or why not.
enum Route {
    Store { folder: String, flags: Vec<String>, tags: Vec<String>, sent: bool },
    Skip(Skip),
    /// Its folder is not imported (not chosen).
    LeftOut,
}

impl<'a> Run<'a> {
    async fn save(&self) -> Result<(), String> {
        let (id, json) = (self.job_id.clone(), serde_json::to_string(&self.plan).map_err(|e| e.to_string())?);
        dbq(self.env, self.user, move |c| jobs::save_plan(c, &id, &json)).await
    }

    fn fail(e: impl std::fmt::Display) -> Outcome {
        Outcome::Failed(e.to_string())
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    async fn go(&mut self, path: PathBuf) -> Result<Outcome, Outcome> {
        let max = self.env.svc.max_message_bytes as usize;
        let (format, name) = (self.plan.format, self.plan.name.clone());
        let p = path.clone();
        let mut src = tokio::task::spawn_blocking(move || open_source(&p, format, &name, max)).await.map_err(Self::fail)?.map_err(Self::fail)?;
        let units = src.units().to_vec();
        if units.len() != self.plan.folders.len() || units.iter().zip(&self.plan.folders).any(|(u, f)| u.name != f.name) {
            return Err(Outcome::Failed("The file changed since the import was started; start it again".into()));
        }
        if let Some(creds) = &self.creds {
            let mut own: HashSet<String> = [creds.email.to_lowercase()].into_iter().collect();
            if let Ok(ids) = dbq(self.env, self.user, |c| db::identities::list_identities(c).map_err(String::from)).await {
                own.extend(ids.into_iter().map(|i| i.email.to_lowercase()));
            }
            own.retain(|a| a.contains('@'));
            self.own = own;
            let now = super::now();
            let _ = dbq(self.env, self.user, move |c| db::fetch_import::prune_quiet(c, now - super::import::QUIET_KEEP).map_err(String::from)).await;
        }
        let wanted: Vec<bool> = self.plan.folders.iter().map(|f| f.chosen).collect();
        // The reader takes its messages' bytes from `budget` before handing
        // them on; they go back once the batch holding them is settled.
        let budget = Arc::new(tokio::sync::Semaphore::new(IN_FLIGHT_BYTES));
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(Item, tokio::sync::OwnedSemaphorePermit)>(BATCH);
        let (from, dry) = (self.plan.pos, self.plan.dry_run);
        let (rt, b) = (tokio::runtime::Handle::current(), Arc::clone(&budget));
        let reader = tokio::task::spawn_blocking(move || {
            let mut emit = |item: Item| {
                let n = item.raw.len().clamp(1, IN_FLIGHT_BYTES) as u32;
                let Ok(permit) = rt.block_on(Arc::clone(&b).acquire_many_owned(n)) else { return false };
                tx.blocking_send((item, permit)).is_ok()
            };
            src.read(from, dry, &wanted, &mut emit)
        });
        let mut ended = false;
        loop {
            let mut batch: Vec<Item> = Vec::with_capacity(BATCH);
            let mut held = Vec::with_capacity(BATCH);
            match rx.recv().await {
                Some((i, p)) => {
                    batch.push(i);
                    held.push(p);
                }
                None => ended = true,
            }
            while batch.len() < BATCH {
                match rx.try_recv() {
                    Ok((i, p)) => {
                        batch.push(i);
                        held.push(p);
                    }
                    Err(_) => break,
                }
            }
            if !batch.is_empty() {
                let settled = self.batch(batch).await;
                drop(held);
                if let Some(o) = settled.inspect_err(|_| budget.close())? {
                    budget.close();
                    drop(rx);
                    let _ = reader.await;
                    self.save().await.map_err(Self::fail)?;
                    return Ok(o);
                }
            }
            if ended {
                break;
            }
        }
        match reader.await.map_err(Self::fail)? {
            Ok(()) => {}
            Err(e) => {
                self.save().await.map_err(Self::fail)?;
                return Err(Self::fail(e));
            }
        }
        // Past the last folder.
        self.plan.pos = Position { unit: self.plan.folders.len() as u32, offset: 0 };
        self.plan.bytes_done = self.plan.bytes_total;
        self.plan.check_first = false;
        self.save().await.map_err(Self::fail)?;
        let (id, c) = (self.job_id.clone(), self.plan.counts.clone());
        tracing::info!(job = %id, imported = c.imported, already_here = c.already_here, failed = c.failed, dry_run = self.plan.dry_run, "Mail import: done");
        Ok(Outcome::Done)
    }

    /// The flags a message is stored with: its own, and its keywords where
    /// the folder takes them.
    fn flags(item: &Item) -> Vec<String> {
        item.marks.flags.iter().map(|f| f.to_string()).collect()
    }

    /// Where a message goes (or why not).
    async fn route(&mut self, item: &Item) -> Result<Route, Outcome> {
        if let Some(s) = item.skip() {
            return Ok(Route::Skip(s));
        }
        let unit = item.at.unit as usize;
        let Some(folder) = self.plan.folders.get(unit).cloned() else { return Ok(Route::LeftOut) };
        if !folder.chosen {
            return Ok(Route::LeftOut);
        }
        if let Some(labels) = &item.marks.gmail {
            let map = gmail::map_message(labels, &Self::flags(item), &item.marks.categories);
            if map.place == Place::Skip {
                return Ok(Route::Skip(Skip::Draft));
            }
            if self.gmail.is_none() {
                self.gmail = Some(match &self.creds {
                    Some(c) if !self.plan.dry_run => store::gmail_targets(&self.env.svc, c, 0, None).await,
                    _ => (Targets { inbox: "INBOX".into(), sent: "Sent".into(), archive: "Archive".into() }, true),
                });
            }
            let (targets, _) = self.gmail.clone().unwrap_or_default();
            let mut tags = map.tags.clone();
            tags.extend(item.tags.iter().cloned());
            let mut flags: Vec<String> = map.flags.iter().map(|f| f.to_string()).collect();
            flags.extend(item.marks.keywords.iter().cloned());
            return Ok(Route::Store { folder: targets.of(map.place).to_string(), flags, tags, sent: map.place == Place::Sent });
        }
        let Some(target) = folder.target_raw.clone() else { return Ok(Route::Skip(Skip::Draft)) };
        let mut flags = Self::flags(item);
        flags.extend(item.marks.keywords.iter().cloned());
        Ok(Route::Store { folder: target, flags, tags: item.tags.clone(), sent: folder.role == "sent" })
    }

    /// The folder here ready for mail (made when missing): whether it takes new keywords.
    async fn ready(&mut self, folder: &str) -> Result<bool, Outcome> {
        if let Some(ok) = self.ready.get(folder) {
            return Ok(*ok);
        }
        let Some(creds) = self.creds.clone() else { return Ok(false) };
        let local = &self.env.svc.local_imap;
        let permanent = match local.permanent_flags(&creds, folder).await {
            Ok(p) => p,
            Err(_) => {
                let _ = local.create_folder(&creds, folder).await;
                local
                    .permanent_flags(&creds, folder)
                    .await
                    .map_err(|e| Outcome::Failed(format!("The folder {} cannot be made here ({e})", crate::imap_utf7::decode(folder))))?
            }
        };
        let ok = permanent.iter().any(|p| p == "\\*");
        self.ready.insert(folder.to_string(), ok);
        Ok(ok)
    }

    /// Settle a batch of messages; `Some` ends the run.
    async fn batch(&mut self, items: Vec<Item>) -> Result<Option<Outcome>, Outcome> {
        let headers: Vec<craft_mime::Headers> = items.iter().map(|i| if i.raw.is_empty() { craft_mime::Headers::default() } else { mbox::headers(&i.raw) }).collect();
        // The duplicate checks, for the messages that would be stored.
        let mids: Vec<String> = if self.plan.dry_run {
            Vec::new()
        } else {
            items.iter().zip(&headers).filter(|(i, _)| i.skip().is_none() && i.unreadable.is_none() && !i.too_large).filter_map(|(_, h)| message_id(h)).collect()
        };
        let (delivered, tombs) = {
            let m = mids.clone();
            dbq(self.env, self.user, move |c| Ok((db::fetch_import::delivered_ids(c, 0, &m)?, db::fetch_accounts::tombstones(c, &m)?))).await.map_err(Self::fail)?
        };
        let ask: Vec<String> = mids.iter().filter(|m| !delivered.contains(*m) && !self.seen.contains(*m)).cloned().collect();
        let mut searches = 0usize;
        let copies = local_copies(&self.env.svc, self.user, self.creds.as_ref(), &ask, &mut searches).await.map_err(|e| Self::fail(e.to_string()))?;

        let (mut processed, mut failures) = (0u32, Vec::new());
        for (item, h) in items.into_iter().zip(headers) {
            if self.stopped() {
                self.progress(processed, failures).await?;
                return Ok(Some(Outcome::Stopped));
            }
            let unit_name = self.plan.folders.get(item.at.unit as usize).map(|f| f.name.clone()).unwrap_or_default();
            self.current = Some(item.at.unit);
            let next = item.next;
            match self.one(item, &h, &delivered, &tombs, &copies).await {
                Ok(Some(why)) => failures.push(JobFailure { folder: unit_name, uid: None, error: short(&why) }),
                Ok(None) => {}
                Err(o) => {
                    self.progress(processed, failures).await?;
                    return Ok(Some(o));
                }
            }
            processed += 1;
            self.plan.pos = next;
            self.check_left = self.check_left.saturating_sub(1);
            if self.plan.format != Format::Pst {
                // Where reading stands in the chosen folders' bytes.
                let before: u64 = self.plan.folders.iter().take(next.unit as usize).filter(|f| f.chosen).map(|f| f.bytes).sum();
                self.plan.bytes_done = before.saturating_add(next.offset).min(self.plan.bytes_total);
            }
        }
        // All of the batch is behind the saved position.
        self.plan.check_first = false;
        self.save().await.map_err(Self::fail)?;
        self.progress(processed, failures).await?;
        let id = self.job_id.clone();
        if dbq(self.env, self.user, move |c| jobs::cancel_requested(c, &id)).await.unwrap_or(true) {
            return Ok(Some(Outcome::Stopped));
        }
        Ok(None)
    }

    async fn progress(&self, processed: u32, failures: Vec<JobFailure>) -> Result<(), Outcome> {
        let id = self.job_id.clone();
        let current = self.current.and_then(|u| self.plan.folders.get(u as usize)).map(|f| f.name.clone());
        // Failures are counted in the plan; the job's own count follows the list.
        dbq(self.env, self.user, move |c| jobs::add_progress(c, &id, processed.saturating_sub(failures.len() as u32), 0, current.as_deref(), &failures))
            .await
            .map_err(Self::fail)
    }

    /// One message: count why it is skipped, or store it. `Ok(Some(why))`:
    /// it failed (the import goes on).
    async fn one(
        &mut self,
        item: Item,
        h: &craft_mime::Headers,
        delivered: &HashSet<String>,
        tombs: &HashMap<String, Vec<(db::fetch_accounts::LocalCopy, bool)>>,
        copies: &HashMap<String, Vec<db::fetch_accounts::LocalCopy>>,
    ) -> Result<Option<String>, Outcome> {
        if let Some(why) = &item.unreadable {
            self.plan.counts.failed += 1;
            return Ok(Some(why.clone()));
        }
        let route = self.route(&item).await?;
        let (folder, flags, tags, sent) = match route {
            Route::Skip(s) => {
                self.plan.counts.skip(s);
                return Ok(None);
            }
            Route::LeftOut => return Ok(None),
            Route::Store { folder, flags, tags, sent } => (folder, flags, tags, sent),
        };
        if item.too_large {
            self.plan.counts.too_large += 1;
            return Ok(None);
        }
        if self.plan.dry_run {
            self.plan.counts.imported += 1;
            return Ok(None);
        }
        let meta = meta_of(&item, h);
        if let Some(m) = &meta.message_id {
            let no_one = HashSet::new();
            if tombs.get(m).is_some_and(|t| t.iter().any(|(c, deliberate)| *deliberate && same_message(&meta, std::slice::from_ref(c), &no_one, false))) {
                self.plan.counts.deleted_here += 1;
                return Ok(None);
            }
            if delivered.contains(m) || self.seen.contains(m) || copies.get(m).is_some_and(|c| same_message(&meta, c, &self.own, sent)) {
                self.plan.counts.already_here += 1;
                return Ok(None);
            }
        }
        self.store(item, meta, folder, flags, tags).await
    }

    async fn store(&mut self, item: Item, meta: RemoteMeta, folder: String, mut flags: Vec<String>, tags: Vec<String>) -> Result<Option<String>, Outcome> {
        let creds = self.creds.clone().ok_or(Outcome::NeedsLogin)?;
        let svc = Arc::clone(&self.env.svc);
        let key = format!("file:{}:{}:{}", self.job_id, item.at.unit, item.at.offset);
        let import_id = svc.import_id(self.user, 0, &key);
        let find = Find::Header(IMPORT_ID_HEADER, &import_id);
        let tags_ok = self.ready(&folder).await?;
        let now = super::now();
        if self.check_left > 0 {
            // Stored by the run a restart cut short, after its position was saved?
            if let Some(uid) = store::find_here(&svc, &creds, &folder, find).await {
                store::quiet(&svc, self.user, &folder, Some(uid), None, now).await.map_err(|e| Self::fail(e.to_string()))?;
                self.plan.counts.imported += 1;
                return Ok(None);
            }
        }
        if tags_ok {
            for t in &tags {
                flags.push(self.keywords.of(&svc, self.user, t).await.map_err(|e| Self::fail(e.to_string()))?);
            }
        } else {
            flags.retain(|f| f.starts_with('\\'));
        }
        let mut seen_kw = HashSet::new();
        flags.retain(|f| seen_kw.insert(f.to_lowercase()));
        // Quiet before it arrives: the sync may see it before the APPEND returns.
        store::quiet(&svc, self.user, &folder, None, meta.message_id.as_deref(), now).await.map_err(|e| Self::fail(e.to_string()))?;
        let mut message = format!("{IMPORT_ID_HEADER}: {import_id}\r\n").into_bytes();
        message.extend_from_slice(&item.raw);
        drop(item.raw);
        let date = item.date.as_ref().map(super::deliver::imap_internal_date);
        // From here a restart may find it (and the rest of the batch) stored
        // after the saved position: saved once per batch, not per message.
        if !self.plan.check_first {
            self.plan.check_first = true;
            self.save().await.map_err(Self::fail)?;
        }
        match store::append(&svc, self.user, &creds, store::ToStore { folder: &folder, message: &message, flags: &flags, date: date.as_deref(), find }, 0).await {
            Ok(store::Appended::Here(uid)) => {
                if let Some(uid) = uid {
                    store::quiet(&svc, self.user, &folder, Some(uid), None, now).await.map_err(|e| Self::fail(e.to_string()))?;
                }
                if let Some(m) = meta.message_id
                    && self.seen.len() < MAX_SEEN
                {
                    self.seen.insert(m);
                }
                self.plan.counts.imported += 1;
                Ok(None)
            }
            Ok(store::Appended::Refused(why)) => {
                self.plan.counts.failed += 1;
                Ok(Some(format!("refused here ({})", short(&why))))
            }
            Err(store::AppendFail::Auth) => Err(Outcome::NeedsLogin),
            Err(fail) => Err(Outcome::Failed(fail.into_error().to_string())),
        }
    }
}

// ---------------------------------------------------------------------------
// The job as the browser sees it
// ---------------------------------------------------------------------------

/// Where the file came from, as shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportSource"))]
pub struct SourceView {
    /// `upload`, `files` or `server`.
    pub kind: String,
    pub name: String,
}

/// A mail import with its progress.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportJob"))]
pub struct JobView {
    pub id: String,
    /// `running` | `done` | `failed` | `cancelled` (stopped; Resume goes on).
    pub state: String,
    pub source: SourceView,
    pub format: Format,
    /// Counting only: nothing is stored.
    pub dry_run: bool,
    pub folders: Vec<Folder>,
    pub prefix: Option<String>,
    pub counts: Counts,
    /// Messages looked at so far.
    pub processed: u32,
    /// Messages in the chosen folders, where the file says (pst); else 0.
    pub total: u32,
    /// mbox: bytes of the chosen folders and how far reading got.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes_total: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes_done: u64,
    /// The folder of the file being read.
    pub current: Option<String>,
    /// Why it stopped (`failed`), or that it waits for the user's login.
    pub error: Option<String>,
    /// The latest failures (folder in the file and why; never message content).
    pub failures: Vec<JobFailure>,
    pub cancel_requested: bool,
    pub created_at: String,
    pub finished_at: Option<String>,
}

pub fn view(row: &jobs::JobRow) -> Option<JobView> {
    let plan: Plan = serde_json::from_str(&row.plan).ok()?;
    let j = &row.job;
    let (kind, _) = match &plan.source {
        SourceRef::Upload { id } => ("upload", id.clone()),
        SourceRef::Files { file_id, .. } => ("files", file_id.to_string()),
        SourceRef::Server { name } => ("server", name.clone()),
    };
    Some(JobView {
        id: j.id.clone(),
        state: j.state.clone(),
        source: SourceView { kind: kind.into(), name: plan.name.clone() },
        format: plan.format,
        dry_run: plan.dry_run,
        prefix: plan.prefix.clone(),
        processed: j.done + j.failed,
        total: j.total,
        bytes_total: plan.bytes_total,
        bytes_done: plan.bytes_done,
        current: j.current.clone().filter(|c| !c.is_empty()),
        error: j.error.clone(),
        failures: j.failures.clone(),
        cancel_requested: j.cancel_requested,
        created_at: j.created_at.clone(),
        finished_at: j.finished_at.clone(),
        counts: plan.counts,
        folders: plan.folders,
    })
}

/// The user's mail imports, newest first.
pub fn views(conn: &rusqlite::Connection) -> Result<Vec<JobView>, String> {
    Ok(jobs::list_of_kind(conn, KIND)?.iter().filter_map(view).collect())
}

/// A new job row for `plan` (state running). `total`: messages, where known.
pub fn create(conn: &rusqlite::Connection, plan: &Plan) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let total: u32 = plan.folders.iter().filter(|f| f.chosen).filter_map(|f| f.messages).sum();
    let mut plan = plan.clone();
    if plan.format != Format::Pst {
        plan.bytes_total = plan.folders.iter().filter(|f| f.chosen).map(|f| f.bytes).sum();
    }
    let json = serde_json::to_string(&plan).map_err(|e| e.to_string())?;
    jobs::insert_job(conn, &id, KIND, &plan.name, &json, total)?;
    Ok(id)
}

/// The uploads the user's imports still use: a running import's, and one
/// whose import is not done (failed, stopped) or was a dry run, while that
/// import was active in the last [`uploads::KEEP_PINNED`].
pub fn uploads_in_use(conn: &rusqlite::Connection) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT plan, state, state = 'running' OR updated_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?2) FROM tag_jobs WHERE kind = ?1",
        )
        .map_err(|e| e.to_string())?;
    let since = format!("-{} seconds", uploads::KEEP_PINNED);
    let rows = stmt
        .query_map(rusqlite::params![KIND, since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))
        .map_err(|e| e.to_string())?;
    let mut out = HashSet::new();
    for row in rows {
        let (plan, state, recent) = row.map_err(|e| e.to_string())?;
        if let Ok(plan) = serde_json::from_str::<Plan>(&plan)
            && let SourceRef::Upload { id } = plan.source
            && recent
            && (state != jobs::state::DONE || plan.dry_run)
        {
            out.insert(id);
        }
    }
    Ok(out)
}

/// Last time [`sweep_all`] ran (unix seconds).
static SWEPT_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// How often [`sweep_all`] runs at most.
const SWEEP_EVERY: i64 = 3600;

/// Sweep every user's uploads ([`uploads::sweep`]), so one left behind goes
/// though its owner never opens Import again. Called from the fetch
/// supervisor's tick; does its work at most every [`SWEEP_EVERY`].
pub async fn sweep_all() {
    let Some(env) = env() else { return };
    let now = super::now();
    let last = SWEPT_AT.load(Ordering::Relaxed);
    if now - last < SWEEP_EVERY || SWEPT_AT.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let removed = sweep_users(env, now).await;
    if removed > 0 {
        tracing::info!(removed, "Mail import: removed uploads no import needs");
    }
}

/// [`uploads::sweep`] for every user with uploads; how many went.
async fn sweep_users(env: &Env, now: i64) -> usize {
    let mut removed = 0;
    for user in db::pool::users_with_db(&env.data_dir.to_string_lossy()) {
        let Some(dir) = env.dir(&user) else { continue };
        if env.svc.db.gate().is_closed(&user) || !tokio::fs::try_exists(dir.join("uploads")).await.unwrap_or(false) {
            continue;
        }
        // Without the user's imports nothing is known to be unused: left alone.
        match dbq(env, &user, uploads_in_use).await {
            Ok(used) => removed += uploads::sweep(&dir, &used, now).await,
            Err(e) => tracing::debug!(error = %e, "Mail import: could not read the imports to sweep uploads"),
        }
    }
    removed
}

/// Bytes the import will store at most: the chosen folders' sizes (mbox),
/// or the file's size (pst, whose messages written as MIME come close).
pub fn bytes_needed(plan: &Plan, file_size: u64) -> u64 {
    match plan.format {
        Format::Pst => file_size,
        _ => plan.folders.iter().filter(|f| f.chosen).map(|f| f.bytes).sum(),
    }
}

/// Free space in the mailbox here, when it has a quota.
pub async fn room(svc: &FetchService, user: &str) -> Option<u64> {
    super::import::local_free(svc, user).await
}

/// Errors of this feature for the routes.
pub fn source_error(e: &SourceError) -> FetchError {
    match e {
        SourceError::Gone => FetchError::new(codes::GONE, "The file to import is gone; upload or pick it again"),
        SourceError::Bad(why) => FetchError::new(codes::UNREADABLE, why),
        SourceError::Io(why) => FetchError::new(codes::UNREADABLE, "The file could not be read").with_detail(why.clone()),
    }
}

/// Error codes of the mail import (`errors.server` in the frontend once the UI comes).
pub mod codes {
    /// The file is not there (any more).
    pub const GONE: &str = "MAIL_IMPORT_GONE";
    /// Not an mbox, zip or pst file, or a damaged or hostile one.
    pub const UNREADABLE: &str = "MAIL_IMPORT_UNREADABLE";
    /// The mail does not fit in the mailbox here (`detail`: bytes needed and free).
    pub const NO_ROOM: &str = "MAIL_IMPORT_NO_ROOM";
    /// Another mail import is running (one at a time).
    pub const BUSY: &str = "MAIL_IMPORT_BUSY";
    /// The upload does not go on from where it stands, or it is too large.
    pub const UPLOAD: &str = "MAIL_IMPORT_UPLOAD";
}
