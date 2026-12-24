//! The filter action *Save attachments to Files* (`save_files`): a matching
//! message's attachments become files in a chosen folder of My files, so
//! invoices and receipts mailed in land where OCR and search are, as *Save
//! to Files* would put them (a link back to the message, its tags).
//!
//! - **Options** ([`SaveFilesOptions`], the action's value as JSON): the
//!   folder (none: *Saved from mail* at the top, made when missing; `0`: the
//!   top of My files), an optional tag, and which attachments
//!   ([`AttachmentKinds`]). Pictures shown in the message's text (inline,
//!   with a Content-ID) and pictures under [`SMALL_IMAGE_BYTES`] (signature
//!   logos, social icons, tracking pixels) are never saved, nor crypto
//!   signatures (`smime.p7s`, `signature.asc`).
//! - **Rave runs it**, whether or not the rules are handed to the mail
//!   server's Sieve (which cannot save files): new mail in the inbox
//!   (`realtime::idle::process_new_messages`, before the rule's other
//!   actions, so a move does not take the message first), and, when Rave
//!   pushes its rules to ManageSieve, new mail that the server's Sieve filed
//!   into another folder ([`folder_arrivals`], from the sync that stores it).
//!   *Apply to inbox* runs it too. With a server-side Sieve script
//!   (`SIEVE_SCRIPT`) the action is a comment in the rule's block
//!   (`crate::sieve::script::SAVE_FILES_MARK`) and the server runs the rest:
//!   Rave matches the script's rules ([`crate::sieve::script_rules`]) against
//!   new mail left in the inbox ([`script_inbox_arrivals`]) and mail the
//!   server filed into another folder ([`folder_arrivals`]), in order with
//!   their stops, as for pushed rules.
//! - **Once**: each file saved records its rule (`created_by`
//!   `filter:<key>`, [`save_key`]) on its version. An attachment whose bytes this rule
//!   saved before (the file still in Files or its trash) is not saved again:
//!   not by the other hook, a sync of the folder again, a restart, or the
//!   same invoice sent again. No table of its own (no migration).
//! - **Not twice in Files**: an attachment whose exact bytes are the current
//!   version of a live file (saved by hand, uploaded, or by another rule) is
//!   skipped too and counted as a duplicate (`Outcome::duplicates`), as
//!   every intake does (`fdb::live_with_content`). One in the trash only
//!   does not count: deleting the file asks for it again.
//! - **Files' own rules**: the user's quota and upload limit (a full quota
//!   skips the rest and logs it; the mail is not held up), an upload slot,
//!   the text inside read for search and OCR as any new file.

use std::sync::{Arc, OnceLock};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::AppConfig;
use crate::db;
use crate::db::filters::FilterRule;
use crate::files::db::{self as fdb, FilesError, NewContent, OnExisting};
use crate::files::ingest::{Ingest, IngestError};
use crate::files::store::{StageError, Store};
use crate::files::{kinds, names};
use crate::imap::client::{ImapClient, ImapCredentials};
use crate::realtime::events::{EventBus, MailEvent};

/// The action's type (in the rave-sieve crate, whose Sieve code leaves it to Rave).
pub use rave_sieve::rules::SAVE_FILES_ACTION as ACTION;

/// Pictures smaller than this are not saved: signature logos, social icons
/// and tracking pixels. A photographed or scanned receipt is far larger.
pub const SMALL_IMAGE_BYTES: usize = 20 * 1024;

/// New mail in another folder counts this long after it arrived (a server
/// sync that finds old mail as new, after a UIDVALIDITY change, is not).
pub const ARRIVED_WITHIN_SECS: i64 = 7 * 24 * 3600;

/// Which attachments the action saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKinds {
    /// PDFs only (the default: invoices, receipts).
    #[default]
    Pdf,
    /// PDFs and pictures (photographed receipts).
    PdfImages,
    /// Every attachment.
    All,
}

/// The action's options, as JSON in its `action_value`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SaveFilesOptions {
    /// The folder: absent, *Saved from mail* at the top (made when missing);
    /// `0`, the top of My files. A folder gone or in the trash by the time
    /// mail comes is *Saved from mail* too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<i64>,
    /// A tag (id) the files get, besides the message's own tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_id: Option<String>,
    #[serde(default)]
    pub kinds: AttachmentKinds,
}

