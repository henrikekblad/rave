//! An in-memory JMAP server standing in for another account in tests (as
//! `fake.rs` does for IMAP): the session resource, Mailbox/get, Email/get,
//! Email/query, Email/changes, Email/set and downloads, with small limits so
//! paging and batching are exercised.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use super::remote::{RemoteConnector, RemoteLogin, RemoteSession};
use super::remote_jmap::{Transport, CORE, MAIL};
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

    fn method(s: &mut JmapState, name: &str, a: &Value) -> (String, Value) {
        s.calls.push(name.to_string());
        let err = |t: &str| ("error".to_string(), json!({ "type": t }));
        match name {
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
                (name.into(), json!({ "ids": ids, "position": pos, "total": total, "queryState": format!("q{}", s.state) }))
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
                    Self::change(s, &id, Kind::Updated);
                    updated.insert(id, Value::Null);
                }
                (name.into(), json!({ "updated": updated, "notUpdated": not_updated, "newState": s.state.to_string() }))
            }
            _ => err("unknownMethod"),
        }
    }
}

#[async_trait]
impl Transport for FakeJmap {
    async fn session(&self) -> Result<(String, Value), FetchError> {
        Ok((
            SESSION_URL.to_string(),
            json!({
                "capabilities": { CORE: { "maxObjectsInGet": 3, "maxCallsInRequest": 2 }, MAIL: {} },
                "accounts": { "acc1": { "name": "alice@example.com", "isPersonal": true } },
                "primaryAccounts": { MAIL: "acc1" },
                "apiUrl": "/jmap/api",
                "downloadUrl": "https://jmap.example.com/jmap/download/{accountId}/{blobId}/{name}?type={type}",
                "eventSourceUrl": "https://jmap.example.com/jmap/eventsource?types={types}&closeafter={closeafter}&ping={ping}",
                "state": "s1",
            }),
        ))
    }

    async fn api(&self, url: &str, request: &Value) -> Result<Value, FetchError> {
        assert_eq!(url, "https://jmap.example.com/jmap/api");
        let mut s = self.state.lock().unwrap();
        let mut responses = Vec::new();
        for c in request["methodCalls"].as_array().cloned().unwrap_or_default() {
            if c[1]["accountId"] != "acc1" {
                responses.push(json!(["error", { "type": "accountNotFound" }, c[2]]));
                continue;
            }
            let (name, args) = Self::method(&mut s, c[0].as_str().unwrap_or(""), &c[1]);
            responses.push(json!([name, args, c[2]]));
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
}

/// A service with `server` as the other accounts' server and the mock IMAP
/// client as the server here.
pub fn service(db: Arc<db::pool::DbPoolManager>, server: FakeJmap, lmtp: Option<LmtpTarget>) -> FetchService {
    FetchService::new(&[3u8; 32], db, Arc::new(server), Arc::new(crate::imap::client::mock::MockImapClient::new()), lmtp, false)
}
