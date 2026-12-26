//! A mock mautrix bridge (its provisioning API, bridgev2) for the tests of
//! `bridges` and `rooms` here and of the server's chat (feature
//! `test-support`). No real bridge is contacted.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

pub const SECRET: &str = "test-secret";
pub const ALICE: &str = "@alice:chat.example.com";

pub fn bridges_json(url: &str) -> String {
    json!([{
        "id": "whatsapp", "name": "WhatsApp", "provisioning_url": url, "shared_secret": SECRET,
        "bot_mxid": "@whatsappbot:chat.example.com", "ghost_prefix": "@whatsapp_",
    }])
    .to_string()
}

/// What the mock bridge saw and how it behaves.
#[derive(Default)]
pub struct Mock {
    /// display_and_wait calls answered so far.
    pub waits: AtomicUsize,
    /// Long polls the client dropped before an answer.
    pub dropped: AtomicUsize,
    pub cancels: AtomicUsize,
    pub logouts: Mutex<Vec<String>>,
    pub inputs: Mutex<Vec<Value>>,
    /// create_group calls: (type, login_id, body).
    pub groups: Mutex<Vec<(String, Option<String>, Value)>>,
    /// Answer the long poll after this long (refresh), this many times,
    /// then hang.
    pub refreshes: usize,
    pub refresh_after: Duration,
    /// After the refreshes, end the login with an error instead of hanging.
    pub fail: bool,
}

#[derive(Deserialize)]
struct UserQ {
    user_id: String,
}

#[derive(Deserialize)]
struct DmQ {
    user_id: String,
    login_id: Option<String>,
}

fn authorised(h: &HeaderMap, q: &UserQ) -> Result<(), (StatusCode, Json<Value>)> {
    let ok = h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {SECRET}"));
    if !ok {
        return Err((StatusCode::UNAUTHORIZED, Json(json!({"errcode": "M_UNKNOWN_TOKEN", "error": "bad secret"}))));
    }
    if q.user_id != ALICE {
        return Err((StatusCode::FORBIDDEN, Json(json!({"errcode": "M_FORBIDDEN", "error": "user"}))));
    }
    Ok(())
}

