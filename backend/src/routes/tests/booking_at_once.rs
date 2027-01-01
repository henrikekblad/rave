//! A page that books at once: someone with the link books without
//! confirming their address by mail, the booking counts (or waits for the
//! owner's approval) straight away and its invitation goes to the address
//! given; the limits count such bookings as they count unconfirmed ones;
//! guests only with approval. Pages saved before the choice confirm by mail.

use super::*;

fn rules(extra: Value) -> Value {
    let mut r = json!({ "time_zone": "UTC", "weekly": every_day("09:00", "17:00"), "durations": [60], "step": 60, "min_notice": 0, "horizon_days": 60, "book_at_once": true });
    for (k, v) in extra.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

#[tokio::test]
async fn someone_with_the_link_books_at_once_and_gets_the_invitation() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": rules(json!({})) })).await;
    let (_, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!(v["book_at_once"], true, "{v}");
    let body = json!({ "start": at(10, 11), "name": "Dana Jones", "email": "dana@example.org", "note": "Visit https://spam.example" });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
    // No confirmation mail: the booking's event, with the booker invited.
    let events = e.events();
    assert_eq!((events.len(), events[0].1.as_str()), (1, "confirmed"));
    assert!(events[0].2.contains("dana@example.org"), "{events:?}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);
    let mails = e.outbox();
    assert!(!mails.iter().any(|(_, s, _)| s.starts_with("Confirm your booking")), "{mails:?}");
    let (to, subject, text) = mails.last().unwrap().clone();
    assert!(to.contains("dana@example.org") && subject.starts_with("Booking confirmed"), "{to} {subject}");
    // Nobody confirmed the address: the mail and its calendar part carry
    // none of the booker's own words, as a confirmation mail would not.
    let ics: String = e.t.db().query_row("SELECT calendar FROM outbox WHERE calendar IS NOT NULL", [], |r| r.get(0)).unwrap();
    for part in [&text, &ics] {
        assert!(!part.contains("Jones") && !part.contains("spam.example"), "{part}");
    }
    assert!(text.starts_with("Hello,\r\n"), "{text}");
    // The manage link works as after a confirmation.
    let m_ref = reference(&text, "m");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("cancelled")), "{v}");
    // Signed-in users book as before.
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(10, 12) }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
}

#[tokio::test]
async fn pages_saved_before_the_choice_confirm_by_mail() {
    let e = env().await;
    let (slug, page) = e.page(json!({})).await;
    let (_, v) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    let mine = v["pages"].as_array().unwrap().iter().find(|p| p["id"].as_i64() == Some(page)).unwrap().clone();
    assert_eq!(mine["rules"]["book_at_once"], false, "{mine}");
    let (_, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!(v["book_at_once"], false);
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 11), "name": "Dana", "email": "dana@example.org" }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("unverified")), "{v}");
    assert!(e.itip().is_empty());
}

#[tokio::test]
async fn booking_at_once_is_limited_as_unconfirmed_bookings_are() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": rules(json!({})) })).await;
    // One client address: three bookings on the page, then no more for now
    // (no confirmation gives the place back).
    let me = e.ip;
    for i in 0..3 {
        let (st, v) = book_from(&e, me, &slug, at(10, 9 + i), "Ann", &format!("ann{i}@example.org")).await;
        assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
    }
    let (st, v) = book_from(&e, me, &slug, at(10, 12), "Ann", "ann9@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // One mailbox, from anywhere: two bookings, not three.
    let (st, _) = book_from(&e, random_ip(), &slug, at(11, 9), "Eve", "eve+a@example.net").await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _) = book_from(&e, random_ip(), &slug, at(11, 10), "Eve", "e.ve@example.net").await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = book_from(&e, random_ip(), &slug, at(11, 11), "Eve", "eve+b@example.net").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // Cancelled, it still counts: its invitation went out.
    let (st, v) = book_from(&e, random_ip(), &slug, at(12, 9), "Finn", "finn@example.net").await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let m_ref = reference(&e.outbox().last().unwrap().2, "m");
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = book_from(&e, random_ip(), &slug, at(12, 10), "Finn", "finn@example.net").await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = book_from(&e, random_ip(), &slug, at(12, 11), "Finn", "finn@example.net").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // Once an unconfirmed booking's hold would have run out, they no longer count.
    e.t.db().execute("UPDATE bookings SET created_at = created_at - 7200 WHERE email LIKE 'eve%'", []).unwrap();
    let (st, v) = book_from(&e, random_ip(), &slug, at(11, 11), "Eve", "eve+b@example.net").await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
}

#[tokio::test]
async fn guests_need_the_owners_approval_when_booking_at_once() {
    let e = env().await;
    // Without approval nobody vouches for the booking before guests would be mailed.
    let (st, v) = e.alice("POST", "/api/calendar/booking-pages", Some(json!({ "calendar_id": 1, "mode": "free", "title": "Consultation", "rules": rules(json!({ "max_guests": 1 })) }))).await;
    assert_eq!((st, code(&v), v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, "BOOKING_INVALID", Some("max_guests")), "{v}");
    let (slug, _) = e.page(json!({ "rules": rules(json!({})) })).await;
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "guests": ["finn@example.net"] }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("guests")), "{v}");
    // With approval: the request waits, with its manage link; guests are invited on approval.
    let (slug, page) = e.page(json!({ "rules": rules(json!({ "max_guests": 1, "approval": true })) })).await;
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "guests": ["finn@example.net"] }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("pending")), "{v}");
    assert!(e.itip().is_empty() && e.events()[0].2 == "[]", "nobody is invited while it waits");
    let mails = e.outbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    let (to, subject, text) = mails[0].clone();
    assert!(to.contains("dana@example.org") && !to.contains("finn") && subject.starts_with("Booking requested"), "{to} {subject}");
    assert!(text.contains("#m="), "{text}");
    let id = v["booking"]["id"].as_str().unwrap();
    let (st, _) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{id}/approve"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(e.events()[0].2.contains("finn@example.net"));
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1), ("REQUEST".to_string(), 1)], "the booker, then the guest");
}

#[tokio::test]
async fn a_booking_made_at_once_is_mailed_with_the_choices_only() {
    let e = env().await;
    let questions = json!([
        { "id": "service", "label": "Service", "kind": "choice", "required": true, "options": ["Cut", "Colouring"], "lengths": [60, 60] },
        { "id": "company", "label": "Company", "kind": "short" },
    ]);
    let (slug, _) = e.page(json!({ "rules": rules(json!({ "questions": questions })) })).await;
    let body = json!({ "start": at(10, 9), "name": "Dana", "email": "dana@example.org", "note": "Visit https://spam.example", "answers": { "service": "Colouring", "company": "Spam Inc" } });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
    let text = e.outbox().last().unwrap().2.clone();
    assert!(text.contains("\r\nService: Colouring\r\n"), "{text}");
    let html: String = e.t.db().query_row("SELECT html_body FROM outbox WHERE calendar IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert!(html.contains("Colouring"), "{html}");
    for part in [&text, &html] {
        assert!(!part.contains("Spam Inc") && !part.contains("spam.example") && !part.contains("Dana"), "{part}");
    }
}