impl SaveFilesOptions {
    /// The options of an action's value (absent or empty: the defaults).
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => Ok(Self::default()),
            Some(v) => {
                let o: Self = serde_json::from_str(v).map_err(|e| format!("save_files: the options are not valid: {e}"))?;
                if o.folder_id.is_some_and(|f| f < 0) {
                    return Err("save_files: not a folder".into());
                }
                Ok(o)
            }
        }
    }
}

/// Whether a rule saves attachments to Files.
pub fn saves(rule: &FilterRule) -> bool {
    rule.actions.iter().any(|a| a.action_type == ACTION)
}

fn is_crypto_signature(content_type: &str, name: &str) -> bool {
    let ct = content_type.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    matches!(ct.as_str(), "application/pkcs7-signature" | "application/x-pkcs7-signature" | "application/pgp-signature")
        || n.ends_with(".p7s")
        || n == "signature.asc"
}

/// Whether a part may be one to save, by what the server says of it before
/// it is fetched (its type and name). Unknown types are fetched and looked at.
fn may_want(kinds: AttachmentKinds, content_type: &str, filename: Option<&str>) -> bool {
    let name = filename.unwrap_or("");
    if is_crypto_signature(content_type, name) {
        return false;
    }
    let ct = content_type.to_ascii_lowercase();
    match kinds {
        AttachmentKinds::All => true,
        _ if ct == "application/octet-stream" || ct.is_empty() => true,
        AttachmentKinds::Pdf => kinds::kind_of(name, &ct) == "pdf",
        AttachmentKinds::PdfImages => matches!(kinds::kind_of(name, &ct), "pdf" | "images"),
    }
}

/// Whether a fetched attachment is saved: of the kinds asked for, not a
/// picture shown in the text (inline, with a Content-ID) nor a small one
/// ([`SMALL_IMAGE_BYTES`]), not a crypto signature.
pub fn keep(kinds: AttachmentKinds, content_type: &str, name: &str, inline: bool, size: usize) -> bool {
    if is_crypto_signature(content_type, name) || size == 0 {
        return false;
    }
    let kind = kinds::kind_of(name, content_type);
    if kind == "images" && (inline || size < SMALL_IMAGE_BYTES) {
        return false;
    }
    match kinds {
        AttachmentKinds::Pdf => kind == "pdf",
        AttachmentKinds::PdfImages => matches!(kind, "pdf" | "images"),
        AttachmentKinds::All => true,
    }
}

/// What one run of the action did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Files made.
    pub saved: usize,
    /// Attachments this rule had saved before.
    pub already: usize,
    /// Attachments whose bytes are a live file in Files already (saved
    /// another way): skipped.
    pub duplicates: usize,
    /// The quota was full: the rest was not saved.
    pub quota_full: bool,
}

/// Whose mail a save is for: the user, their IMAP login and the client.
#[derive(Clone, Copy)]
pub struct Mailbox<'a> {
    pub imap: &'a dyn ImapClient,
    pub creds: &'a ImapCredentials,
    pub user: &'a str,
}

/// Saves attachments for filter rules without a signed-in request: the
/// app's services a save needs.
pub struct FilterSaver {
    pub config: Arc<AppConfig>,
    pub pools: Arc<db::pool::DbPoolManager>,
    pub server_db: Arc<db::server::ServerDb>,
    pub events: Arc<EventBus>,
}

static GLOBAL: OnceLock<Arc<FilterSaver>> = OnceLock::new();

/// Set up the saver (with Files on).
pub fn init(saver: FilterSaver) {
    if saver.config.files_enabled {
        let _ = GLOBAL.set(Arc::new(saver));
    }
}

/// The saver, when Files is on.
pub fn global() -> Option<&'static Arc<FilterSaver>> {
    GLOBAL.get()
}

/// What a rule's files are recorded under (`created_by`, see the module
/// notes): its id for Rave's own rules. A rule of a server-side script is
/// known by its place there (`s<n>`), which another rule added above it
/// changes; it is known instead by what it matches and how it saves (a hash),
/// so moving or renaming it, or changing its other actions, does not save
/// the same attachments again.
pub fn save_key(rule: &FilterRule) -> String {
    if rule.version.is_none() {
        return rule.id.clone();
    }
    let mut h = Sha256::new();
    h.update(rule.match_mode.as_bytes());
    for c in &rule.conditions {
        for part in [&c.field, &c.op, &c.value] {
            h.update([0]);
            h.update(part.as_bytes());
        }
    }
    for a in rule.actions.iter().filter(|a| a.action_type == ACTION) {
        h.update([1]);
        h.update(a.action_value.as_deref().unwrap_or("").trim().as_bytes());
    }
    let hex: String = h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("sieve-{hex}")
}