struct DropGuard(Arc<Mock>, bool);
impl Drop for DropGuard {
    fn drop(&mut self) {
        if !self.1 {
            self.0.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn qr(n: usize) -> Value {
    json!({"login_id": "L1", "type": "display_and_wait", "step_id": "fi.mau.whatsapp.login.qr",
           "display_and_wait": {"type": "qr", "data": format!("qr-{n}")}})
}

pub async fn mock(m: Arc<Mock>) -> String {
    let app = Router::new()
        .route("/_matrix/provision/v3/whoami", get(|h: HeaderMap, Query(q): Query<UserQ>| async move {
            authorised(&h, &q)?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({"logins": [{"id": "46700000000", "name": "+46 70 000 00 00", "state": {"state_event": "CONNECTED"}}]})))
        }))
        .route("/_matrix/provision/v3/login/flows", get(|h: HeaderMap, Query(q): Query<UserQ>| async move {
            authorised(&h, &q)?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({"flows": [{"id": "qr", "name": "QR"}, {"id": "phone", "name": "Pairing code"}]})))
        }))
        .route("/_matrix/provision/v3/login/start/{flow}", post(|h: HeaderMap, Query(q): Query<UserQ>, Path(flow): Path<String>| async move {
            authorised(&h, &q)?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(match flow.as_str() {
                "qr" => qr(0),
                "phone" => json!({"login_id": "L2", "type": "user_input", "step_id": "fi.mau.whatsapp.login.phone",
                                  "user_input": {"fields": [{"type": "phone_number", "id": "phone_number"}]}}),
                _ => return Err((StatusCode::NOT_FOUND, Json(json!({"errcode": "M_NOT_FOUND", "error": "no such flow"})))),
            }))
        }))
        .route("/_matrix/provision/v3/login/step/{login}/{step}/{kind}", post(
            |State(m): State<Arc<Mock>>, h: HeaderMap, Query(q): Query<UserQ>, Path((login, _step, kind)): Path<(String, String, String)>, body: Option<Json<Value>>| async move {
                authorised(&h, &q)?;
                match kind.as_str() {
                    "display_and_wait" => {
                        let mut guard = DropGuard(m.clone(), false);
                        let n = m.waits.load(Ordering::SeqCst);
                        if n >= m.refreshes && m.fail {
                            guard.1 = true;
                            return Err((StatusCode::BAD_REQUEST, Json(json!({"errcode": "FI.MAU.LOGIN_TIMEOUT", "error": "timed out"}))));
                        }
                        if n >= m.refreshes {
                            // Hang until the client gives up.
                            std::future::pending::<()>().await;
                        }
                        tokio::time::sleep(m.refresh_after).await;
                        guard.1 = true;
                        let n = m.waits.fetch_add(1, Ordering::SeqCst) + 1;
                        if login == "L2" {
                            return Ok(Json(json!({"login_id": "L2", "type": "complete", "step_id": "done", "complete": {"user_login_id": "46700000000"}})));
                        }
                        Ok(Json(qr(n)))
                    }
                    "user_input" => {
                        let b = body.map(|b| b.0).unwrap_or_default();
                        m.inputs.lock().unwrap().push(b.clone());
                        if b["phone_number"] == "bad" {
                            return Err((StatusCode::BAD_REQUEST, Json(json!({"errcode": "FI.MAU.BAD_PHONE", "error": "bad number"}))));
                        }
                        Ok(Json(json!({"login_id": "L2", "type": "display_and_wait", "step_id": "fi.mau.whatsapp.login.code",
                                       "display_and_wait": {"type": "code", "data": "ABCD-EFGH"}})))
                    }
                    _ => Err((StatusCode::BAD_REQUEST, Json(json!({"errcode": "M_BAD_JSON", "error": "kind"})))),
                }
            }))
        .route("/_matrix/provision/v3/login/cancel/{login}", post(|State(m): State<Arc<Mock>>, h: HeaderMap, Query(q): Query<UserQ>| async move {
            authorised(&h, &q)?;
            m.cancels.fetch_add(1, Ordering::SeqCst);
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({})))
        }))
        .route("/_matrix/provision/v3/create_dm/{identifier}", post(|h: HeaderMap, Query(q): Query<DmQ>, Path(identifier): Path<String>| async move {
            authorised(&h, &UserQ { user_id: q.user_id })?;
            if identifier != "@whatsapp_46700000002:chat.example.com" {
                return Err((StatusCode::NOT_FOUND, Json(json!({"errcode": "M_NOT_FOUND", "error": "Identifier not found"}))));
            }
            Ok((StatusCode::CREATED, Json(json!({"id": "46700000002", "mxid": identifier, "dm_room_mxid": "!dm:chat.example.com", "login": q.login_id}))))
        }))
        .route("/_matrix/provision/v3/capabilities", get(|h: HeaderMap, Query(q): Query<UserQ>| async move {
            authorised(&h, &q)?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({
                "resolve_identifier": {"create_dm": true, "lookup_phone": true, "contact_list": true, "search": false},
                "group_creation": {"group": {"type_description": "group", "participants": {"allowed": true, "required": true, "min_length": 1, "max_length": 255}, "name": {"allowed": true}}}
            })))
        }))
        .route("/_matrix/provision/v3/contacts", get(|h: HeaderMap, Query(q): Query<DmQ>| async move {
            authorised(&h, &UserQ { user_id: q.user_id })?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({"contacts": [
                {"id": "46700000002", "name": "Bo Example", "identifiers": ["tel:+46700000002"], "mxid": "@whatsapp_46700000002:chat.example.com"},
                {"id": "46700000003", "name": "Cy Example", "identifiers": ["tel:+46700000003"], "login": q.login_id}
            ]})))
        }))
        .route("/_matrix/provision/v3/search_users", post(|h: HeaderMap, Query(q): Query<DmQ>, Json(b): Json<Value>| async move {
            authorised(&h, &UserQ { user_id: q.user_id })?;
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({"results": [{"id": "u1", "name": format!("found {}", b["query"].as_str().unwrap_or_default())}]})))
        }))
        .route("/_matrix/provision/v3/resolve_identifier/{identifier}", get(|h: HeaderMap, Query(q): Query<DmQ>, Path(identifier): Path<String>| async move {
            authorised(&h, &UserQ { user_id: q.user_id })?;
            if identifier != "+46700000004" {
                return Err((StatusCode::NOT_FOUND, Json(json!({"errcode": "M_NOT_FOUND", "error": "Identifier not found"}))));
            }
            Ok(Json(json!({"id": "46700000004", "name": "Di Example", "mxid": "@whatsapp_46700000004:chat.example.com"})))
        }))
        .route("/_matrix/provision/v3/create_group/{kind}", post(|State(m): State<Arc<Mock>>, h: HeaderMap, Query(q): Query<DmQ>, Path(kind): Path<String>, Json(b): Json<Value>| async move {
            authorised(&h, &UserQ { user_id: q.user_id })?;
            if kind != "group" {
                return Err((StatusCode::BAD_REQUEST, Json(json!({"errcode": "M_UNRECOGNIZED", "error": "Unrecognized group type"}))));
            }
            m.groups.lock().unwrap().push((kind, q.login_id, b));
            Ok(Json(json!({"id": "g1", "mxid": "!group:chat.example.com"})))
        }))
        .route("/_matrix/provision/v3/logout/{id}", post(|State(m): State<Arc<Mock>>, h: HeaderMap, Query(q): Query<UserQ>, Path(id): Path<String>| async move {
            authorised(&h, &q)?;
            m.logouts.lock().unwrap().push(id);
            Ok::<_, (StatusCode, Json<Value>)>(Json(json!({})))
        }))
        .with_state(m);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}
