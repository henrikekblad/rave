//! The booking form's own questions, guests and consent (#330), and a
//! page's service with a length per option: checked by the server whatever
//! the form sends, the answers in the event's notes and the owner's list
//! (never on a share link or to anyone else), guests invited only once the
//! booking counts and within the mail limits, with none of the booker's
//! words, and the answers gone with a cancelled booking.

use super::*;

/// The rules of a free-times page (hourly 09–17 every day) with `extra`.
fn rules(extra: Value) -> Value {
    let mut r = json!({ "time_zone": "UTC", "weekly": every_day("09:00", "17:00"), "durations": [60], "step": 30, "min_notice": 0, "horizon_days": 60 });
    for (k, v) in extra.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

fn questions() -> Value {
    json!([
        { "id": "company", "label": "Company", "kind": "short", "required": true },
        { "id": "topic", "label": "Topic", "kind": "choice", "options": ["Sales", "Support"] },
        { "id": "details", "label": "Anything else?", "kind": "long" },
    ])
}

fn consent() -> Value {
    json!({ "text": "I accept the privacy policy", "url": "https://example.com/privacy" })
}

/// Columns of alice's booking of `email`: (answers, guests, consent_at).
fn kept(e: &Env, email: &str) -> (String, String, Option<i64>) {
    e.t.db().query_row("SELECT answers, guests, consent_at FROM bookings WHERE email = ?1", [email], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
}

/// The owner's outbox with the calendar parts: (to, subject, text, calendar).
fn outbox_full(e: &Env) -> Vec<(String, String, String, String)> {
    let conn = e.t.db();
    conn.prepare("SELECT to_addrs, subject, text_body, COALESCE(calendar, '') FROM outbox ORDER BY created_at, rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test]
async fn the_pages_questions_guests_and_consent_are_checked() {
    let e = env().await;
    let bad = |extra: Value| json!({ "calendar_id": 1, "mode": "free", "title": "Consultation", "rules": rules(extra) });
    for (extra, field) in [
        (json!({ "questions": [{ "id": "a", "label": "", "kind": "short" }] }), "questions"),
        (json!({ "questions": [{ "id": "a", "label": "Pick", "kind": "choice", "options": [] }] }), "questions"),
        (json!({ "questions": (0..11).map(|i| json!({ "id": format!("q{i}"), "label": "Q", "kind": "short" })).collect::<Vec<_>>() }), "questions"),
        (json!({ "max_guests": 6 }), "max_guests"),
        (json!({ "consent": { "text": "Policy", "url": "http://example.com/privacy" } }), "consent"),
        (json!({ "questions": [{ "id": "s", "label": "Service", "kind": "choice", "required": true, "options": ["Cut", "Colouring"], "lengths": [30] }] }), "service"),
    ] {
        let (st, v) = e.alice("POST", "/api/calendar/booking-pages", Some(bad(extra.clone()))).await;
        assert_eq!((st, code(&v), v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, "BOOKING_INVALID", Some(field)), "{extra} {v}");
    }
    // A fixed-slot page has no service: its slots have their length.
    let service = json!([{ "id": "s", "label": "Service", "kind": "choice", "required": true, "options": ["Cut"], "lengths": [30] }]);
    let (st, v) = e.alice("POST", "/api/calendar/booking-pages", Some(json!({ "calendar_id": 1, "mode": "slots", "title": "Sauna", "rules": { "time_zone": "UTC", "weekly": every_day("09:00", "10:00"), "questions": service } }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("service")), "{v}");
    // A good page keeps them, and its visitors see the questions (not the answers of others).
    let (slug, _) = e.page(json!({ "rules": rules(json!({ "questions": questions(), "max_guests": 2, "consent": consent() })) })).await;
    let (st, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["questions"].as_array().unwrap().len(), 3);
    assert_eq!((v["max_guests"].as_u64(), v["consent"]["url"].as_str()), (Some(2), Some("https://example.com/privacy")));
}

#[tokio::test]
async fn answers_are_required_kept_with_the_booking_and_shown_only_to_the_owner() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "rules": rules(json!({ "questions": questions(), "consent": consent() })) })).await;
    let uri = format!("/api/my-bookings/pages/{slug}");
    let book = |answers: Value, consent: bool| json!({ "start": at(10, 9), "note": "See you", "answers": answers, "consent": consent });
    // Required answers, a choice among the options, and the box ticked.
    for (body, field) in [
        (book(json!({ "topic": "Sales" }), true), "answers"),
        (book(json!({ "company": "Example Ltd", "topic": "Hiring" }), true), "answers"),
        (book(json!({ "company": "Example Ltd", "nope": "x" }), true), "answers"),
        (book(json!({ "company": "Example Ltd" }), false), "consent"),
    ] {
        let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(body)).await;
        assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some(field)), "{v}");
    }
    assert!(e.events().is_empty(), "nothing was booked");
    let answers = json!({ "company": "Example <b>Ltd</b>\r\nBcc: eve@example.org", "topic": "Support", "details": "Line one\nLine two" });
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(book(answers, true))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!(v["booking"]["answers"][0], json!({ "question": "Company", "answer": "Example <b>Ltd</b> Bcc: eve@example.org" }), "one line, as text");
    let (_, _, consent_at) = kept(&e, BOB);
    assert!(consent_at.is_some_and(|t| t > Utc::now().timestamp() - 60), "when the box was ticked is kept");
    // In the event's notes, labelled, with the message and the policy.
    let description: String = e.t.db().query_row("SELECT description FROM calendar_events WHERE source = 'booking'", [], |r| r.get(0)).unwrap();
    assert!(description.contains("Company: Example <b>Ltd</b> Bcc: eve@example.org\nTopic: Support\nAnything else?:\nLine one\nLine two"), "{description}");
    assert!(description.contains("See you") && description.contains("https://example.com/privacy"), "{description}");
    // The owner's list has them.
    let (_, v) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/bookings"), None).await;
    assert_eq!(v["bookings"][0]["answers"][1]["answer"], "Support", "{v}");
    assert!(v["bookings"][0]["consent_at"].is_i64());
    // Nobody else: not carol on the page, not a share link with all details.
    let (_, v) = e.call(Some(&e.carol), "GET", &format!("{uri}?from={}&to={}", at(10, 0), at(11, 0)), None).await;
    assert!(!v.to_string().contains("Example"), "{v}");
    let (_, link) = e.alice("POST", "/api/calendar/calendars/1/links", Some(json!({ "level": "full" }))).await;
    let (_, shown) = e.call(None, "GET", &format!("/api/public/calendar/{}?from={}&to={}", link["token"].as_str().unwrap(), at(10, 0), at(11, 0)), None).await;
    let shown = shown.to_string();
    assert!(shown.contains("See you") && !shown.contains("Example") && !shown.contains("Support"), "{shown}");
    // Cancelled: what the booker wrote goes with it.
    let id = v_id(&e, BOB);
    let (st, _) = e.call(Some(&e.bob), "DELETE", &format!("/api/my-bookings/{id}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(kept(&e, BOB).0, "[]");
}

fn v_id(e: &Env, email: &str) -> String {
    e.t.db().query_row("SELECT id FROM bookings WHERE email = ?1 ORDER BY created_at DESC LIMIT 1", [email], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn guests_are_invited_once_the_booker_is_confirmed_and_get_none_of_their_words() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": rules(json!({ "max_guests": 2, "questions": questions() })) })).await;
    let body = |guests: Value| json!({ "start": at(10, 9), "name": "Dana Jones", "email": "dana@example.org", "note": "Visit https://spam.example", "answers": { "company": "Spam Inc" }, "guests": guests });
    // More than the page allows, or not an address: refused.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body(json!(["a@example.net", "b@example.net", "c@example.net"])))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("guests")), "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body(json!(["x@example.net\r\nBcc: y@example.net"])))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("guests")), "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body(json!(["finn@example.net", "Gus@Example.net", "dana@example.org"])))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("unverified")), "{v}");
    assert_eq!(v["booking"]["guests"], json!(["finn@example.net", "gus@example.net"]), "the booker is no guest of their own");
    // Nobody but the booker hears anything before the booker's address is confirmed.
    assert!(e.itip().is_empty());
    let mails = outbox_full(&e);
    assert_eq!(mails.len(), 1);
    assert!(mails[0].0.contains("dana@example.org") && !mails[0].0.contains("finn"), "{mails:?}");
    let v_ref = reference(&mails[0].2, "v");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": v_ref }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    // Confirmed: the guests are the event's too, invited apart from the booker.
    let events = e.events();
    assert!(events[0].2.contains("finn@example.net") && events[0].2.contains("gus@example.net"), "{events:?}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1), ("REQUEST".to_string(), 2)]);
    let mails = outbox_full(&e);
    let booker = mails.iter().find(|m| m.1.starts_with("Booking confirmed")).unwrap();
    assert!(booker.2.contains("#m="), "the booker's manage link: {}", booker.2);
    let guests = mails.iter().find(|m| m.0.contains("finn@example.net")).unwrap();
    assert!(guests.0.contains("gus@example.net") && !guests.0.contains("dana"), "{guests:?}");
    for part in [&guests.1, &guests.2, &guests.3] {
        for words in ["Jones", "spam.example", "Spam Inc", "#m="] {
            assert!(!part.contains(words), "a guest's mail carries {words}: {part}");
        }
    }
    assert!(!booker.3.contains("Spam Inc"), "the calendar part is the same for everyone: {}", booker.3);
    // The booker cancels with the link: everyone gets the CANCEL, the guests in their own words.
    let m_ref = reference(&booker.2, "m");
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!(st, StatusCode::OK);
    let sent: Vec<(String, i64)> = e.itip().into_iter().skip(2).collect();
    assert_eq!(sent, [("CANCEL".to_string(), 1), ("CANCEL".to_string(), 2)]);
    let (answers, guests, _) = kept(&e, "dana@example.org");
    assert_eq!((answers.as_str(), guests.as_str()), ("[]", "[]"));
}

#[tokio::test]
async fn guests_count_against_the_bookers_mails_and_the_pages_hour() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "rules": rules(json!({ "max_guests": 5 })) })).await;
    let five = |tag: &str| json!((0..5).map(|i| format!("{tag}{i}@example.net")).collect::<Vec<_>>());
    let book = |hh: u32, email: &str, guests: Value| json!({ "start": at(10, hh), "name": "Ann", "email": email, "guests": guests });
    // One client address: a confirmation and five guests, twice, is more
    // than its ten mails an hour.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(book(9, "ann@example.org", five("a")))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(book(10, "ann@example.com", five("b")))).await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // Without guests it still books (the refused one gave its mails back).
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(book(10, "ann@example.com", json!([])))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    // The page's guests an hour, from every client: 60.
    let conn = e.t.db();
    let now = Utc::now().timestamp();
    let many = serde_json::to_string(&(0..55).map(|i| format!("g{i}@example.net")).collect::<Vec<_>>()).unwrap();
    conn.execute(
        "INSERT INTO bookings (id, page_id, start_at, end_at, status, name, email, secret_hash, created_at, updated_at, guests) VALUES (?1, ?2, ?3, ?3 + 3600, 'confirmed', 'X', 'x@example.org', 'h', ?4, ?4, ?5)",
        rusqlite::params!["f".repeat(32), page, now + 86_400 * 30, now, many],
    )
    .unwrap();
    drop(conn);
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(11, 9), "guests": ["h@example.net"] }))).await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "5 + 55 waiting or counted: {v}");
}

