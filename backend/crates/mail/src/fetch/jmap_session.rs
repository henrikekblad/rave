//! A JMAP account as a [`RemoteSession`]: mailboxes as folders, emails with
//! synthetic UIDs (`rave_db::jmap_uids`), so fetching, the ledger, deletions
//! passed on, flags both ways and the import run as they do for IMAP.
//!
//! - Folders: a mailbox's name, under its parents' names joined by `/`, in
//!   IMAP's modified UTF-7 as an IMAP server names folders (what the import
//!   and the folder pickers decode); the mailbox with the role `inbox` is
//!   `INBOX`, the others' roles become IMAP's special-use marks (`\Trash`,
//!   `\Junk`, `\Sent`, `\All`, ...).
//! - Opening a mailbox brings its numbering up to date: the first time,
//!   every email there is numbered by arrival (Email/query); afterwards only
//!   what changed since the state noted last (Email/changes), and when the
//!   server can no longer say that (`cannotCalculateChanges`), the mailbox's
//!   ids are compared with the numbering again. An email added gets the next
//!   UID; one taken out loses its UID.
//! - Every change seen (an email added, its keywords or mailboxes changed)
//!   raises the mailbox's modseq, which stands in for CONDSTORE's: bringing
//!   read, starred and answered here asks only for what changed.
//! - Moving is Email/set on `mailboxIds` (one message, never more; there is
//!   no expunge in JMAP), flags are Email/set on `keywords`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::Notify;

use super::jmap::{call, call_all, expand, parse_session, MapChange, MailboxMap, Session, Transport, UidStore};
use super::remote::{RemoteFolder, RemoteMeta, RemoteSession, Selected, DEFAULT_POLL, IDLE_RENEW};
use super::{codes, FetchError};

/// Ids one Email/query page asks for (servers may send fewer).
const QUERY_PAGE: usize = 5000;
/// Most ids read from one mailbox: bounds the memory a hostile or broken
/// server can make Rave spend on one listing.
const MAX_IDS: usize = 1_000_000;
/// Changes one Email/changes asks for.
const CHANGES_PAGE: usize = 2000;
/// Email/changes pages read per opening; the rest are read the next time
/// (each page's state is saved as it is applied).
const MAX_CHANGE_PAGES: usize = 50;
/// A listing whose query state changed between its pages (mail arrived or
/// went meanwhile, which shifts the positions) is started over this often.
const QUERY_RETRIES: usize = 3;
/// UIDs a listing of numbered UIDs keeps (as IMAP's SEARCH).
const MAX_UIDS: usize = 200_000;
/// Mailboxes kept from a listing.
const MAX_FOLDERS: usize = 10_000;
/// The properties fetching needs of an email.
const META_PROPS: [&str; 8] = ["id", "size", "receivedAt", "keywords", "messageId", "header:Date", "header:From", "header:Subject"];

#[derive(Debug, Clone)]
struct Mailbox {
    id: String,
    path: String,
    role: Option<String>,
}

pub struct JmapSession {
    t: Arc<dyn Transport>,
    s: Session,
    store: UidStore,
    mailboxes: Option<Vec<Mailbox>>,
    /// The selected mailbox's id.
    selected: Option<String>,
}

/// The keyword of an IMAP system flag, and back.
fn keyword_of(flag: &str) -> Option<&'static str> {
    match flag.to_ascii_lowercase().as_str() {
        "\\seen" => Some("$seen"),
        "\\flagged" => Some("$flagged"),
        "\\answered" => Some("$answered"),
        "\\draft" => Some("$draft"),
        _ => None,
    }
}

fn flag_of(keyword: &str) -> String {
    match keyword.to_ascii_lowercase().as_str() {
        "$seen" => "\\Seen".into(),
        "$flagged" => "\\Flagged".into(),
        "$answered" => "\\Answered".into(),
        "$draft" => "\\Draft".into(),
        _ => keyword.to_string(),
    }
}

