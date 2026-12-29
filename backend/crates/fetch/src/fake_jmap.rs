//! An in-memory JMAP server standing in for another account in tests (as
//! `fake.rs` does for IMAP): the session resource, Mailbox/get, Email/get,
//! Email/query, Email/changes, Email/set and downloads, with small limits so
//! paging and batching are exercised; with [`FakeJmap::offer_sending`], also
//! uploads, Identity/get, Email/import and EmailSubmission/set.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use super::remote::{RemoteConnector, RemoteLogin, RemoteSession};
use super::remote_jmap::{Transport, CORE, MAIL, SUBMISSION};
use rave_mail::fetch::jmap_submit::{Outgoing, Submitted};
use super::{codes, FetchError, FetchService, LmtpTarget};
use crate::db;

/// Where the fake's session resource is.
pub const SESSION_URL: &str = "https://jmap.example.com/jmap/session";

#[derive(Clone, Debug)]
pub struct FakeEmail {
    pub raw: Vec<u8>,
    pub mailboxes: BTreeSet<String>,
    pub keywords: BTreeSet<String>,
    pub received_at: String,
    pub message_id: Option<String>,
    pub date: String,
    pub subject: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Created,
    Updated,
    Destroyed,
}

#[derive(Default, Debug)]
pub struct JmapState {
    /// (id, name, parent, role)
    pub mailboxes: Vec<(String, String, Option<String>, Option<String>)>,
    pub emails: BTreeMap<String, FakeEmail>,
    /// The Email state: one up per change.
    pub state: u64,
    /// (state after the change, email, kind)
    pub log: Vec<(u64, String, Kind)>,
    /// Changes since a state below this cannot be calculated.
    pub log_from: u64,
    pub next_id: u64,
    /// The password or token the server takes.
    pub secret: String,
    /// Every method called, in order.
    pub calls: Vec<String>,
    pub downloads: u32,
    /// Ids Email/query sends at most per page.
    pub page: usize,
    /// Email/query answers no total (`calculateTotal` is optional for a
    /// server, RFC 8620 5.5), only the limit it used.
    pub omit_total: bool,
    /// The session offers sending (`offer_sending`).
    pub submission: bool,
    /// (id, email) of the identities that may send.
    pub identities: Vec<(String, String)>,
    /// Uploaded blobs by id.
    pub blobs: HashMap<String, Vec<u8>>,
    /// Every message sent: (email id, envelope sender, envelope recipients).
    pub sent: Vec<(String, String, Vec<String>)>,
    /// Refuse every submission with this SetError type.
    pub refuse_submission: Option<String>,
    /// A request with this method is carried out, but its answer is lost
    /// (a read timeout): as when a connection drops after the server acted.
    pub lose_answer_to: Option<String>,
    /// The ids created in the request being answered (`#m` references).
    created: HashMap<String, String>,
}

/// A fake server; clones share it.
#[derive(Clone)]
pub struct FakeJmap {
    pub state: Arc<Mutex<JmapState>>,
}

impl Default for FakeJmap {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeJmap {
    /// Inbox, Junk and Trash; secret "secret".
    pub fn new() -> Self {
        let s = JmapState { secret: "secret".into(), page: 3, state: 1, log_from: 1, next_id: 1, ..Default::default() };
        let j = FakeJmap { state: Arc::new(Mutex::new(s)) };
        j.mailbox("mb-inbox", "Inbox", None, Some("inbox"));
        j.mailbox("mb-junk", "Junk Mail", None, Some("junk"));
        j.mailbox("mb-trash", "Trash", None, Some("trash"));
        j
    }

    /// Offer sending: Drafts and Sent mailboxes, an identity for
    /// alice@example.com and the submission capability.
    pub fn offer_sending(&self) {
        self.mailbox("mb-drafts", "Drafts", None, Some("drafts"));
        self.mailbox("mb-sent", "Sent", None, Some("sent"));
        let mut s = self.state.lock().unwrap();
        s.submission = true;
        s.identities.push(("id-alice".into(), "alice@example.com".into()));
    }

    /// The ids of the emails in a mailbox.
    pub fn emails_in(&self, mailbox: &str) -> Vec<String> {
        self.state.lock().unwrap().emails.iter().filter(|(_, e)| e.mailboxes.contains(mailbox)).map(|(id, _)| id.clone()).collect()
    }

