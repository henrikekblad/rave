//! Bookings found in mail through the router: an opened message says how
//! many it has, the reading pane lists them, *Add to calendar* makes an event
//! once and updates it after, "Happening soon" lists the coming ones until
//! dismissed, and a cancelled booking's event can be taken out.

use super::*;
use serde_json::{Value, json};

/// A flight booking (UTC offsets) and a train (local times) `days` from now.
fn booking_mail(days: i64) -> String {
    let day = (chrono::Utc::now() + chrono::Duration::days(days)).format("%Y-%m-%d");
    format!(
        r#"<html><head><script type="application/ld+json">[
  {{"@context":"http://schema.org","@type":"FlightReservation","reservationNumber":"XK4P2Q",
    "underName":{{"@type":"Person","name":"Alice Example"}},
    "reservationFor":{{"@type":"Flight","flightNumber":"1415","airline":{{"name":"Example Air","iataCode":"EX"}},
      "departureAirport":{{"name":"Stockholm Arlanda","iataCode":"ARN"}},"departureTime":"{day}T07:05:00+01:00",
      "arrivalAirport":{{"name":"Copenhagen Kastrup","iataCode":"CPH"}},"arrivalTime":"{day}T08:15:00+01:00"}}}},
  {{"@context":"http://schema.org","@type":"TrainReservation","reservationNumber":"RAIL-1",
    "reservationFor":{{"@type":"TrainTrip","trainNumber":"421","departureStation":{{"name":"Example Central"}},
      "departureTime":"{day}T15:00","arrivalStation":{{"name":"Sample Junction"}},"arrivalTime":"{day}T17:30"}}}}
]</script></head><body><p>Dear Alice, your trip.</p></body></html>"#
    )
}

/// INBOX uid 1 with the booking mail as its cached body.
fn app(html: &str) -> TagTestApp {
    let t = TagTestApp::new();
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    conn.execute("UPDATE messages SET message_id = '<trip@air.example.com>', subject = 'Your trip' WHERE folder = 'INBOX' AND uid = 1", []).unwrap();
    crate::db::messages::cache_message_body(
        &conn,
        "INBOX",
        1,
        crate::db::messages::CacheMessageBodyParams {
            html: Some(html),
            text: None,
            attachments_json: Some("[]"),
            raw_headers: Some("From: bookings@air.example.com\r\n"),
            email_theme: None,
            inline_key: Some(""),
            inline_parts: &[],
            opened_at: None,
        },
    )
    .unwrap();
    t
}

fn events(t: &TagTestApp) -> Vec<(String, String, String, Option<String>, String)> {
    test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash)
        .prepare("SELECT id, title, start_time, time_zone, source FROM calendar_events ORDER BY start_time")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test]