/// The `created_by` of what rule `rule_id` ([`save_key`]) saved.
pub fn created_by(rule_id: &str) -> String {
    format!("filter:{rule_id}")
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the rule saved these bytes before (the file in Files or its trash).
fn saved_before(c: &Connection, sha: &str, by: &str) -> rusqlite::Result<bool> {
    c.query_row("SELECT EXISTS (SELECT 1 FROM file_versions WHERE sha256 = ?1 AND created_by = ?2)", [sha, by], |r| r.get(0))
}

/// Why an attachment is not saved again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// This rule saved it before.
    Already,
    /// A live file has the same bytes.
    Duplicate,
}

fn skip_reason(c: &Connection, sha: &str, by: &str) -> fdb::R<Option<Skip>> {
    if saved_before(c, sha, by)? {
        return Ok(Some(Skip::Already));
    }
    Ok(fdb::live_with_content(c, sha)?.map(|_| Skip::Duplicate))
}

/// One attachment to save.
struct Part {
    index: usize,
    name: String,
    mime: String,
    sha: String,
    data: Vec<u8>,
}

impl FilterSaver {
    /// Run every *Save attachments to Files* action of `rule` on message
    /// `uid` of `folder`. Errors are logged.
    pub async fn run_rule(&self, mb: Mailbox<'_>, folder: &str, uid: u32, rule: &FilterRule) -> Outcome {
        let mut total = Outcome::default();
        let key = save_key(rule);
        for action in rule.actions.iter().filter(|a| a.action_type == ACTION) {
            let opts = match SaveFilesOptions::parse(action.action_value.as_deref()) {
                Ok(o) => o,
                Err(e) => {
                    tracing::warn!(rule = %rule.id, error = %e, "filter save_files: options not valid; skipped");
                    continue;
                }
            };
            let o = self.save(mb, folder, uid, &key, &opts).await;
            total.saved += o.saved;
            total.already += o.already;
            total.duplicates += o.duplicates;
            total.quota_full |= o.quota_full;
        }
        total
    }

    /// Save the attachments of message `uid` in `folder` that `opts` asks
    /// for, once per rule (see the module notes).
    pub async fn save(&self, mb: Mailbox<'_>, folder: &str, uid: u32, rule_id: &str, opts: &SaveFilesOptions) -> Outcome {
        let Mailbox { imap, creds, user } = mb;
        let mut out = Outcome::default();
        if !self.config.files_enabled || self.pools.gate().is_deleted(user) {
            return out;
        }
        let Some(store) = Store::of(&self.config, user) else { return out };
        if crate::files::check_placement(&self.config, &self.pools, user).await.is_err() {
            tracing::warn!(user, "filter save_files: the user's files are not where FILES_DIR says; skipped");
            return out;
        }

        let kinds = opts.kinds;
        let want = move |ct: &str, name: Option<&str>, _size: u64| may_want(kinds, ct, name);
        let attachments = match imap.fetch_attachments(creds, folder, uid, &want).await {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(folder, uid, error = %e, "filter save_files: could not fetch the attachments");
                return out;
            }
        };

        let by = created_by(rule_id);
        let mut parts = Vec::new();
        for (index, a) in attachments.into_iter().enumerate() {
            if a.data.is_empty() {
                continue;
            }
            let fallback = format!("attachment_{index}");
            let name = names::sanitize(a.filename.as_deref().unwrap_or(&fallback), &fallback);
            let ct = crate::messages::attachment_content_type(&a.content_type, Some(&name), &a.data);
            if !keep(kinds, &ct, &name, a.content_id.is_some(), a.data.len()) {
                continue;
            }
            let mime = kinds::mime_for(&name, Some(&ct));
            parts.push(Part { index, name, mime, sha: sha256_hex(&a.data), data: a.data });
        }
        if parts.is_empty() {
            return out;
        }