    pub fn mailbox(&self, id: &str, name: &str, parent: Option<&str>, role: Option<&str>) {
        self.state.lock().unwrap().mailboxes.push((id.into(), name.into(), parent.map(str::to_string), role.map(str::to_string)));
    }

    fn change(s: &mut JmapState, id: &str, kind: Kind) {
        s.state += 1;
        let st = s.state;
        s.log.push((st, id.to_string(), kind));
    }

    /// Add an email to a mailbox; returns its id. `days_ago` sets its arrival.
    pub fn add(&self, mailbox: &str, message_id: Option<&str>, subject: &str, days_ago: i64, keywords: &[&str]) -> String {
        let at = chrono::Utc::now() - chrono::Duration::days(days_ago);
        let date = at.to_rfc2822();
        let mut raw = format!("From: Sender <sender@example.com>\r\nSubject: {subject}\r\nDate: {date}\r\n");
        if let Some(id) = message_id {
            raw.push_str(&format!("Message-ID: {id}\r\n"));
        }
        raw.push_str("\r\nHello\r\n");
        let mut s = self.state.lock().unwrap();
        let id = format!("e{}", s.next_id);
        s.next_id += 1;
        s.emails.insert(
            id.clone(),
            FakeEmail {
                raw: raw.into_bytes(),
                mailboxes: [mailbox.to_string()].into(),
                keywords: keywords.iter().map(|k| k.to_string()).collect(),
                received_at: at.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                message_id: message_id.map(|m| m.trim_start_matches('<').trim_end_matches('>').to_string()),
                date,
                subject: subject.into(),
            },
        );
        Self::change(&mut s, &id, Kind::Created);
        id
    }

    pub fn set_keywords(&self, id: &str, keywords: &[&str]) {
        let mut s = self.state.lock().unwrap();
        s.emails.get_mut(id).expect("email").keywords = keywords.iter().map(|k| k.to_string()).collect();
        Self::change(&mut s, id, Kind::Updated);
    }

    pub fn keywords(&self, id: &str) -> Vec<String> {
        self.state.lock().unwrap().emails[id].keywords.iter().cloned().collect()
    }

    /// The mailboxes an email is in.
    pub fn mailboxes_of(&self, id: &str) -> Vec<String> {
        self.state.lock().unwrap().emails.get(id).map(|e| e.mailboxes.iter().cloned().collect()).unwrap_or_default()
    }

    /// Put an email into another mailbox too (JMAP: one email, several mailboxes).
    pub fn also_in(&self, id: &str, mailbox: &str) {
        let mut s = self.state.lock().unwrap();
        s.emails.get_mut(id).expect("email").mailboxes.insert(mailbox.to_string());
        Self::change(&mut s, id, Kind::Updated);
    }

    /// What a copy here needs to match the email (`matching::same_message`):
    /// its sender, Date and size.
    pub fn copy_fields(&self, id: &str) -> (String, i64, u32) {
        let s = self.state.lock().unwrap();
        let e = &s.emails[id];
        (String::from("sender@example.com"), crate::db::messages::parse_date_epoch(&e.date), e.raw.len() as u32)
    }

    pub fn move_to(&self, id: &str, mailbox: &str) {
        let mut s = self.state.lock().unwrap();
        s.emails.get_mut(id).expect("email").mailboxes = [mailbox.to_string()].into();
        Self::change(&mut s, id, Kind::Updated);
    }

    pub fn destroy(&self, id: &str) {
        let mut s = self.state.lock().unwrap();
        s.emails.remove(id);
        Self::change(&mut s, id, Kind::Destroyed);
    }

    /// The server forgets its change log: Email/changes answers
    /// `cannotCalculateChanges` for any state before now.
    pub fn forget_changes(&self) {
        let mut s = self.state.lock().unwrap();
        s.log.clear();
        s.log_from = s.state;
    }

