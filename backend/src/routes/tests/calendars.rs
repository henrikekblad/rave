//! Rave's own calendars (`routes::calendar`, V155) through the router: the
//! default calendar every user has, making, renaming, recolouring and
//! deleting others, events in them and moved between them, the import into
//! a chosen one, the realtime `CalendarChanged`, and that a user never
//! reaches another user's calendars.

use super::*;
use serde_json::{Value, json};

const USER: &str = "alice@example.com";

/// The common `TestEnv` with this file's helpers.
struct Env(TestEnv);

impl std::ops::Deref for Env {
    type Target = TestEnv;
    fn deref(&self) -> &TestEnv {
        &self.0
    }
}

fn env() -> Env {
    Env(TestEnv::builder(USER).build())
}

impl Env {
    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.json(method, uri, body).await
    }

    async fn calendars(&self) -> Vec<Value> {
        let (status, v) = self.call("GET", "/api/calendar/calendars", None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["own"].as_array().unwrap().clone()
    }

    async fn new_calendar(&self, name: &str, color: &str) -> i64 {
        let (status, v) = self.call("POST", "/api/calendar/calendars", Some(json!({ "name": name, "color": color }))).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn new_event(&self, title: &str, calendar: Option<i64>) -> Value {
        let (status, v) = self
            .call(
                "POST",
                "/api/calendar/events",
                Some(json!({ "title": title, "start_time": "2027-03-01T09:00:00", "end_time": "2027-03-01T10:00:00", "calendar": calendar })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v
    }

    async fn events(&self) -> Vec<Value> {
        let (status, v) = self.call("GET", "/api/calendar/events?start=2027-03-01T00:00:00&end=2027-03-02T00:00:00", None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["events"].as_array().unwrap().clone()
    }
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn every_user_has_a_default_calendar_their_events_are_in() {
    let e = env();
    let cals = e.calendars().await;
    assert_eq!(cals.len(), 1);
    assert_eq!((cals[0]["id"].as_i64(), cals[0]["name"].as_str(), cals[0]["color"].as_str()), (Some(1), Some(""), Some("blue")));
    assert_eq!((cals[0]["default"].as_bool(), cals[0]["members"].as_i64()), (Some(true), Some(0)));
    let (_, v) = e.call("GET", "/api/calendar/calendars", None).await;
    assert_eq!(v["shared_with_me"], json!([]));

    // Created as before (no calendar given): in the default, looking as before.
    let ev = e.new_event("Dentist", None).await;
    assert_eq!(ev["calendar_id"], 1);
    assert_eq!(ev["color"], "blue");
    let (status, got) = e.call("GET", &format!("/api/calendar/events/{}", ev["id"].as_str().unwrap()), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(got["calendar_id"], 1);
}

#[tokio::test]
async fn calendars_are_made_changed_and_deleted_with_their_events() {
    let e = env();
    let family = e.new_calendar("Family", "green").await;
    let (status, v) = e.call("PUT", &format!("/api/calendar/calendars/{family}"), Some(json!({ "name": "Home", "color": "teal" }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((v["name"].as_str(), v["color"].as_str()), (Some("Home"), Some("teal")));
    let (status, v) = e.call("PUT", &format!("/api/calendar/calendars/{family}"), Some(json!({ "name": " " }))).await;
    assert_eq!((status, code(&v)), (StatusCode::BAD_REQUEST, "CALENDAR_NAME_INVALID"));
    let (status, v) = e.call("POST", "/api/calendar/calendars", Some(json!({ "name": "Bad", "color": "#123456" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");

    // Events go where they are put and take the calendar's colour.
    let mine = e.new_event("Mine", None).await;
    let home = e.new_event("Practice", Some(family)).await;
    assert_eq!((home["calendar_id"].as_i64(), home["color"].as_str()), (Some(family), Some("teal")));
    let (status, v) = e
        .call("POST", "/api/calendar/events", Some(json!({ "title": "Nowhere", "start_time": "2027-03-01T09:00:00", "end_time": "2027-03-01T10:00:00", "calendar": 999 })))
        .await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "CALENDAR_NOT_FOUND"));
    let mut listed: Vec<(String, i64)> =
        e.events().await.iter().map(|v| (v["title"].as_str().unwrap().to_string(), v["calendar_id"].as_i64().unwrap())).collect();
    listed.sort();
    assert_eq!(listed, [("Mine".to_string(), 1), ("Practice".to_string(), family)]);
    // The quick list hides them by their own calendar's key.
    let keys: Vec<Value> = e.events().await.iter().map(|v| v["calendars"].clone()).collect();
    assert!(keys.contains(&json!([format!("rave:{family}")])) && keys.contains(&json!(["rave:1"])), "{keys:?}");

    // Moved to the default and back, with a change at the same time.
    let id = home["id"].as_str().unwrap();
    let (status, v) = e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "calendar_id": 1, "title": "Practice!" }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((v["calendar_id"].as_i64(), v["title"].as_str(), v["color"].as_str()), (Some(1), Some("Practice!"), Some("blue")));
    let (status, v) = e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "calendar_id": 999 }))).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "CALENDAR_NOT_FOUND"));
    let (status, _) = e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "calendar_id": family }))).await;
    assert_eq!(status, StatusCode::OK);

    // The default cannot be deleted; another goes with its events.
    let (status, v) = e.call("DELETE", "/api/calendar/calendars/1", None).await;
    assert_eq!((status, code(&v)), (StatusCode::CONFLICT, "CALENDAR_IS_DEFAULT"));
    let (status, v) = e.call("DELETE", &format!("/api/calendar/calendars/{family}"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["events"], 1);
    let (status, v) = e.call("DELETE", &format!("/api/calendar/calendars/{family}"), None).await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "CALENDAR_NOT_FOUND"));
    let left: Vec<String> = e.events().await.iter().map(|v| v["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(left, [mine["id"].as_str().unwrap()]);
    assert_eq!(e.calendars().await.len(), 1);

    // Another becomes the default; the old default can then go.
    let work = e.new_calendar("Work", "red").await;
    let (status, v) = e.call("PUT", &format!("/api/calendar/calendars/{work}"), Some(json!({ "default": true }))).await;
    assert_eq!((status, v["default"].as_bool()), (StatusCode::OK, Some(true)));
    assert_eq!(e.new_event("New", None).await["calendar_id"].as_i64(), Some(work));
    let (status, _) = e.call("DELETE", "/api/calendar/calendars/1", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_user_never_reaches_another_users_calendars() {
    let e = env();
    let family = e.new_calendar("Family", "green").await;
    let secret = e.new_event("Secret", Some(family)).await;
    let (bob, _) = e.add_user("bob@example.com");

    let (_, v) = e.json_as(&bob, "GET", "/api/calendar/calendars", None).await;
    let bobs: Vec<i64> = v["own"].as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect();
    assert_eq!(bobs, [1], "only his own default");
    for (method, body) in [("PUT", Some(json!({ "name": "Mine now" }))), ("DELETE", None)] {
        let (status, v) = e.json_as(&bob, method, &format!("/api/calendar/calendars/{family}"), body).await;
        assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "CALENDAR_NOT_FOUND"), "{method}");
    }
    let (status, v) = e
        .json_as(&bob, "POST", "/api/calendar/events", Some(json!({ "title": "Planted", "start_time": "2027-03-01T09:00:00", "end_time": "2027-03-01T10:00:00", "calendar": family })))
        .await;
    assert_eq!((status, code(&v)), (StatusCode::NOT_FOUND, "CALENDAR_NOT_FOUND"));
    let id = secret["id"].as_str().unwrap();
    let (status, _) = e.json_as(&bob, "GET", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = e.json_as(&bob, "PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "calendar_id": 1 }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // His own default calendar has his id 1 too: deleting it is refused as his default.
    let (status, v) = e.json_as(&bob, "DELETE", "/api/calendar/calendars/1", None).await;
    assert_eq!((status, code(&v)), (StatusCode::CONFLICT, "CALENDAR_IS_DEFAULT"));

    let cals = e.calendars().await;
    assert_eq!(cals.iter().find(|c| c["id"] == family).unwrap()["name"], "Family", "untouched");
    assert_eq!(e.events().await.len(), 1);
}

#[tokio::test]
async fn ics_is_imported_into_the_chosen_calendar() {
    let e = env();
    let family = e.new_calendar("Family", "green").await;
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\nUID:cup-1@example.com\r\nDTSTART:20270301T120000Z\r\n\
               DTEND:20270301T130000Z\r\nSUMMARY:Cup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let post = |query: String| {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/calendar/events/import-ics{query}"))
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", "text/calendar");
        let req = auth_headers(&e.auth.0, &e.auth.1, &e.auth.2).into_iter().fold(req, |r, (n, v)| r.header(n, v));
        e.app().oneshot(req.body(Body::from(ics)).unwrap())
    };
    let res = post("?calendar=999".into()).await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = post(format!("?calendar={family}")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(v["created"], 1);
    assert_eq!(v["events"][0]["calendar_id"].as_i64(), Some(family));
    // Again: already there (by its UID), wherever it is.
    let res = post(String::new()).await.unwrap();
    let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!((v["created"].as_i64(), v["skipped"].as_i64()), (Some(0), Some(1)));
}

/// A repeating event's extra and removed dates (RDATE, EXDATE) and changed
/// occurrences come along in an import, as a published file (METHOD) has them.
#[tokio::test]
async fn ics_import_keeps_extra_and_removed_dates() {
    let e = env();
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nMETHOD:PUBLISH\r\n\
               BEGIN:VEVENT\r\nUID:clinic@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Clinic\r\n\
               DTSTART;TZID=Europe/Stockholm:20270301T090000\r\nDTEND;TZID=Europe/Stockholm:20270301T100000\r\n\
               RRULE:FREQ=DAILY;COUNT=3\r\nEXDATE;TZID=Europe/Stockholm:20270302T090000\r\nRDATE;TZID=Europe/Stockholm:20270310T140000\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:clinic@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Clinic (late)\r\n\
               RECURRENCE-ID;TZID=Europe/Stockholm:20270303T090000\r\n\
               DTSTART;TZID=Europe/Stockholm:20270303T110000\r\nDTEND;TZID=Europe/Stockholm:20270303T120000\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:cup-1@example.com\r\nDTSTART:20270305T120000Z\r\nDTEND:20270305T130000Z\r\nSUMMARY:Cup\r\nEND:VEVENT\r\n\
               END:VCALENDAR\r\n";
    let post = || {
        let req = Request::builder()
            .method("POST")
            .uri("/api/calendar/events/import-ics")
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", "text/calendar");
        let req = auth_headers(&e.auth.0, &e.auth.1, &e.auth.2).into_iter().fold(req, |r, (n, v)| r.header(n, v));
        e.app().oneshot(req.body(Body::from(ics)).unwrap())
    };
    let res = post().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!((v["created"].as_i64(), v["skipped"].as_i64()), (Some(2), Some(0)), "{v}");
    let (status, v) = e.call("GET", "/api/calendar/events?start=2027-03-01T00:00:00&end=2027-03-31T00:00:00", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let shown: Vec<(String, String)> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["start_time"].as_str().unwrap().to_string(), e["title"].as_str().unwrap().to_string()))
        .collect();
    let at = |s: &str, t: &str| (s.to_string(), t.to_string());
    assert_eq!(
        shown,
        [
            at("2027-03-01T09:00:00", "Clinic"),
            at("2027-03-03T11:00:00", "Clinic (late)"),
            at("2027-03-05T12:00:00Z", "Cup"),
            at("2027-03-10T14:00:00", "Clinic"),
        ]
    );
    // Again: already there.
    let res = post().await.unwrap();
    let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!((v["created"].as_i64(), v["skipped"].as_i64()), (Some(0), Some(2)), "{v}");
}

async fn import(e: &Env, ics: &str) -> Value {
    let req = Request::builder()
        .method("POST")
        .uri("/api/calendar/events/import-ics")
        .header("x-requested-with", "XMLHttpRequest")
        .header("content-type", "text/calendar");
    let req = auth_headers(&e.auth.0, &e.auth.1, &e.auth.2).into_iter().fold(req, |r, (n, v)| r.header(n, v));
    let res = e.app().oneshot(req.body(Body::from(ics.to_string())).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

async fn march(e: &Env) -> Vec<(String, String)> {
    let (status, v) = e.call("GET", "/api/calendar/events?start=2027-03-01T00:00:00&end=2027-03-31T00:00:00", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["events"].as_array().unwrap().iter().map(|e| (e["start_time"].as_str().unwrap().to_string(), e["title"].as_str().unwrap().to_string())).collect()
}

/// A series whose only exceptions are moved occurrences (as Google exports
/// them), with the moved one written before the master: the series with it.
#[tokio::test]
async fn ics_import_keeps_moved_occurrences_written_before_their_series() {
    let e = env();
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nMETHOD:PUBLISH\r\n\
               BEGIN:VEVENT\r\nUID:standup@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Standup (moved)\r\n\
               RECURRENCE-ID:20270302T090000Z\r\nDTSTART:20270302T130000Z\r\nDTEND:20270302T133000Z\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:standup@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Standup\r\n\
               DTSTART:20270301T090000Z\r\nDTEND:20270301T093000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nEND:VEVENT\r\n\
               END:VCALENDAR\r\n";
    let v = import(&e, ics).await;
    assert_eq!((v["created"].as_i64(), v["skipped"].as_i64()), (Some(1), Some(0)), "{v}");
    let at = |s: &str, t: &str| (s.to_string(), t.to_string());
    assert_eq!(
        march(&e).await,
        [at("2027-03-01T09:00:00Z", "Standup"), at("2027-03-02T13:00:00Z", "Standup (moved)"), at("2027-03-03T09:00:00Z", "Standup")]
    );
}

/// Events a calendar app already put into the calendar (under names of
/// their own) are not stored a second time under their UIDs.
#[tokio::test]
async fn ics_import_skips_events_a_calendar_app_put_there() {
    let e = env();
    let series = "BEGIN:VEVENT\r\nUID:standup@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Standup\r\n\
                  DTSTART:20270301T090000Z\r\nDTEND:20270301T093000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nEXDATE:20270302T090000Z\r\nEND:VEVENT\r\n";
    let lunch = "BEGIN:VEVENT\r\nUID:lunch@example.com\r\nDTSTAMP:20270101T000000Z\r\nSUMMARY:Lunch\r\n\
                 DTSTART:20270305T120000Z\r\nDTEND:20270305T130000Z\r\nEND:VEVENT\r\n";
    let wrap = |v: &str| format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\n{v}END:VCALENDAR\r\n");
    for (name, obj) in [("from-phone.ics", wrap(series)), ("lunch-from-phone.ics", wrap(lunch))] {
        use crate::caldav_server::{ical_map, store};
        let (_, p) = ical_map::project(&obj).unwrap();
        store::put(&e.db(), 1, None, name, &p, &obj, USER).unwrap();
    }
    let v = import(&e, &wrap(&format!("{series}{lunch}"))).await;
    assert_eq!((v["created"].as_i64(), v["skipped"].as_i64()), (Some(0), Some(2)), "{v}");
    assert_eq!(march(&e).await.len(), 3, "once each");
}

/// Every change to Rave's own calendars is told to the user's open Rave
/// (`CalendarChanged`), so the calendar shows it at once.
#[tokio::test]
async fn changes_are_told_at_once() {
    let e = env();
    let mut rx = e.services.event_bus.subscribe(&e.hash).await;
    let mut next = || match rx.try_recv() {
        Ok(crate::realtime::events::MailEvent::CalendarChanged { calendars, removed }) => (calendars, removed),
        other => panic!("expected CalendarChanged, got {other:?}"),
    };
    let none: Vec<String> = Vec::new();

    let family = e.new_calendar("Family", "green").await;
    assert_eq!(next(), (vec![format!("rave:{family}")], none.clone()));
    let ev = e.new_event("Practice", None).await;
    assert_eq!(next(), (vec!["rave:1".to_string()], none.clone()));
    let id = ev["id"].as_str().unwrap().to_string();
    e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "title": "Practice!" }))).await;
    assert_eq!(next(), (vec!["rave:1".to_string()], none.clone()));
    e.call("PUT", &format!("/api/calendar/events/{id}"), Some(json!({ "calendar_id": family }))).await;
    assert_eq!(next(), (vec![format!("rave:{family}"), "rave:1".to_string()], none.clone()), "both calendars changed");
    e.call("PUT", &format!("/api/calendar/calendars/{family}"), Some(json!({ "color": "red" }))).await;
    assert_eq!(next(), (vec![format!("rave:{family}")], none.clone()));
    e.call("DELETE", &format!("/api/calendar/events/{id}"), None).await;
    assert_eq!(next(), (vec![format!("rave:{family}")], none.clone()));
    e.call("DELETE", &format!("/api/calendar/calendars/{family}"), None).await;
    assert_eq!(next(), (none.clone(), vec![format!("rave:{family}")]));
    // Refused changes tell nothing.
    e.call("DELETE", "/api/calendar/calendars/1", None).await;
    assert!(rx.try_recv().is_err());
}