#[tokio::test]
async fn guests_of_a_booking_that_waits_for_approval_are_invited_when_approved() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "rules": rules(json!({ "max_guests": 1, "approval": true })) })).await;
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(10, 9), "guests": ["finn@example.net"] }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("pending")), "{v}");
    assert!(e.itip().is_empty() && e.events()[0].2 == "[]", "no invitation while it waits");
    let id = v["booking"]["id"].as_str().unwrap();
    let (st, _) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{id}/approve"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(e.events()[0].2.contains("finn@example.net"));
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1), ("REQUEST".to_string(), 1)], "the booker, then the guest");
}

#[tokio::test]
async fn a_service_gives_the_booking_its_length() {
    let e = env().await;
    let service = json!([{ "id": "service", "label": "Service", "kind": "choice", "required": true, "options": ["Cut", "Colouring"], "lengths": [30, 90] }]);
    let (slug, page) = e.page(json!({ "rules": rules(json!({ "questions": service })) })).await;
    // The page offers the service's lengths, and the times for the one asked.
    let (_, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}?from={}&to={}&duration=90", at(10, 0), at(11, 0)), None).await;
    assert_eq!(v["durations"], json!([30, 90]), "{v}");
    assert_eq!(v["duration"], 90);
    let first = &v["slots"][0];
    let len = chrono::DateTime::parse_from_rfc3339(first["end"].as_str().unwrap()).unwrap() - chrono::DateTime::parse_from_rfc3339(first["start"].as_str().unwrap()).unwrap();
    assert_eq!(len.num_minutes(), 90);
    let uri = format!("/api/my-bookings/pages/{slug}");
    // A length that is not the option's, or no service: refused.
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(10, 9), "duration": 30, "answers": { "service": "Colouring" } }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("duration")), "{v}");
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(10, 9), "duration": 90 }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("answers")), "{v}");
    // The option's length, whatever else is asked.
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(10, 9), "answers": { "service": "Colouring" } }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!((v["booking"]["start"].as_str(), v["booking"]["end"].as_str()), (Some(at(10, 9).as_str()), Some(at(10, 9).replace("09:00", "10:30").as_str())));
    let description: String = e.t.db().query_row("SELECT description FROM calendar_events WHERE source = 'booking'", [], |r| r.get(0)).unwrap();
    assert!(description.contains("Service: Colouring"), "{description}");
    let (_, list) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/bookings"), None).await;
    assert_eq!(list["bookings"][0]["answers"][0], json!({ "question": "Service", "answer": "Colouring", "service": true, "choice": true }));
    // A move keeps what was booked: its length, not another.
    let id = v["booking"]["id"].as_str().unwrap().to_string();
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(10, 13), "duration": 30 }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("duration")), "{v}");
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(10, 13) }))).await;
    assert_eq!((st, v["end"].as_str()), (StatusCode::OK, Some(at(10, 13).replace("13:00", "14:30").as_str())), "{v}");
}