    pub fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    fn email_json(id: &str, e: &FakeEmail, props: Option<&Vec<Value>>) -> Value {
        let all = json!({
            "id": id,
            "blobId": format!("blob-{id}"),
            "size": e.raw.len(),
            "receivedAt": e.received_at,
            "mailboxIds": e.mailboxes.iter().map(|m| (m.clone(), json!(true))).collect::<Map<_, _>>(),
            "keywords": e.keywords.iter().map(|k| (k.clone(), json!(true))).collect::<Map<_, _>>(),
            "messageId": e.message_id.as_ref().map(|m| json!([m])).unwrap_or(Value::Null),
            "header:Date": format!(" {}", e.date),
            "header:From": " Sender <sender@example.com>",
            "header:Subject": format!(" {}", e.subject),
        });
        match props {
            None => all,
            Some(p) => {
                let mut out = Map::new();
                out.insert("id".into(), json!(id));
                for k in p.iter().filter_map(Value::as_str) {
                    if let Some(v) = all.get(k) {
                        out.insert(k.to_string(), v.clone());
                    }
                }
                Value::Object(out)
            }
        }
    }

    /// Apply an Email/set-style patch (`mailboxIds/x`, `keywords/y`).
    fn patch(e: &mut FakeEmail, patch: &Value) {
        for (path, v) in patch.as_object().cloned().unwrap_or_default() {
            let on = v.as_bool() == Some(true);
            if let Some(m) = path.strip_prefix("mailboxIds/") {
                if on {
                    e.mailboxes.insert(m.to_string());
                } else {
                    e.mailboxes.remove(m);
                }
            } else if let Some(k) = path.strip_prefix("keywords/") {
                if on {
                    e.keywords.insert(k.to_string());
                } else {
                    e.keywords.remove(k);
                }
            }
        }
    }