        // What this rule saved before, or Files has, is not fetched into the store again.
        let (shas, by_q) = (parts.iter().map(|p| p.sha.clone()).collect::<Vec<_>>(), by.clone());
        let before = db::pool::with_user_db(&self.pools, user, move |c| {
            shas.iter().map(|s| skip_reason(c, s, &by_q)).collect::<Result<Vec<_>, _>>().map_err(|e| format!("{e:?}"))
        })
        .await
        .unwrap_or_default();
        let mut todo = Vec::new();
        for (i, p) in parts.into_iter().enumerate() {
            match before.get(i).copied().flatten() {
                Some(Skip::Already) => out.already += 1,
                Some(Skip::Duplicate) => out.duplicates += 1,
                None => todo.push(p),
            }
        }
        if out.duplicates > 0 {
            tracing::info!(user, folder, uid, rule = rule_id, skipped = out.duplicates, "filter save_files: attachments already in Files (same content); not saved again");
        }
        if todo.is_empty() {
            return out;
        }

        let hash = user.to_string();
        let quota_mb = match db::server::with_server_db(&self.server_db, move |c| db::server::files_quota_for_hash(c, &hash)).await {
            Ok(q) => q,
            Err(e) => {
                tracing::warn!(error = %e, "filter save_files: could not read the quota; skipped");
                return out;
            }
        };
        let quota = crate::files::quota_bytes(&self.config, quota_mb);
        let max = crate::files::max_upload_bytes(&self.config);
        // The user's uploads may hold every slot for a moment.
        let mut ingest = None;
        for _ in 0..5 {
            ingest = Ingest::begin(Arc::clone(&self.pools), user, store.clone(), quota, max);
            if ingest.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        let Some(mut ingest) = ingest else {
            tracing::warn!(user, "filter save_files: the user's uploads are busy; skipped");
            return out;
        };

        let (mut folders, mut ids) = (Vec::new(), Vec::new());
        for p in todo {
            let size = p.data.len();
            let staged = match ingest.stage_bytes::<FilesError>(p.data).await {
                Ok(s) => s,
                Err(IngestError::Stage(StageError::OverQuota)) => {
                    tracing::info!(user, folder, uid, "filter save_files: Files is at its quota; the attachments were not saved");
                    out.quota_full = true;
                    break;
                }
                Err(IngestError::Stage(StageError::TooLarge)) => {
                    tracing::info!(user, folder, uid, size, "filter save_files: an attachment is over FILES_MAX_UPLOAD_MB; not saved");
                    continue;
                }
                Err(e) => {
                    tracing::warn!(folder, uid, error = ?e, "filter save_files: could not store an attachment");
                    continue;
                }
            };
            let content = NewContent {
                sha256: p.sha.clone(),
                size: staged.size,
                mime: p.mime,
                created_by: by.clone(),
                note: None,
                source: format!("attachment:{folder}/{uid}/{}", p.index),
            };
            let (name, sha, by_tx, msg_folder) = (p.name, p.sha, by.clone(), folder.to_string());
            let (target, tag) = (opts.folder_id, opts.tag_id.clone());
            let now = crate::files::now();
            let written = ingest
                .commit(staged, move |c| {
                    // Under the user's lock: the other hook may have just saved it.
                    if let Some(skip) = skip_reason(c, &sha, &by_tx)? {
                        return Ok(Err(skip));
                    }
                    let parent = parent_for(c, target, now)?;
                    let (f, _) = fdb::add_file(c, parent, &name, &content, OnExisting::Rename, quota, now)?;
                    let mut tags = crate::db::tags::get_message_tags(c, uid, &msg_folder).map_err(FilesError::Db)?.into_iter().map(|t| t.id).collect::<Vec<_>>();
                    if let Some(t) = tag.filter(|t| !tags.contains(t))
                        && crate::db::tags::get_tag(c, &t).map_err(FilesError::Db)?.is_some()
                    {
                        tags.push(t);
                    }
                    for t in tags {
                        fdb::set_tag(c, f.id, &t, true)?;
                    }
                    Ok(Ok((f.id, f.parent_id.unwrap_or(0))))
                })
                .await;
            match written {
                Ok(Ok((id, parent))) => {
                    out.saved += 1;
                    ids.push(id);
                    folders.push(parent);
                }
                Ok(Err(Skip::Already)) => out.already += 1,
                Ok(Err(Skip::Duplicate)) => out.duplicates += 1,
                Err(IngestError::Refused(FilesError::OverQuota)) => {
                    tracing::info!(user, folder, uid, "filter save_files: Files is at its quota; the attachments were not saved");
                    out.quota_full = true;
                    break;
                }
                Err(e) => tracing::warn!(folder, uid, error = ?e, "filter save_files: could not save an attachment"),
            }
        }
        if !ids.is_empty() {
            // The default folder may be new at the top.
            folders.push(0);
            folders.sort_unstable();
            folders.dedup();
            self.events.publish(user, MailEvent::FilesChanged { folders, ids }).await;
            // Its text for search, OCR included.
            crate::files::text::changed(user);
        }
        out
    }
}