#[tokio::test]
async fn a_team_pages_hosts_get_the_answers_in_their_copies() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "title": "Interview", "rules": rules(json!({ "team": "collective", "questions": questions() })) })).await;
    bob_hosts(&e, page, &slug).await;
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 9), "answers": { "company": "Example Ltd", "topic": "Sales" } }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
    let copy: String = test_open_db(&e.t.data, &e.bob_hash).query_row("SELECT description FROM calendar_events WHERE source = 'booking'", [], |r| r.get(0)).unwrap();
    assert!(copy.contains("Company: Example Ltd\nTopic: Sales"), "{copy}");
}

#[tokio::test]
async fn an_unconfirmed_bookings_answers_go_a_week_after_it_ran_out() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": rules(json!({ "questions": questions(), "max_guests": 1 })) })).await;
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "answers": { "company": "Example Ltd" }, "guests": ["finn@example.net"] }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let v_ref = reference(&outbox_full(&e)[0].2, "v");
    let old = Utc::now().timestamp() - 8 * 86_400;
    e.t.db().execute("UPDATE bookings SET hold_until = ?1", [old]).unwrap();
    // The hourly sweep expires it, with nobody booking or looking at the page;
    // then the week passes.
    let services = e.t.services.base();
    rave_calendar_app::booking::sweep::run_once(&services).await;
    let status: String = e.t.db().query_row("SELECT status FROM bookings WHERE email = 'dana@example.org'", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "expired");
    assert_ne!(kept(&e, "dana@example.org").0, "[]", "kept for a week");
    e.t.db().execute("UPDATE bookings SET updated_at = ?1 WHERE status = 'expired'", [old]).unwrap();
    rave_calendar_app::booking::sweep::run_once(&services).await;
    let (answers, guests, _) = kept(&e, "dana@example.org");
    assert_eq!((answers.as_str(), guests.as_str()), ("[]", "[]"));
    // Its link no longer books it (without the answers it was made with).
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": v_ref }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "BOOKING_BAD_TOKEN"), "{v}");
}