/// IMAP's special-use mark of a JMAP role (RFC 8621 2, the IANA registry).
fn attribute_of(role: &str) -> Option<&'static str> {
    match role.to_ascii_lowercase().as_str() {
        "all" => Some("\\All"),
        "archive" => Some("\\Archive"),
        "drafts" => Some("\\Drafts"),
        "flagged" => Some("\\Flagged"),
        "important" => Some("\\Important"),
        "junk" => Some("\\Junk"),
        "sent" => Some("\\Sent"),
        "trash" => Some("\\Trash"),
        _ => None,
    }
}

/// Folder paths of these mailboxes (see the module comment); a mailbox
/// whose path another one already has, or whose parents loop, is left out.
fn paths(list: &[Value]) -> Vec<Mailbox> {
    let by_id: HashMap<&str, &Value> = list.iter().filter_map(|m| Some((m.get("id")?.as_str()?, m))).collect();
    let name_of = |m: &Value| -> String {
        if m.get("role").and_then(Value::as_str).is_some_and(|r| r.eq_ignore_ascii_case("inbox")) {
            "INBOX".to_string()
        } else {
            rave_sieve::imap_utf7::encode(m.get("name").and_then(Value::as_str).unwrap_or(""))
        }
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for m in list {
        let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
        let mut parts = vec![name_of(m)];
        let mut parent = m.get("parentId").and_then(Value::as_str);
        let mut depth = 0;
        let mut ok = true;
        while let Some(p) = parent {
            depth += 1;
            let Some(pm) = by_id.get(p).filter(|_| depth <= 32) else {
                ok = false;
                break;
            };
            parts.push(name_of(pm));
            parent = pm.get("parentId").and_then(Value::as_str);
        }
        parts.reverse();
        let path = parts.join("/");
        if !ok || path.is_empty() || parts.iter().any(String::is_empty) || !seen.insert(path.clone()) {
            continue;
        }
        let role = m.get("role").and_then(Value::as_str).map(str::to_string);
        out.push(Mailbox { id: id.to_string(), path, role });
    }
    out
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// A UIDVALIDITY for a mailbox numbered for the first time: the time, so a
/// numbering made again after the account's was forgotten has another one.
fn new_validity() -> u32 {
    (chrono::Utc::now().timestamp() as u32).max(1)
}

/// What an Email/changes page found, for one mailbox.
enum Changes {
    Done(MailboxMap),
    /// The server can no longer say what changed since the state noted.
    Reset,
}

impl JmapSession {
    /// Read the session resource and start.
    pub async fn open(t: Arc<dyn Transport>, store: UidStore) -> Result<Self, FetchError> {
        let (at, v) = t.session().await?;
        let s = parse_session(&at, &v)?;
        Ok(JmapSession { t, s, store, mailboxes: None, selected: None })
    }

    async fn call(&self, name: &str, mut args: Value) -> Result<Value, FetchError> {
        args["accountId"] = json!(self.s.account_id);
        call(self.t.as_ref(), &self.s.api_url, name, args).await
    }

    fn mailbox_id(&self) -> Result<&str, FetchError> {
        self.selected.as_deref().ok_or_else(|| FetchError::new(codes::PROTOCOL, "No folder selected"))
    }

    async fn mailboxes(&mut self) -> Result<&[Mailbox], FetchError> {
        if self.mailboxes.is_none() {
            let r = self.call("Mailbox/get", json!({ "ids": null, "properties": ["id", "name", "parentId", "role"] })).await?;
            let list: Vec<Value> = r.get("list").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut boxes = paths(&list);
            boxes.truncate(MAX_FOLDERS);
            self.mailboxes = Some(boxes);
        }
        Ok(self.mailboxes.as_deref().unwrap_or_default())
    }

    /// The id of the mailbox at this folder path.
    async fn id_of(&mut self, folder: &str) -> Result<String, FetchError> {
        let inbox = folder.eq_ignore_ascii_case("INBOX");
        self.mailboxes()
            .await?
            .iter()
            .find(|m| if inbox { m.path == "INBOX" } else { m.path == folder })
            .map(|m| m.id.clone())
            .ok_or_else(|| FetchError::new(codes::PROTOCOL, "No such folder at the source").with_detail(folder.to_string()))
    }

    /// The account's Email state now.
    async fn email_state(&self) -> Result<String, FetchError> {
        let r = self.call("Email/get", json!({ "ids": [], "properties": ["id"] })).await?;
        r.get("state").and_then(Value::as_str).map(str::to_string).ok_or_else(|| FetchError::new(codes::PROTOCOL, "Email/get without a state"))
    }

    /// Every email id the filter finds, oldest arrival first.
    async fn query_all(&self, filter: Value) -> Result<Vec<String>, FetchError> {
        let mut tries = 0;
        'again: loop {
            tries += 1;
            let mut ids: Vec<String> = Vec::new();
            let mut query_state: Option<String> = None;
            loop {
                let r = self
                    .call(
                        "Email/query",
                        json!({
                            "filter": filter.clone(),
                            "sort": [{ "property": "receivedAt", "isAscending": true }],
                            "collapseThreads": false,
                            "position": ids.len(),
                            "limit": QUERY_PAGE,
                            "calculateTotal": true,
                        }),
                    )
                    .await?;
                let page = str_list(r.get("ids"));
                let state = r.get("queryState").and_then(Value::as_str).map(str::to_string);
                if query_state.is_some() && state != query_state && tries < QUERY_RETRIES {
                    continue 'again;
                }
                query_state = state;
                let total = r.get("total").and_then(Value::as_u64).map(|t| t as usize);
                // A server may cap the limit asked for, and then answers the
                // limit it used (RFC 8620 5.5): without a total, a page is the
                // last when it is shorter than that.
                let limit = r.get("limit").and_then(Value::as_u64).map_or(QUERY_PAGE, |l| (l as usize).min(QUERY_PAGE));
                let got = page.len();
                ids.extend(page);
                if ids.len() > MAX_IDS {
                    return Err(FetchError::new(codes::PROTOCOL, "The folder at the source has too many messages").with_detail(MAX_IDS.to_string()));
                }
                if got == 0 || total.is_some_and(|t| ids.len() >= t) || (total.is_none() && got < limit) {
                    return Ok(ids);
                }
            }
        }
    }

    /// These emails with these properties, and the ids the server did not
    /// find; asked for in `/get`s of at most `maxObjectsInGet`, several per
    /// request.
    async fn get_emails(&self, ids: &[String], props: &[&str]) -> Result<(Vec<Value>, Vec<String>), FetchError> {
        let mut list = Vec::new();
        let mut missing = Vec::new();
        let per_request = self.s.max_objects_in_get * self.s.max_calls;
        for group in ids.chunks(per_request.max(1)) {
            let calls: Vec<(&str, Value)> = group
                .chunks(self.s.max_objects_in_get.max(1))
                .map(|c| ("Email/get", json!({ "accountId": self.s.account_id, "ids": c, "properties": props })))
                .collect();
            for r in call_all(self.t.as_ref(), &self.s.api_url, &calls).await? {
                let r = r.map_err(|e| e.into_fetch())?;
                if let Some(l) = r.get("list").and_then(Value::as_array) {
                    list.extend(l.iter().cloned());
                }
                missing.extend(str_list(r.get("notFound")));
            }
        }
        Ok((list, missing))
    }

    /// Bring the mailbox's numbering up to date (see the module comment).
    async fn sync(&self, mailbox: &str) -> Result<MailboxMap, FetchError> {
        match self.store.mailbox(mailbox).await? {
            None => self.number_all(mailbox, None).await,
            Some(m) => match self.changes(mailbox, m.clone()).await? {
                Changes::Done(m) => Ok(m),
                Changes::Reset => self.number_all(mailbox, Some(m)).await,
            },
        }
    }

    /// Number the mailbox from a listing of it: every email the first time
    /// (`old` none), else the difference to the numbering.
    async fn number_all(&self, mailbox: &str, old: Option<MailboxMap>) -> Result<MailboxMap, FetchError> {
        // The state first: what changes while the listing runs is looked at
        // again the next time (numbering is the same done twice).
        let state = self.email_state().await?;
        let ids = self.query_all(json!({ "inMailbox": mailbox })).await?;
        let change = match old {
            None => MapChange { uid_validity: new_validity(), state, added: ids, removed: Vec::new(), touched: Vec::new() },
            Some(m) => {
                let known: HashSet<String> = self.store.all_ids(mailbox).await?.into_iter().collect();
                let now: HashSet<&String> = ids.iter().collect();
                let removed = known.iter().filter(|k| !now.contains(k)).cloned().collect();
                // What changed of those still there is not known: all count as changed.
                let (touched, added): (Vec<String>, Vec<String>) = ids.into_iter().partition(|i| known.contains(i));
                MapChange { uid_validity: m.uid_validity, state, added, removed, touched }
            }
        };
        self.store.apply(mailbox, change).await
    }

    /// What changed since the state noted, page by page.
    async fn changes(&self, mailbox: &str, mut map: MailboxMap) -> Result<Changes, FetchError> {
        for _ in 0..MAX_CHANGE_PAGES {
            let args = json!({ "accountId": self.s.account_id, "sinceState": map.state, "maxChanges": CHANGES_PAGE });
            let r = match call_all(self.t.as_ref(), &self.s.api_url, &[("Email/changes", args)]).await?.pop().expect("one call") {
                Ok(r) => r,
                Err(e) if e.kind == "cannotCalculateChanges" => return Ok(Changes::Reset),
                Err(e) => return Err(e.into_fetch()),
            };
            let new_state = r.get("newState").and_then(Value::as_str).unwrap_or(&map.state).to_string();
            let more = r.get("hasMoreChanges").and_then(Value::as_bool).unwrap_or(false);
            let (created, updated, destroyed) = (str_list(r.get("created")), str_list(r.get("updated")), str_list(r.get("destroyed")));
            if created.is_empty() && updated.is_empty() && destroyed.is_empty() {
                if new_state != map.state {
                    map = self.store.apply(mailbox, MapChange { state: new_state, ..Default::default() }).await?;
                }
                if !more {
                    return Ok(Changes::Done(map));
                }
                continue;
            }
            let look: Vec<String> = created.into_iter().chain(updated).collect();
            let (got, missing) = self.get_emails(&look, &["id", "mailboxIds", "receivedAt"]).await?;
            let mut asked: Vec<String> = look;
            asked.extend(destroyed.iter().cloned());
            let known: HashSet<String> = self.store.uids_of(mailbox, asked).await?.into_iter().map(|(id, _)| id).collect();
            let mut added: Vec<(String, String)> = Vec::new();
            let (mut removed, mut touched) = (Vec::new(), Vec::new());
            for e in &got {
                let Some(id) = e.get("id").and_then(Value::as_str) else { continue };
                let here = e.pointer(&format!("/mailboxIds/{}", mailbox.replace('~', "~0").replace('/', "~1"))).and_then(Value::as_bool).unwrap_or(false);
                match (here, known.contains(id)) {
                    (true, true) => touched.push(id.to_string()),
                    (true, false) => added.push((e.get("receivedAt").and_then(Value::as_str).unwrap_or("").to_string(), id.to_string())),
                    (false, true) => removed.push(id.to_string()),
                    (false, false) => {}
                }
            }
            removed.extend(destroyed.into_iter().chain(missing).filter(|id| known.contains(id)));
            // Numbered by arrival (RFC 3339 in UTC sorts as text).
            added.sort();
            let change = MapChange {
                uid_validity: map.uid_validity,
                state: new_state,
                added: added.into_iter().map(|(_, id)| id).collect(),
                removed,
                touched,
            };
            map = self.store.apply(mailbox, change).await?;
            if !more {
                return Ok(Changes::Done(map));
            }
        }
        Ok(Changes::Done(map))
    }

    /// The email ids of these UIDs of the selected mailbox, by UID.
    async fn ids(&self, uids: &[u32]) -> Result<Vec<(u32, String)>, FetchError> {
        let mb = self.mailbox_id()?;
        self.store.ids_of(mb, uids.to_vec()).await
    }

    /// Patch these emails (Email/set update); `Err(REFUSED)` when the server
    /// refused all of them for another reason than that they are gone.
    async fn update(&self, patches: serde_json::Map<String, Value>) -> Result<(), FetchError> {
        if patches.is_empty() {
            return Ok(());
        }
        let n = patches.len();
        let r = self.call("Email/set", json!({ "update": patches })).await?;
        let refused: Vec<String> = r
            .get("notUpdated")
            .and_then(Value::as_object)
            .map(|m| {
                m.values()
                    .filter_map(|e| e.get("type").and_then(Value::as_str))
                    .filter(|t| *t != "notFound")
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if !refused.is_empty() && refused.len() == n {
            return Err(FetchError::new(codes::REFUSED, "The other server refused the change").with_detail(refused.join(", ")));
        }
        if !refused.is_empty() {
            tracing::warn!(refused = refused.len(), of = n, kinds = %refused.join(", "), "Other accounts: the JMAP server refused some changes");
        }
        Ok(())
    }

    /// Move or copy these emails of the selected mailbox to `folder`.
    async fn file(&mut self, uids: &[u32], folder: &str, keep: bool) -> Result<(), FetchError> {
        if uids.is_empty() {
            return Ok(());
        }
        let target = self.id_of(folder).await?;
        let from = self.mailbox_id()?.to_string();
        let mut patches = serde_json::Map::new();
        for (_, id) in self.ids(uids).await? {
            let mut p = serde_json::Map::new();
            p.insert(format!("mailboxIds/{target}"), json!(true));
            if !keep && from != target {
                p.insert(format!("mailboxIds/{from}"), Value::Null);
            }
            patches.insert(id, Value::Object(p));
        }
        self.update(patches).await
    }

    fn meta_of(uid: u32, e: &Value) -> RemoteMeta {
        let text = |k: &str| e.get(k).and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default();
        let message_id = e
            .get("messageId")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(|s| format!("<{s}>"))
            .filter(|id| crate::imap::parse::safe_message_id(id));
        let mut flags: Vec<String> = e
            .get("keywords")
            .and_then(Value::as_object)
            .map(|k| k.iter().filter(|(_, v)| v.as_bool() == Some(true)).map(|(k, _)| flag_of(k)).collect())
            .unwrap_or_default();
        flags.sort();
        RemoteMeta {
            uid,
            size: e.get("size").and_then(Value::as_u64).map(|s| s.min(u64::from(u32::MAX)) as u32).unwrap_or(0),
            internal_date: e.get("receivedAt").and_then(Value::as_str).and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok()),
            flags,
            message_id,
            date: text("header:Date"),
            from: text("header:From"),
            subject: text("header:Subject"),
        }
    }

    /// UIDs of the selected mailbox's emails found by `filter` (with the
    /// mailbox added), ascending.
    async fn uids_where(&self, mut filter: Value) -> Result<Vec<u32>, FetchError> {
        let mb = self.mailbox_id()?.to_string();
        filter["inMailbox"] = json!(mb);
        let ids = self.query_all(filter).await?;
        let mut uids: Vec<u32> = self.store.uids_of(&mb, ids).await?.into_iter().map(|(_, u)| u).collect();
        uids.sort_unstable();
        Ok(uids)
    }
}

fn day_start(day: chrono::NaiveDate) -> String {
    format!("{}T00:00:00Z", day.format("%Y-%m-%d"))
}

/// The bounds of `UID lo:hi` (the only search the import asks a server
/// without Gmail's extensions for).
fn uid_range(criteria: &str) -> Option<(u32, u32)> {
    let (lo, hi) = criteria.trim().strip_prefix("UID ")?.split_once(':')?;
    let lo: u32 = lo.trim().parse().ok()?;
    let hi: u32 = if hi.trim() == "*" { u32::MAX } else { hi.trim().parse().ok()? };
    Some((lo.min(hi), lo.max(hi)))
}

#[async_trait]
impl RemoteSession for JmapSession {
    async fn list_folders(&mut self) -> Result<Vec<RemoteFolder>, FetchError> {
        // Listed anew: a mailbox may have been made or renamed since.
        self.mailboxes = None;
        Ok(self
            .mailboxes()
            .await?
            .iter()
            .map(|m| RemoteFolder {
                name: m.path.clone(),
                attributes: m.role.as_deref().and_then(attribute_of).map(|a| vec![a.to_string()]).unwrap_or_default(),
                delimiter: Some("/".into()),
            })
            .collect())
    }

    async fn select(&mut self, folder: &str) -> Result<Selected, FetchError> {
        let id = self.id_of(folder).await?;
        let map = self.sync(&id).await?;
        self.selected = Some(id);
        Ok(Selected { uid_validity: map.uid_validity, uid_next: map.next_uid, exists: map.count })
    }

    async fn uids_after(&mut self, last_uid: u32) -> Result<Vec<u32>, FetchError> {
        let mb = self.mailbox_id()?;
        self.store.uids_after(mb, last_uid, MAX_UIDS).await
    }

    async fn uids_since(&mut self, day: chrono::NaiveDate) -> Result<Vec<u32>, FetchError> {
        self.uids_where(json!({ "after": day_start(day) })).await
    }

    async fn uids_before(&mut self, day: chrono::NaiveDate) -> Result<Vec<u32>, FetchError> {
        self.uids_where(json!({ "before": day_start(day) })).await
    }

    async fn uids_latest(&mut self, n: usize) -> Result<Vec<u32>, FetchError> {
        let mb = self.mailbox_id()?;
        self.store.latest(mb, n).await
    }

    async fn fetch_meta(&mut self, uids: &[u32]) -> Result<Vec<RemoteMeta>, FetchError> {
        let ids = self.ids(uids).await?;
        let uid_of: HashMap<String, u32> = ids.iter().map(|(u, i)| (i.clone(), *u)).collect();
        let wanted: Vec<String> = ids.into_iter().map(|(_, i)| i).collect();
        let (list, _) = self.get_emails(&wanted, &META_PROPS).await?;
        let mut out: Vec<RemoteMeta> = list
            .iter()
            .filter_map(|e| Some(Self::meta_of(*uid_of.get(e.get("id")?.as_str()?)?, e)))
            .collect();
        out.sort_by_key(|m| m.uid);
        let noted: Vec<(u32, String)> = out.iter().filter_map(|m| Some((m.uid, m.message_id.clone()?))).collect();
        if !noted.is_empty() {
            let mb = self.mailbox_id()?.to_string();
            self.store.note_message_ids(&mb, noted).await?;
        }
        Ok(out)
    }

    async fn fetch_sizes(&mut self, seqs: &[u32]) -> Result<Vec<u32>, FetchError> {
        let mb = self.mailbox_id()?.to_string();
        let uids = self.store.at_positions(&mb, seqs.to_vec()).await?;
        let wanted: Vec<String> = self.ids(&uids).await?.into_iter().map(|(_, i)| i).collect();
        let (list, _) = self.get_emails(&wanted, &["id", "size"]).await?;
        Ok(list.iter().filter_map(|e| e.get("size").and_then(Value::as_u64)).map(|s| s.min(u64::from(u32::MAX)) as u32).collect())
    }

    /// The server's header search, and the emails whose Message-ID Rave
    /// noted when it read them (in any mailbox: an email keeps its id when
    /// moved): a server may search no headers (Stalwart without them in its
    /// index answers nothing).
    async fn search_message_id(&mut self, message_id: &str) -> Result<Vec<u32>, FetchError> {
        let mb = self.mailbox_id()?.to_string();
        let ids = self.query_all(json!({ "inMailbox": mb, "header": ["Message-ID", message_id] })).await?;
        // The header filter matches text the header contains: only the very
        // same Message-ID counts.
        let (list, _) = self.get_emails(&ids, &["id", "messageId"]).await?;
        let mut same: Vec<String> = list
            .iter()
            .filter(|e| Self::meta_of(0, e).message_id.as_deref() == Some(message_id))
            .filter_map(|e| e.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        same.extend(self.store.emails_with_message_id(message_id).await?);
        let mut uids: Vec<u32> = self.store.uids_of(&mb, same).await?.into_iter().map(|(_, u)| u).collect();
        uids.sort_unstable();
        uids.dedup();
        Ok(uids)
    }

    async fn fetch_raw(&mut self, uid: u32, max: u32) -> Result<Option<Vec<u8>>, FetchError> {
        let Some((_, id)) = self.ids(&[uid]).await?.pop() else {
            return Err(FetchError::new(codes::PROTOCOL, "The message is gone at the source"));
        };
        let (list, _) = self.get_emails(std::slice::from_ref(&id), &["id", "blobId", "size"]).await?;
        let e = list.first().ok_or_else(|| FetchError::new(codes::PROTOCOL, "The message is gone at the source"))?;
        if e.get("size").and_then(Value::as_u64).is_some_and(|s| s > u64::from(max)) {
            return Ok(None);
        }
        let blob = e.get("blobId").and_then(Value::as_str).ok_or_else(|| FetchError::new(codes::PROTOCOL, "Email/get without a blobId"))?;
        let url = expand(&self.s.download_url, &[("accountId", &self.s.account_id), ("blobId", blob), ("name", "message.eml"), ("type", "message/rfc822")]);
        self.t.download(&url, u64::from(max)).await
    }

    async fn move_to(&mut self, uids: &[u32], folder: &str) -> Result<(), FetchError> {
        self.file(uids, folder, false).await
    }

    async fn uid_move(&mut self, uids: &[u32], folder: &str) -> Result<(), FetchError> {
        self.file(uids, folder, false).await
    }

    async fn uid_copy(&mut self, uids: &[u32], folder: &str) -> Result<(), FetchError> {
        self.file(uids, folder, true).await
    }

    /// JMAP has no `\Deleted` and no expunge: moving is one Email/set
    /// ([`Self::move_to`]), so these are never needed.
    async fn mark_deleted(&mut self, _uids: &[u32]) -> Result<(), FetchError> {
        Err(FetchError::new(codes::PROTOCOL, "Not supported over JMAP"))
    }

    async fn uid_expunge(&mut self, _uids: &[u32]) -> Result<(), FetchError> {
        Err(FetchError::new(codes::PROTOCOL, "Not supported over JMAP"))
    }

    async fn store_flags(&mut self, uids: &[u32], add: bool, flags: &[&str]) -> Result<(), FetchError> {
        let keywords: Vec<&str> = flags.iter().filter_map(|f| keyword_of(f)).collect();
        if keywords.is_empty() || uids.is_empty() {
            return Ok(());
        }
        let mut patches = serde_json::Map::new();
        for (_, id) in self.ids(uids).await? {
            let p: serde_json::Map<String, Value> =
                keywords.iter().map(|k| (format!("keywords/{k}"), if add { json!(true) } else { Value::Null })).collect();
            patches.insert(id, Value::Object(p));
        }
        self.update(patches).await
    }

    /// Waits for a push of the server (EventSource) of an Email state other
    /// than the one the selected mailbox's numbering is up to date with, as
    /// IDLE waits for news. A server without push is checked on the timer:
    /// `check`, or every 5 minutes without one. With push and no `check`,
    /// the wait is renewed every 25 minutes, as IDLE is.
    async fn idle(&mut self, check: Option<Duration>, wake: &Notify) -> Result<bool, FetchError> {
        let url = self.s.event_source_url.clone();
        let wait = check.unwrap_or(if url.is_some() { IDLE_RENEW } else { DEFAULT_POLL });
        let known = match &self.selected {
            Some(mb) => self.store.mailbox(mb).await?.map(|m| m.state),
            None => None,
        };
        Ok(self.t.wait_for_change(url.as_deref(), &self.s.account_id, known.as_deref(), wait, wake).await.is_some())
    }

    async fn logout(&mut self) {}

    async fn capabilities(&mut self) -> Result<Vec<String>, FetchError> {
        // MOVE: one Email/set moves exactly the message; CONDSTORE: the
        // modseq of the numbering; OBJECTID: JMAP's email ids are the same
        // in every mailbox, as EMAILID is.
        Ok(vec!["MOVE".into(), "CONDSTORE".into(), "OBJECTID".into()])
    }

    async fn search_uids(&mut self, criteria: &str) -> Result<Vec<u32>, FetchError> {
        let (lo, hi) = uid_range(criteria).ok_or_else(|| FetchError::new(codes::PROTOCOL, "Not supported over JMAP"))?;
        let mb = self.mailbox_id()?;
        self.store.uids_between(mb, lo, hi).await
    }

    async fn fetch_object_ids(&mut self, uids: &[u32]) -> Result<HashMap<u32, String>, FetchError> {
        Ok(self.ids(uids).await?.into_iter().collect())
    }

    async fn select_condstore(&mut self, folder: &str) -> Result<(Selected, Option<u64>), FetchError> {
        let id = self.id_of(folder).await?;
        let map = self.sync(&id).await?;
        self.selected = Some(id);
        Ok((Selected { uid_validity: map.uid_validity, uid_next: map.next_uid, exists: map.count }, Some(map.modseq)))
    }

    async fn changed_since(&mut self, modseq: u64) -> Result<Vec<(u32, u64)>, FetchError> {
        let mb = self.mailbox_id()?;
        self.store.changed_since(mb, modseq).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mailboxes_become_folders() {
        let list = vec![
            json!({ "id": "m1", "name": "Inbox", "role": "inbox", "parentId": null }),
            json!({ "id": "m2", "name": "Work", "parentId": "m1" }),
            json!({ "id": "m3", "name": "Deleted Items", "role": "trash" }),
            json!({ "id": "m4", "name": "Loop", "parentId": "m5" }),
            json!({ "id": "m5", "name": "Back", "parentId": "m4" }),
            json!({ "id": "m6", "name": "Work", "parentId": "m1" }),
            json!({ "id": "m7", "name": "Räkningar & R&D" }),
        ];
        let boxes = paths(&list);
        let got: Vec<(&str, &str)> = boxes.iter().map(|m| (m.id.as_str(), m.path.as_str())).collect();
        assert_eq!(
            got,
            vec![("m1", "INBOX"), ("m2", "INBOX/Work"), ("m3", "Deleted Items"), ("m7", "R&AOQ-kningar &- R&-D")],
            "loops and a second INBOX/Work left out; names in modified UTF-7"
        );
        assert_eq!(attribute_of("trash"), Some("\\Trash"));
        assert_eq!(attribute_of("inbox"), None);
    }

    #[test]
    fn flags_and_keywords() {
        assert_eq!(keyword_of("\\Seen"), Some("$seen"));
        assert_eq!(keyword_of("\\Deleted"), None);
        assert_eq!(flag_of("$flagged"), "\\Flagged");
        assert_eq!(flag_of("$junk"), "$junk");
        let m = JmapSession::meta_of(
            7,
            &json!({
                "id": "e1", "size": 1234, "receivedAt": "2026-01-02T03:04:05Z",
                "keywords": { "$seen": true, "$answered": true, "$flagged": false },
                "messageId": ["abc@example.com"],
                "header:Date": " Fri, 2 Jan 2026 03:04:05 +0000", "header:From": " Alice <alice@example.com>", "header:Subject": " Hi",
            }),
        );
        assert_eq!(m.flags, vec!["\\Answered", "\\Seen"]);
        assert_eq!(m.message_id.as_deref(), Some("<abc@example.com>"));
        assert_eq!((m.date.as_str(), m.from.as_str(), m.subject.as_str(), m.size), ("Fri, 2 Jan 2026 03:04:05 +0000", "Alice <alice@example.com>", "Hi", 1234));
        assert_eq!(m.internal_date.unwrap().timestamp(), 1_767_323_045);
    }

    #[test]
    fn uid_ranges() {
        assert_eq!(uid_range("UID 5:10"), Some((5, 10)));
        assert_eq!(uid_range("UID 10:5"), Some((5, 10)));
        assert_eq!(uid_range("UID 3:*"), Some((3, u32::MAX)));
        assert_eq!(uid_range("X-GM-RAW foo"), None);
    }
}