/// The folder a file goes in: the one chosen while it is there, the top of
/// My files for `0`, else *Saved from mail* (made when missing).
fn parent_for(c: &Connection, target: Option<i64>, now: i64) -> fdb::R<Option<i64>> {
    match target {
        Some(0) => Ok(None),
        Some(id) if fdb::live_folder(c, Some(id)).is_ok() => Ok(Some(id)),
        _ => Ok(fdb::ensure_folders(c, None, &[crate::routes::files::SAVED_FROM_MAIL.to_string()], now)?.0),
    }
}

/// Unix time of a rule's last change (`updated_at`, UTC), 0 when unknown.
fn changed_at(rule: &FilterRule) -> i64 {
    chrono::NaiveDateTime::parse_from_str(&rule.updated_at, "%Y-%m-%d %H:%M:%S").map(|t| t.and_utc().timestamp()).unwrap_or(0)
}

/// The rules the mail server's Sieve runs that save attachments too, in
/// order (with the server's own: the rules Sieve can hold).
fn server_rules(rules: Vec<FilterRule>) -> Vec<FilterRule> {
    rules.into_iter().filter(|r| r.enabled && r.raw.is_none() && crate::sieve::is_sieve_capable(r)).collect()
}

/// New mail that a sync stored in `folder` (not the inbox) while the mail
/// server's Sieve runs the filters (Rave's rules pushed there, or the user's
/// server-side script): the server filed it there, so a rule it ran may save
/// its attachments. The rules the server runs are matched again here in
/// order (stopping where the server stopped), for mail that arrived after
/// the rule was last changed (for a script's rule: since Rave first read it)
/// and within [`ARRIVED_WITHIN_SECS`]. Sent, Drafts, Trash, Junk, Gmail's
/// virtual folders and shared mailboxes are left out (as webhooks' *All
/// folders*). `quiet`: UIDs that are no news (imported, muted).
pub async fn folder_arrivals(
    user: &str,
    creds: &ImapCredentials,
    imap: &dyn ImapClient,
    folder: &str,
    headers: &[crate::imap::types::ImapMessageHeader],
    quiet: &std::collections::HashSet<u32>,
) {
    if let Some(saver) = global() {
        saver.folder_arrivals(Mailbox { imap, creds, user }, folder, headers, quiet).await;
    }
}

/// New mail in the inbox with a server-side Sieve script (`SIEVE_SCRIPT`):
/// the server ran the script's rules, and what it left in the inbox may
/// match one that saves attachments (Rave runs no other action there).
/// `messages` are those `realtime::idle::process_new_messages` handles.
pub async fn script_inbox_arrivals(user: &str, creds: &ImapCredentials, imap: &dyn ImapClient, messages: &[db::messages::CachedMessage]) {
    if let Some(saver) = global() {
        saver.script_inbox_arrivals(Mailbox { imap, creds, user }, messages).await;
    }
}

impl FilterSaver {
    /// The rules of a server-side script, when this login has one and one of
    /// them saves to Files (None otherwise; read only when needed).
    async fn script_rules(&self, creds: &ImapCredentials) -> Option<Vec<FilterRule>> {
        let ep = crate::auth::session::ServerEndpoint::of_imap(creds);
        let rules = crate::sieve::script_rules(&self.config, &ep, &creds.email, &creds.password).await?;
        rules.iter().any(saves).then(|| rules.as_ref().clone())
    }

    /// [`script_inbox_arrivals`] with this saver.
    pub(crate) async fn script_inbox_arrivals(&self, mb: Mailbox<'_>, messages: &[db::messages::CachedMessage]) {
        if !self.config.files_enabled || !messages.iter().any(|m| m.has_attachments) {
            return;
        }
        let Some(rules) = self.script_rules(mb.creds).await else { return };
        let messages: Vec<&db::messages::CachedMessage> = messages.iter().filter(|m| m.has_attachments).collect();
        // New in the inbox: no time limit, as Rave's own rules there.
        self.run_in_order(mb, "INBOX", &rules, &messages, None).await;
    }