#[tokio::test]
async fn the_bookers_mails_repeat_the_choices_and_their_own_words_only_once_confirmed() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": rules(json!({ "questions": questions(), "max_guests": 1 })) })).await;
    let body = json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "note": "Visit https://spam.example", "answers": { "company": "Spam Inc", "topic": "Sales", "details": "Line one\nLine two" }, "guests": ["finn@example.net"] });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("unverified")), "{v}");
    // To an address nobody confirmed: the owner's own options, none of the booker's words.
    let confirm = outbox_full(&e)[0].2.clone();
    assert!(confirm.contains("\r\nTopic: Sales\r\n"), "{confirm}");
    for words in ["Spam Inc", "Line one", "spam.example"] {
        assert!(!confirm.contains(words), "the confirmation mail carries {words}: {confirm}");
    }
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": reference(&confirm, "v") }))).await;
    assert_eq!(st, StatusCode::OK);
    // Confirmed: everything they asked, labelled by its question.
    let mails = outbox_full(&e);
    let booked = &mails.iter().find(|m| m.1.starts_with("Booking confirmed")).unwrap().2;
    assert!(booked.starts_with("Hello Dana,"), "{booked}");
    for line in ["Company: Spam Inc\r\n", "Topic: Sales\r\n", "Anything else?:\r\nLine one\r\nLine two\r\n", "Message: Visit https://spam.example\r\n"] {
        assert!(booked.contains(line), "{line:?} missing: {booked}");
    }
    // The guest: neither.
    let guest = &mails.iter().find(|m| m.0.contains("finn@example.net")).unwrap().2;
    for words in ["Sales", "Spam Inc", "Line one", "spam.example"] {
        assert!(!guest.contains(words), "the guest's mail carries {words}: {guest}");
    }
}

