//! Invitations Rave mails for its own calendars (`calendar::scheduling`)
//! through the router: what a save answers, the iTIP log behind the outbox,
//! "don't send this time" (saving and deleting), the guest limit, the organizer identity of a
//! calendar, and no mail at all in the demo.

use super::*;
use serde_json::{Value, json};

const USER: &str = "alice@example.com";

struct Env {
    t: TestEnv,
    app: Router,
}

fn env_with(change: impl FnOnce(&mut AppConfig)) -> Env {
    let t = TestEnv::builder(USER).config(change).build();
    let app = create_router(t.services.clone());
    Env { t, app }
}

fn env() -> Env {
    env_with(|_| {})
}

impl Env {
    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", "application/json");
        for (name, value) in self.t.auth_headers() {
            req = req.header(name, value);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn meeting(&self, guests: &[&str], extra: Value) -> (StatusCode, Value) {
        let mut body = json!({
            "title": "Planning",
            "start_time": "2027-03-01T09:00:00",
            "end_time": "2027-03-01T10:00:00",
            "attendees": serde_json::to_string(guests).unwrap(),
        });
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.call("POST", "/api/calendar/events", Some(body)).await
    }

    /// The outgoing iTIP log: (method, recipients, target).
    fn sent(&self) -> Vec<(String, i64, String)> {
        let conn = test_open_db(&self.t.data, &self.t.hash);
        conn.prepare("SELECT method, recipients, target FROM itip_log WHERE direction = 'out' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

#[tokio::test]
async fn saving_a_meeting_queues_invitations_and_says_so() {
    let e = env();
    let (status, v) = e.meeting(&["bob@example.com", "carol@example.com"], json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["invitations"]["status"], "queued", "{v}");
    assert_eq!(v["invitations"]["guests"], 2);
    assert_eq!(v["invitations"]["method"], "REQUEST");
    assert_eq!(v["invitations"]["from"], USER);
    assert_eq!(v["organizer"], USER, "the user organizes it now");
    assert_eq!(e.sent(), [("REQUEST".to_string(), 2, id.clone())]);

    // The guests and their answers are part of the event.
    let (_, got) = e.call("GET", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(got["guests"], json!([{ "email": "bob@example.com", "partstat": "NEEDS-ACTION" }, { "email": "carol@example.com", "partstat": "NEEDS-ACTION" }]));

    // A new title: an update; "don't send this time": nothing.
    let (status, v) = e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "title": "Planning 2027" }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "queued");
    let (_, v) = e.call("PUT", &format!("/api/calendar/events/{id}?quiet=true"), Some(json!({ "title": "Planning 2028" }))).await;
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert_eq!(e.sent().len(), 2);

    // Deleted: the guests get a cancellation.
    let (status, _) = e.call("DELETE", &format!("/api/calendar/events/{id}"), None).await;
    assert!(status.is_success());
    assert_eq!(e.sent().last().unwrap().0, "CANCEL");
}

#[tokio::test]
async fn an_event_without_guests_sends_nothing_and_says_nothing() {
    let e = env();
    let (status, v) = e.meeting(&[], json!({})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(v.get("invitations").is_none(), "{v}");
    assert!(e.sent().is_empty());
}

#[tokio::test]
async fn dont_send_keeps_the_meeting_but_mails_nobody() {
    let e = env();
    let (status, v) = e.meeting(&["bob@example.com"], json!({ "quiet": true })).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(v["invitations"]["status"], "skipped");
    assert!(e.sent().is_empty());
}

#[tokio::test]
async fn deleting_without_emailing_the_guests_queues_no_cancellation() {
    let e = env();
    let (_, v) = e.meeting(&["bob@example.com"], json!({})).await;
    let id = v["id"].as_str().unwrap().to_string();
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{id}?quiet=true"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "deleted");
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert_eq!(e.sent(), [("REQUEST".to_string(), 1, id.clone())], "only the invitation");
    let (status, _) = e.call("GET", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the event is gone all the same");

    // Emailing them (the default): a cancellation in the outbox.
    let (_, v) = e.meeting(&["bob@example.com", "carol@example.com"], json!({})).await;
    let id = v["id"].as_str().unwrap().to_string();
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((v["invitations"]["status"].as_str(), v["invitations"]["method"].as_str()), (Some("queued"), Some("CANCEL")), "{v}");
    assert_eq!(e.sent().last().unwrap(), &("CANCEL".to_string(), 2, id));
}

#[tokio::test]
async fn deleting_an_occurrence_or_a_series_can_skip_the_cancellation() {
    let e = env();
    let (status, v) = e.meeting(&["bob@example.com"], json!({ "recurrence_rule": "FREQ=DAILY;COUNT=5" })).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let master = v["id"].as_str().unwrap().to_string();
    let occurrence = |day: u32| crate::db::calendar::occurrence_id(&master, &format!("2027-03-0{day}T09:00:00"));
    let methods = |e: &Env| e.sent().into_iter().map(|(m, _, _)| m).collect::<Vec<_>>();
    assert_eq!(methods(&e), ["REQUEST"]);

    // One occurrence, quietly: nothing; then another, told: a cancellation.
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{}?scope=this&quiet=true", occurrence(2)), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert_eq!(methods(&e), ["REQUEST"]);
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{}?scope=this", occurrence(3)), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "queued", "{v}");
    assert_eq!(methods(&e), ["REQUEST", "CANCEL"]);

    // The whole series, quietly: nothing more.
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{}?scope=all&quiet=true", occurrence(4)), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert_eq!(methods(&e), ["REQUEST", "CANCEL"]);
    let (status, _) = e.call("GET", &format!("/api/calendar/events/{master}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A series deleted with its guests told: a cancellation of the whole of it.
    let (_, v) = e.meeting(&["bob@example.com"], json!({ "recurrence_rule": "FREQ=WEEKLY;COUNT=3" })).await;
    let master = v["id"].as_str().unwrap().to_string();
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{master}?scope=all"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(e.sent().last().unwrap(), &("CANCEL".to_string(), 1, master));
}

#[tokio::test]
async fn more_than_a_hundred_guests_is_refused() {
    let e = env();
    let many: Vec<String> = (0..=crate::calendar::scheduling::MAX_GUESTS).map(|i| format!("guest{i}@example.com")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let (status, v) = e.meeting(&many, json!({})).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("CALENDAR_TOO_MANY_GUESTS")), "{v}");
    assert!(e.sent().is_empty());
}

#[tokio::test]
async fn a_uid_that_cannot_be_an_icalendar_line_is_refused() {
    let e = env();
    for bad in ["two\r\nATTENDEE:mailto:eve@example.com".to_string(), "x".repeat(256)] {
        let (status, v) = e.meeting(&["bob@example.com"], json!({ "source_uid": bad })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    assert!(e.sent().is_empty());
    let (status, v) = e.meeting(&["bob@example.com"], json!({ "source_uid": "meeting-1@example.com" })).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
}

#[tokio::test]
async fn the_demo_never_mails_guests() {
    let e = env_with(|c| c.demo.mode = true);
    let (status, v) = e.meeting(&["bob@example.com"], json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!((v["invitations"]["status"].as_str(), v["invitations"]["code"].as_str()), (Some("refused"), Some("CALENDAR_INVITES_DEMO")));
    assert!(e.sent().is_empty());
    let (_, info) = e.call("GET", "/api/calendar/scheduling", None).await;
    assert_eq!(info["demo"], true);
}

#[tokio::test]
async fn a_calendar_sends_as_its_organizer_identity() {
    let e = env();
    let work = {
        let conn = test_open_db(&e.t.data, &e.t.hash);
        conn.execute("INSERT INTO identities (display_name, email) VALUES ('Alice', 'alice@work.example')", []).unwrap();
        conn.last_insert_rowid()
    };
    let (status, info) = e.call("GET", "/api/calendar/scheduling?calendar=1", None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!((info["by"].as_str(), info["from"]["email"].as_str()), (Some("rave"), Some(USER)));
    assert_eq!(info["limits"], json!({ "per_hour": 200, "per_day": 1000, "guests": 100 }));

    let (status, v) = e.call("PUT", "/api/calendar/calendars/1", Some(json!({ "organizer_identity_id": work }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["organizer_identity_id"], work);
    let (_, info) = e.call("GET", "/api/calendar/scheduling?calendar=1", None).await;
    assert_eq!(info["from"]["email"], "alice@work.example");
    let (_, v) = e.meeting(&["bob@example.com"], json!({})).await;
    assert_eq!(v["invitations"]["from"], "alice@work.example");
    assert_eq!(v["organizer"], "alice@work.example");

    let (status, v) = e.call("PUT", "/api/calendar/calendars/1", Some(json!({ "organizer_identity_id": 999 }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("CALENDAR_ORGANIZER_INVALID")));
}

// ---------------------------------------------------------------------------
// Updates held back while a meeting is dragged (#270, `scheduling::deferred`)
// ---------------------------------------------------------------------------

impl Env {
    /// The outgoing iTIP log's outcomes, in order.
    fn outcomes(&self) -> Vec<String> {
        let conn = test_open_db(&self.t.data, &self.t.hash);
        conn.prepare("SELECT outcome FROM itip_log WHERE direction = 'out' ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Outbox entries not yet due: (id, calendar part).
    fn waiting(&self) -> Vec<(String, String)> {
        let conn = test_open_db(&self.t.data, &self.t.hash);
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        conn.prepare("SELECT id, calendar FROM outbox WHERE state = 'scheduled' AND send_after > ?1 ORDER BY rowid")
            .unwrap()
            .query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn guest_status(&self, id: &str) -> Option<String> {
        let conn = test_open_db(&self.t.data, &self.t.hash);
        conn.query_row("SELECT guest_status FROM calendar_events WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    /// Dragged to `start`–`end` (local times of 2027-03-01).
    async fn drag(&self, id: &str, start: &str, end: &str) -> Value {
        let body = json!({ "start_time": format!("2027-03-01T{start}:00"), "end_time": format!("2027-03-01T{end}:00") });
        let (status, v) = self.call("PUT", &format!("/api/calendar/events/{id}?defer=true"), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }
}

async fn invited_meeting(e: &Env) -> String {
    let (_, v) = e.meeting(&["bob@example.com", "carol@example.com"], json!({})).await;
    assert_eq!(v["invitations"]["status"], "queued", "{v}");
    v["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn dragging_a_meeting_again_and_again_sends_its_guests_one_update_with_the_last_time() {
    let e = env();
    let id = invited_meeting(&e).await;
    let before = chrono::Utc::now().timestamp();

    let v = e.drag(&id, "10:00", "11:00").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    assert_eq!(v["invitations"]["guests"], 2);
    let first = v["invitations"]["outbox"][0].as_str().unwrap().to_string();
    let due = v["invitations"]["due"].as_i64().unwrap();
    assert!(due >= before + crate::calendar::scheduling::deferred::DEFER_SECS, "a minute from now: {due}");

    let v = e.drag(&id, "10:15", "11:15").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    let v = e.drag(&id, "10:30", "11:45").await;
    let last = v["invitations"]["outbox"][0].as_str().unwrap().to_string();
    assert_ne!(first, last);

    // One update waits, with the final time; the earlier ones were replaced.
    let waiting = e.waiting();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].0, last);
    assert!(waiting[0].1.contains("METHOD:REQUEST") && waiting[0].1.contains("T103000"), "{}", waiting[0].1);
    assert_eq!(e.outcomes(), ["queued", "superseded", "superseded", "queued"]);
}

#[tokio::test]
async fn dragging_a_meeting_back_before_its_update_went_sends_nothing_and_keeps_the_answers() {
    let e = env();
    let id = invited_meeting(&e).await;
    // Bob has accepted.
    let answered = r#"{"bob@example.com":{"partstat":"ACCEPTED","sent":0},"carol@example.com":{"partstat":"NEEDS-ACTION","sent":0}}"#;
    test_open_db(&e.t.data, &e.t.hash).execute("UPDATE calendar_events SET guest_status = ?2 WHERE id = ?1", rusqlite::params![id, answered]).unwrap();

    let v = e.drag(&id, "10:00", "11:00").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    let v = e.drag(&id, "11:00", "12:00").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    // Back where the guests have it (an Undo): nothing waits, nothing goes.
    let v = e.drag(&id, "09:00", "10:00").await;
    assert_eq!(v["invitations"]["status"], "withdrawn", "{v}");
    assert!(e.waiting().is_empty());
    assert_eq!(e.outcomes(), ["queued", "superseded", "superseded"]);
    // Nobody was asked again: Bob's answer stands.
    let stored: Value = serde_json::from_str(&e.guest_status(&id).unwrap()).unwrap();
    assert_eq!(stored["bob@example.com"]["partstat"], "ACCEPTED", "{stored}");

    // Moved again later: a new update waits.
    let v = e.drag(&id, "13:00", "14:00").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    assert_eq!(e.waiting().len(), 1);
}

#[tokio::test]
async fn send_now_sends_a_held_back_update_at_once() {
    let e = env();
    let id = invited_meeting(&e).await;
    let v = e.drag(&id, "10:00", "11:00").await;
    let held = v["invitations"]["outbox"][0].as_str().unwrap().to_string();
    let (status, v) = e.call("POST", &format!("/api/outbox/{held}/send-now"), Some(json!({}))).await;
    assert!(status.is_success(), "{v}");
    assert!(e.waiting().is_empty(), "due now");

    // A later drag no longer replaces it (it has gone): a new one waits.
    let v = e.drag(&id, "10:30", "11:30").await;
    assert_eq!(v["invitations"]["status"], "deferred", "{v}");
    assert_eq!(e.outcomes(), ["queued", "queued", "queued"]);
    assert_eq!(e.waiting().len(), 1);
}

#[tokio::test]
async fn a_change_saved_in_the_form_replaces_the_update_held_back() {
    let e = env();
    let id = invited_meeting(&e).await;
    e.drag(&id, "10:00", "11:00").await;
    let (_, v) = e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "title": "Planning, moved" }))).await;
    assert_eq!(v["invitations"]["status"], "queued", "{v}");
    assert!(e.waiting().is_empty());
    assert_eq!(e.outcomes(), ["queued", "superseded", "queued"]);
}

#[tokio::test]
async fn dragging_without_telling_the_guests_holds_nothing_back() {
    let e = env();
    let id = invited_meeting(&e).await;
    let body = json!({ "start_time": "2027-03-01T10:00:00", "end_time": "2027-03-01T11:00:00" });
    let (_, v) = e.call("PUT", &format!("/api/calendar/events/{id}?defer=true&quiet=true"), Some(body)).await;
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert!(e.waiting().is_empty());
}

#[tokio::test]
async fn deleting_or_changing_a_dragged_meeting_without_telling_the_guests_withdraws_its_update() {
    let e = env();
    let id = invited_meeting(&e).await;
    e.drag(&id, "10:00", "11:00").await;
    assert_eq!(e.waiting().len(), 1);
    // Deleted with "send cancellation" unticked: the move is not sent after the minute.
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{id}?quiet=true"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert!(e.waiting().is_empty(), "{:?}", e.waiting());
    assert_eq!(e.outcomes(), ["queued", "superseded"]);

    // Changed in the form without telling them: the same.
    let id = invited_meeting(&e).await;
    e.drag(&id, "10:00", "11:00").await;
    let (_, v) = e.call("PUT", &format!("/api/calendar/events/{id}?quiet=true"), Some(json!({ "title": "Planning, quietly" }))).await;
    assert_eq!(v["invitations"]["status"], "skipped", "{v}");
    assert!(e.waiting().is_empty());
    // Their answers stand: nothing new reached them.
    let stored: Value = serde_json::from_str(&e.guest_status(&id).unwrap()).unwrap();
    assert_eq!(stored["bob@example.com"]["sent"], 0, "{stored}");
}

#[tokio::test]
async fn deleting_a_dragged_meeting_whose_cancellation_is_refused_still_withdraws_its_update() {
    let e = env();
    let id = invited_meeting(&e).await;
    e.drag(&id, "10:00", "11:00").await;
    // Over the hourly limit: the cancellation is refused, the event is gone all the same.
    let conn = test_open_db(&e.t.data, &e.t.hash);
    conn.execute(
        "INSERT INTO itip_log (at, direction, method, ical_uid, recurrence_id, sequence, message_id, peer, recipients, target, outcome)
         VALUES (?1, 'out', 'REQUEST', 'x@example.com', '', 0, 'x', 'x@example.com', 10000, 'x', 'queued')",
        [chrono::Utc::now().timestamp()],
    )
    .unwrap();
    let (status, v) = e.call("DELETE", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["invitations"]["status"], "refused", "{v}");
    assert!(e.waiting().is_empty(), "{:?}", e.waiting());
}