    /// [`folder_arrivals`] with this saver.
    pub(crate) async fn folder_arrivals(
        &self,
        mb: Mailbox<'_>,
        folder: &str,
        headers: &[crate::imap::types::ImapMessageHeader],
        quiet: &std::collections::HashSet<u32>,
    ) {
        let Mailbox { creds, user, .. } = mb;
        if folder.eq_ignore_ascii_case("INBOX") || headers.is_empty() {
            return;
        }
        let ep = crate::auth::session::ServerEndpoint::of_imap(creds);
        let script = crate::sieve::edits_script(&self.config, &ep);
        if !script && !crate::sieve::pushes_filters(&self.config, &ep) {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let candidates: Vec<u32> = headers
            .iter()
            .filter(|h| !quiet.contains(&h.uid) && h.has_attachments && now - h.arrived.unwrap_or(h.date_epoch) <= ARRIVED_WITHIN_SECS)
            .map(|h| h.uid)
            .collect();
        if candidates.is_empty() {
            return;
        }
        // The script's rules are read only now: there is mail to look at.
        let script_rules = if script {
            match self.script_rules(creds).await {
                Some(r) => Some(r),
                None => return,
            }
        } else {
            None
        };
        let arrived: std::collections::HashMap<u32, i64> = headers.iter().map(|h| (h.uid, h.arrived.unwrap_or(h.date_epoch))).collect();
        let f = folder.to_string();
        let found = db::pool::with_user_db(&self.pools, user, move |c| {
            let rules = match script_rules {
                Some(r) => r,
                None => server_rules(db::filters::list_filters(c)?),
            };
            if !rules.iter().any(saves) {
                return Ok(None);
            }
            let flags = db::folders::get_folder(c, &f)?.map(|x| x.flags).unwrap_or_default();
            if crate::webhooks::folders::excluded_from_all(&f, &flags) {
                return Ok(None);
            }
            let mut messages = Vec::new();
            for uid in candidates {
                if let Some(m) = db::messages::get_single_message(c, &f, uid)? {
                    messages.push(m);
                }
            }
            Ok(Some((rules, messages)))
        })
        .await;
        let (rules, messages) = match found {
            Ok(Some(x)) => x,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(error = %e, "filter save_files: could not read the rules");
                return;
            }
        };
        let messages: Vec<&db::messages::CachedMessage> = messages.iter().collect();
        self.run_in_order(mb, folder, &rules, &messages, Some(&arrived)).await;
    }

    /// Match `rules` (those the server ran) against each message in order,
    /// stopping where the server stopped, and save for the matching rules
    /// that save. With `arrived`, only for mail that came after the rule's
    /// last change.
    async fn run_in_order(
        &self,
        mb: Mailbox<'_>,
        folder: &str,
        rules: &[FilterRule],
        messages: &[&db::messages::CachedMessage],
        arrived: Option<&std::collections::HashMap<u32, i64>>,
    ) {
        let spam = if db::filters::uses_marked_spam(rules) {
            let uids: Vec<u32> = messages.iter().map(|m| m.uid).collect();
            crate::realtime::idle::marked_spam_uids(mb.imap, mb.creds, folder, &uids).await
        } else {
            Default::default()
        };
        for m in messages {
            let at = arrived.map(|a| a.get(&m.uid).copied().unwrap_or(0));
            let ctx = message_context(m, spam.contains(&m.uid));
            for rule in db::filters::matching_rules_in(rules.to_vec(), &ctx) {
                if saves(&rule) && at.is_none_or(|at| at >= changed_at(&rule)) {
                    self.run_rule(mb, folder, m.uid, &rule).await;
                }
                // The server stopped there too.
                if rule.stop_processing {
                    break;
                }
            }
        }
    }
}

/// A cached message as filter conditions see it (the preview as its body).
fn message_context(m: &db::messages::CachedMessage, marked_spam: bool) -> db::filters::MessageContext<'_> {
    db::filters::MessageContext {
        from_address: &m.from_address,
        from_name: &m.from_name,
        to_addresses: &m.to_addresses,
        cc_addresses: &m.cc_addresses,
        subject: &m.subject,
        body_snippet: &m.snippet,
        size: m.size,
        has_attachments: m.has_attachments,
        is_reply: m.in_reply_to.is_some(),
        marked_spam,
    }
}

#[cfg(test)]
#[path = "filter_save_tests.rs"]
mod tests;