/// The owner's outbox with both parts: (to, text, html, calendar).
fn outbox_parts(e: &Env) -> Vec<(String, String, Option<String>, Option<String>)> {
    let conn = e.t.db();
    conn.prepare("SELECT to_addrs, text_body, html_body, calendar FROM outbox ORDER BY created_at, rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The body an outbox entry goes out with, as the outbox worker builds it.
fn mime(text: &str, html: Option<&str>, calendar: Option<&str>) -> String {
    let m = crate::smtp::types::SendableMessage {
        from: ALICE.into(),
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: String::new(),
        text_body: text.into(),
        html_body: html.map(String::from),
        in_reply_to: None,
        reply_to: None,
        references: None,
        attachments: vec![],
        auto_submitted: false,
        filter_forward: false,
        pgp: None,
        calendar: calendar.map(String::from),
    };
    String::from_utf8(crate::send::body_part(&m, false).formatted()).unwrap()
}

#[tokio::test]
async fn the_bookers_mails_have_an_html_part_that_escapes_everything_and_keeps_the_rules() {
    let e = env().await;
    let qs = json!([
        { "id": "service", "label": "Service", "kind": "choice", "required": true, "options": ["Cut & <i>dry</i>", "Colouring"], "lengths": [60, 60] },
        { "id": "company", "label": "Company", "kind": "short" },
    ]);
    let (slug, _) = e.page(json!({ "title": "Tea & <script>x()</script>", "rules": rules(json!({ "questions": qs, "max_guests": 1 })) })).await;
    let body = json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "note": "Hi & bye", "answers": { "service": "Cut & <i>dry</i>", "company": "<script>alert(1)</script> & co" }, "guests": ["finn@example.net"] });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    // The confirmation: text and HTML alternatives, the choice in both, the typed answer in neither.
    let (_, text, html, _) = outbox_parts(&e).remove(0);
    let html = html.expect("an HTML part");
    let body = mime(&text, Some(&html), None);
    for part in ["multipart/alternative", "text/plain", "text/html"] {
        assert!(body.contains(part), "{part}: {body}");
    }
    assert!(!html.contains("<script") && !html.contains("<i>"), "{html}");
    assert!(html.contains("Tea &amp; &lt;script&gt;x()&lt;/script&gt;") && html.contains("Cut &amp; &lt;i&gt;dry&lt;/i&gt;"), "{html}");
    assert!(text.contains("Service: Cut & <i>dry</i>"), "{text}");
    for part in [&text, &html] {
        assert!(!part.contains("alert(1)") && !part.contains("Hi &") && !part.contains("Dana"), "{part}");
    }
    assert!(html.contains("#v=") && text.contains("#v="), "the link in both");
    // Confirmed: the typed answer and the message too, escaped; the guest's mail stays plain.
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": reference(&text, "v") }))).await;
    assert_eq!(st, StatusCode::OK);
    let mails = outbox_parts(&e);
    let (_, text, html, calendar) = mails.iter().find(|m| m.0.contains("dana@example.org") && m.3.is_some()).unwrap().clone();
    let html = html.expect("an HTML part");
    let body = mime(&text, Some(&html), calendar.as_deref());
    for part in ["multipart/alternative", "text/plain", "text/html", "text/calendar"] {
        assert!(body.contains(part), "{part}: {body}");
    }
    assert!(!html.contains("<script") && html.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; co") && html.contains("Hi &amp; bye"), "{html}");
    assert!(text.contains("Company: <script>alert(1)</script> & co") && text.contains("Message: Hi & bye"), "{text}");
    assert!(html.contains("#m=") && text.contains("#m="), "the manage link in both");
    let guest = mails.iter().find(|m| m.0.contains("finn@example.net")).unwrap();
    assert!(guest.2.is_none(), "the guest's mail is as before");
}