    fn method(s: &mut JmapState, name: &str, a: &Value) -> (String, Value) {
        s.calls.push(name.to_string());
        let err = |t: &str| ("error".to_string(), json!({ "type": t }));
        match name {
            "Identity/get" => {
                let list: Vec<Value> = s.identities.iter().map(|(id, email)| json!({ "id": id, "email": email, "name": "" })).collect();
                (name.into(), json!({ "list": list, "state": "i1", "notFound": [] }))
            }
            "Email/import" => {
                let mut created = Map::new();
                let mut not_created = Map::new();
                for (cid, e) in a["emails"].as_object().cloned().unwrap_or_default() {
                    let Some(raw) = e["blobId"].as_str().and_then(|b| s.blobs.get(b)).cloned() else {
                        not_created.insert(cid, json!({ "type": "blobNotFound" }));
                        continue;
                    };
                    let id = format!("e{}", s.next_id);
                    s.next_id += 1;
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let header = |h: &str| {
                        text.lines()
                            .find(|l| l.len() > h.len() && l[..h.len()].eq_ignore_ascii_case(h) && l.as_bytes()[h.len()] == b':')
                            .map(|l| l[h.len() + 1..].trim().to_string())
                    };
                    let email = FakeEmail {
                        mailboxes: e["mailboxIds"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default(),
                        keywords: e["keywords"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default(),
                        received_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                        message_id: header("Message-ID").map(|m| m.trim_start_matches('<').trim_end_matches('>').to_string()),
                        date: header("Date").unwrap_or_default(),
                        subject: header("Subject").unwrap_or_default(),
                        raw,
                    };
                    s.emails.insert(id.clone(), email);
                    Self::change(s, &id, Kind::Created);
                    s.created.insert(cid.clone(), id.clone());
                    created.insert(cid, json!({ "id": id, "blobId": format!("blob-{id}") }));
                }
                (name.into(), json!({ "created": created, "notCreated": not_created, "newState": s.state.to_string() }))
            }
            "EmailSubmission/set" => {
                let mut created = Map::new();
                let mut not_created = Map::new();
                let mut done: Vec<(String, String)> = Vec::new();
                for (cid, sub) in a["create"].as_object().cloned().unwrap_or_default() {
                    let email_ref = sub["emailId"].as_str().unwrap_or("");
                    let email_id = email_ref.strip_prefix('#').and_then(|c| s.created.get(c).cloned()).unwrap_or_else(|| email_ref.to_string());
                    let identity_ok = sub["identityId"].as_str().is_some_and(|i| s.identities.iter().any(|(id, _)| id == i));
                    let refusal = if let Some(t) = s.refuse_submission.clone() {
                        Some(t)
                    } else if !s.emails.contains_key(&email_id) {
                        Some("invalidProperties".to_string())
                    } else if !identity_ok {
                        Some("forbiddenFrom".to_string())
                    } else {
                        None
                    };
                    if let Some(t) = refusal {
                        not_created.insert(cid, json!({ "type": t }));
                        continue;
                    }
                    let from = sub.pointer("/envelope/mailFrom/email").and_then(Value::as_str).unwrap_or("").to_string();
                    let rcpt: Vec<String> = sub
                        .pointer("/envelope/rcptTo")
                        .and_then(Value::as_array)
                        .map(|v| v.iter().filter_map(|r| r["email"].as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    s.sent.push((email_id.clone(), from, rcpt));
                    let sid = format!("sub{}", s.sent.len());
                    created.insert(cid.clone(), json!({ "id": sid }));
                    done.push((format!("#{cid}"), email_id));
                }
                for (r, email_id) in done {
                    if let Some(p) = a.get("onSuccessUpdateEmail").and_then(|u| u.get(&r)) {
                        if let Some(e) = s.emails.get_mut(&email_id) {
                            Self::patch(e, p);
                        }
                        Self::change(s, &email_id, Kind::Updated);
                    }
                    if a.get("onSuccessDestroyEmail").and_then(Value::as_array).is_some_and(|d| d.iter().any(|x| x.as_str() == Some(r.as_str()))) {
                        s.emails.remove(&email_id);
                        Self::change(s, &email_id, Kind::Destroyed);
                    }
                }
                (name.into(), json!({ "created": created, "notCreated": not_created, "newState": "x" }))
            }
            "Mailbox/get" => {
                let list: Vec<Value> = s.mailboxes.iter().map(|(id, n, p, r)| json!({ "id": id, "name": n, "parentId": p, "role": r })).collect();
                (name.into(), json!({ "list": list, "state": "m1", "notFound": [] }))
            }
            "Email/get" => {
                let ids: Vec<String> = a["ids"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                if ids.len() > 3 {
                    return err("requestTooLarge");
                }
                let props = a.get("properties").and_then(Value::as_array);
                let (mut list, mut missing) = (Vec::new(), Vec::new());
                for id in ids {
                    match s.emails.get(&id) {
                        Some(e) => list.push(Self::email_json(&id, e, props)),
                        None => missing.push(json!(id)),
                    }
                }
                (name.into(), json!({ "list": list, "notFound": missing, "state": s.state.to_string() }))
            }
            "Email/query" => {
                let f = &a["filter"];
                let mut found: Vec<(&String, &FakeEmail)> = s
                    .emails
                    .iter()
                    .filter(|(_, e)| f.get("inMailbox").and_then(Value::as_str).is_none_or(|m| e.mailboxes.contains(m)))
                    .filter(|(_, e)| f.get("after").and_then(Value::as_str).is_none_or(|d| e.received_at.as_str() >= d))
                    .filter(|(_, e)| f.get("before").and_then(Value::as_str).is_none_or(|d| e.received_at.as_str() < d))
                    .filter(|(_, e)| {
                        f.get("header").and_then(Value::as_array).is_none_or(|h| {
                            let want = h.get(1).and_then(Value::as_str).unwrap_or("");
                            e.message_id.as_ref().is_some_and(|m| format!("<{m}>").contains(want))
                        })
                    })
                    .collect();
                found.sort_by(|x, y| (x.1.received_at.as_str(), x.0).cmp(&(y.1.received_at.as_str(), y.0)));
                let total = found.len();
                let pos = a["position"].as_u64().unwrap_or(0) as usize;
                let limit = (a["limit"].as_u64().unwrap_or(100) as usize).min(s.page);
                let ids: Vec<&String> = found.iter().skip(pos).take(limit).map(|(id, _)| *id).collect();
                let mut answer = json!({ "ids": ids, "position": pos, "limit": limit, "queryState": format!("q{}", s.state) });
                if !s.omit_total {
                    answer["total"] = json!(total);
                }
                (name.into(), answer)
            }
            "Email/changes" => {
                let since: u64 = a["sinceState"].as_str().and_then(|x| x.parse().ok()).unwrap_or(0);
                if since < s.log_from {
                    return err("cannotCalculateChanges");
                }
                let max = a["maxChanges"].as_u64().unwrap_or(100) as usize;
                let entries: Vec<&(u64, String, Kind)> = s.log.iter().filter(|(st, _, _)| *st > since).collect();
                let page: Vec<&(u64, String, Kind)> = entries.iter().take(max).copied().collect();
                let new_state = page.last().map_or(s.state, |(st, _, _)| *st);
                let more = entries.len() > page.len();
                let pick = |k: Kind| -> Vec<String> {
                    let mut v: Vec<String> = page.iter().filter(|(_, _, kk)| *kk == k).map(|(_, id, _)| id.clone()).collect();
                    v.dedup();
                    v
                };
                let destroyed = pick(Kind::Destroyed);
                let created: Vec<String> = pick(Kind::Created).into_iter().filter(|i| !destroyed.contains(i)).collect();
                let updated: Vec<String> = pick(Kind::Updated).into_iter().filter(|i| !destroyed.contains(i) && !created.contains(i)).collect();
                (
                    name.into(),
                    json!({ "oldState": since.to_string(), "newState": new_state.to_string(), "hasMoreChanges": more,
                            "created": created, "updated": updated, "destroyed": destroyed }),
                )
            }
            "Email/set" => {
                let mut updated = Map::new();
                let mut not_updated = Map::new();
                for (id, patch) in a["update"].as_object().cloned().unwrap_or_default() {
                    let Some(e) = s.emails.get_mut(&id) else {
                        not_updated.insert(id, json!({ "type": "notFound" }));
                        continue;
                    };
                    Self::patch(e, &patch);
                    Self::change(s, &id, Kind::Updated);
                    updated.insert(id, Value::Null);
                }
                let mut destroyed = Vec::new();
                for id in a["destroy"].as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_str) {
                    if s.emails.remove(id).is_some() {
                        Self::change(s, id, Kind::Destroyed);
                        destroyed.push(json!(id));
                    }
                }
                (name.into(), json!({ "updated": updated, "notUpdated": not_updated, "destroyed": destroyed, "newState": s.state.to_string() }))
            }
            _ => err("unknownMethod"),
        }
    }
}

#[async_trait]
impl Transport for FakeJmap {
    async fn session(&self) -> Result<(String, Value), FetchError> {
        let mut v = json!({
            "capabilities": { CORE: { "maxObjectsInGet": 3, "maxCallsInRequest": 2 }, MAIL: {} },
            "accounts": { "acc1": { "name": "alice@example.com", "isPersonal": true } },
            "primaryAccounts": { MAIL: "acc1" },
            "apiUrl": "/jmap/api",
            "downloadUrl": "https://jmap.example.com/jmap/download/{accountId}/{blobId}/{name}?type={type}",
            "uploadUrl": "https://jmap.example.com/jmap/upload/{accountId}/",
            "eventSourceUrl": "https://jmap.example.com/jmap/eventsource?types={types}&closeafter={closeafter}&ping={ping}",
            "state": "s1",
        });
        if self.state.lock().unwrap().submission {
            v["capabilities"][SUBMISSION] = json!({ "maxDelayedSend": 0 });
            v["primaryAccounts"][SUBMISSION] = json!("acc1");
        }
        Ok((SESSION_URL.to_string(), v))
    }

    async fn upload(&self, url: &str, _content_type: &str, bytes: &[u8]) -> Result<Value, FetchError> {
        assert_eq!(url, "https://jmap.example.com/jmap/upload/acc1/");
        let mut s = self.state.lock().unwrap();
        let id = format!("up{}", s.blobs.len() + 1);
        s.blobs.insert(id.clone(), bytes.to_vec());
        Ok(json!({ "accountId": "acc1", "blobId": id, "type": "message/rfc822", "size": bytes.len() }))
    }

    async fn api(&self, url: &str, request: &Value) -> Result<Value, FetchError> {
        assert_eq!(url, "https://jmap.example.com/jmap/api");
        let mut s = self.state.lock().unwrap();
        s.created.clear();
        let using: Vec<&str> = request["using"].as_array().map(|u| u.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut responses = Vec::new();
        for c in request["methodCalls"].as_array().cloned().unwrap_or_default() {
            if c[1]["accountId"] != "acc1" {
                responses.push(json!(["error", { "type": "accountNotFound" }, c[2]]));
                continue;
            }
            // Sending's methods only with its capability, offered and used.
            let sending = c[0].as_str().is_some_and(|m| m.starts_with("Identity/") || m.starts_with("EmailSubmission/"));
            if sending && !(s.submission && using.contains(&SUBMISSION)) {
                responses.push(json!(["error", { "type": "unknownMethod" }, c[2]]));
                continue;
            }
            let (name, args) = Self::method(&mut s, c[0].as_str().unwrap_or(""), &c[1]);
            responses.push(json!([name, args, c[2]]));
        }
        let lost = s.lose_answer_to.as_deref().is_some_and(|m| request["methodCalls"].as_array().is_some_and(|c| c.iter().any(|c| c[0] == m)));
        if lost {
            let c = rave_mail::error::ConnectError::Timeout;
            return Err(FetchError::new(c.code(), &c.to_string()));
        }
        Ok(json!({ "methodResponses": responses, "sessionState": "s1" }))
    }

    /// Push as a server with EventSource does: the state at once when it
    /// is not the one known, else nothing until the wait is over.
    async fn wait_for_change(&self, _url: Option<&str>, _account: &str, known: Option<&str>, wait: std::time::Duration, wake: &tokio::sync::Notify) -> Option<String> {
        let now = self.state.lock().unwrap().state.to_string();
        if known != Some(now.as_str()) {
            return Some(now);
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = wake.notified() => {}
        }
        None
    }

    async fn download(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, FetchError> {
        let mut s = self.state.lock().unwrap();
        s.downloads += 1;
        let blob = url.split('/').nth(6).unwrap_or("");
        let id = blob.strip_prefix("blob-").unwrap_or("");
        let e = s.emails.get(id).ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server answered with an error").with_detail("HTTP 404"))?;
        Ok((e.raw.len() as u64 <= max).then(|| e.raw.clone()))
    }
}

#[async_trait]
impl RemoteConnector for FakeJmap {
    async fn connect(&self, login: &RemoteLogin) -> Result<Box<dyn RemoteSession>, FetchError> {
        let jmap = login.jmap.as_ref().expect("a JMAP login");
        if login.password != self.state.lock().unwrap().secret {
            return Err(FetchError::new(codes::AUTH_FAILED, "The other server rejected the login"));
        }
        let session = rave_mail::fetch::jmap_session::JmapSession::open(Arc::new(self.clone()), jmap.store.clone()).await?;
        Ok(Box::new(session))
    }

    async fn discover_jmap(&self, typed: &str, login: &RemoteLogin, _bearer: bool) -> Result<String, FetchError> {
        if !typed.starts_with("https://jmap.example.com/") {
            return Err(FetchError::new(codes::PROTOCOL, "No JMAP server answers at this address").with_detail("404"));
        }
        if login.password != self.state.lock().unwrap().secret {
            return Err(FetchError::new(codes::AUTH_FAILED, "The other server rejected the login"));
        }
        Ok(SESSION_URL.to_string())
    }

    async fn jmap_can_send(&self, login: &RemoteLogin) -> Result<(), FetchError> {
        self.check_login(login)?;
        rave_mail::fetch::jmap_submit::ready(self).await.map(|_| ())
    }

    async fn jmap_send(&self, login: &RemoteLogin, mail: &Outgoing<'_>) -> Result<Submitted, FetchError> {
        self.check_login(login)?;
        rave_mail::fetch::jmap_submit::submit(self, mail).await
    }
}

impl FakeJmap {
    fn check_login(&self, login: &RemoteLogin) -> Result<(), FetchError> {
        assert!(login.jmap.is_some(), "a JMAP login");
        if login.password != self.state.lock().unwrap().secret {
            return Err(FetchError::new(codes::AUTH_FAILED, "The other server rejected the login"));
        }
        Ok(())
    }
}

/// A service with `server` as the other accounts' server and the mock IMAP
/// client as the server here.
pub fn service(db: Arc<db::pool::DbPoolManager>, server: FakeJmap, lmtp: Option<LmtpTarget>) -> FetchService {
    FetchService::new(&[3u8; 32], db, Arc::new(server), Arc::new(crate::imap::client::mock::MockImapClient::new()), lmtp, false)
}