async fn found_bookings_go_into_the_calendar_once() {
    let t = app(&booking_mail(3));
    let fid = t.folder_id.to_string();
    let (status, msg) = t.call("GET", &format!("/api/messages/{fid}/1"), None).await;
    assert_eq!(status, StatusCode::OK, "{msg}");
    assert_eq!(msg["bookings"], 2);

    let (status, v) = t.call("GET", &format!("/api/messages/{fid}/1/bookings"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let list = v["bookings"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["booking"]["kind"], "flight");
    assert_eq!(list[0]["booking"]["number"], "EX 1415");
    assert_eq!(list[0]["event_id"], Value::Null);
    assert_eq!(list[1]["booking"]["kind"], "train");

    // Added: an event in the default calendar, in UTC (the mail gives offsets).
    let add = json!({ "title": "Flight EX 1415 ARN → CPH", "time_zone": "Europe/Stockholm" });
    let (status, v) = t.call("POST", &format!("/api/messages/{fid}/1/bookings/0/calendar"), Some(add.clone())).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["updated"], false);
    let id = v["event_id"].as_str().unwrap().to_string();
    let got = events(&t);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].0.as_str(), got[0].1.as_str(), got[0].4.as_str()), (id.as_str(), "Flight EX 1415 ARN → CPH", "mail"));
    assert!(got[0].2.ends_with("T06:05:00Z"), "{got:?}");
    assert_eq!(got[0].3, None);

    // Added again: the same event, updated.
    let (_, v) = t.call("POST", &format!("/api/messages/{fid}/1/bookings/0/calendar"), Some(json!({ "title": "Flight EX 1415" }))).await;
    assert_eq!((v["updated"].as_bool(), v["event_id"].as_str()), (Some(true), Some(id.as_str())), "{v}");
    let got = events(&t);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1, "Flight EX 1415");
    let (_, v) = t.call("GET", &format!("/api/messages/{fid}/1/bookings"), None).await;
    assert_eq!(v["bookings"][0]["event_id"], id.as_str());

    // Local times: in the zone the web app names.
    let (status, v) = t.call("POST", &format!("/api/messages/{fid}/1/bookings/1/calendar"), Some(json!({ "time_zone": "Europe/Stockholm" }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let got = events(&t);
    let train = got.iter().find(|e| e.1 == "Train 421 Example Central → Sample Junction").expect("Rave's own title");
    assert!(train.2.ends_with("T15:00:00"), "{got:?}");
    assert_eq!(train.3.as_deref(), Some("Europe/Stockholm"));

    // Taken out again.
    let (status, v) = t.call("DELETE", &format!("/api/messages/{fid}/1/bookings/0/calendar"), None).await;
    assert_eq!((status, v["removed"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    assert_eq!(events(&t).len(), 1);
    let (_, v) = t.call("GET", &format!("/api/messages/{fid}/1/bookings"), None).await;
    assert_eq!(v["bookings"][0]["event_id"], Value::Null);

    let (status, _) = t.call("POST", &format!("/api/messages/{fid}/1/bookings/7/calendar"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn happening_soon_lists_coming_bookings_until_dismissed() {
    let t = app(&booking_mail(3));
    let fid = t.folder_id.to_string();
    t.call("GET", &format!("/api/messages/{fid}/1"), None).await;

    let (status, v) = t.call("GET", "/api/bookings/upcoming?days=7", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let list = v["bookings"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{v}");
    assert_eq!((list[0]["folder_name"].as_str(), list[0]["uid"].as_u64(), list[0]["subject"].as_str()), (Some("INBOX"), Some(1), Some("Your trip")));
    assert_eq!(list[0]["booking"]["kind"], "flight");
    assert!(list[0]["folder_id"].is_string());

    // Further ahead than asked: not listed.
    let (_, v) = t.call("GET", "/api/bookings/upcoming?days=1", None).await;
    assert_eq!(v["bookings"].as_array().unwrap().len(), 0);

    let key = list[0]["key"].as_str().unwrap().to_string();
    let (status, _) = t.call("POST", &format!("/api/bookings/{key}/dismiss"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = t.call("GET", "/api/bookings/upcoming?days=7", None).await;
    assert_eq!(v["bookings"].as_array().unwrap().len(), 1);
    assert_eq!(v["bookings"][0]["booking"]["kind"], "train");
    t.call("POST", &format!("/api/bookings/{key}/dismiss"), Some(json!({ "dismissed": false }))).await;
    let (_, v) = t.call("GET", "/api/bookings/upcoming?days=7", None).await;
    assert_eq!(v["bookings"].as_array().unwrap().len(), 2);

    let (status, _) = t.call("POST", "/api/bookings/not-a-key/dismiss", Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mail_without_bookings_says_nothing() {
    let t = app("<p>Hello Alice, see you at schema.org-free lunch.</p>");
    let fid = t.folder_id.to_string();
    let (_, msg) = t.call("GET", &format!("/api/messages/{fid}/1"), None).await;
    assert!(msg.get("bookings").is_none(), "{msg}");
    let (_, v) = t.call("GET", &format!("/api/messages/{fid}/1/bookings"), None).await;
    assert_eq!(v["bookings"], json!([]));
}
