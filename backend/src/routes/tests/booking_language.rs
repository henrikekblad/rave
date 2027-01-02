//! A booker's mails in the language they booked in (`mail_text`): the page
//! sends its interface language with the booking, the mails to the booker
//! (subject, text and HTML) are in it, a language Rave lacks and a booking
//! without one fall back to the owner's, and the guests read the owner's.

use super::*;
use rave_calendar_app::mail_text::{Texts, capitalized};

/// The owner's outbox with the HTML parts: (to, subject, text, html).
fn outbox_html(e: &Env) -> Vec<(String, String, String, String)> {
    let conn = e.t.db();
    conn.prepare("SELECT to_addrs, subject, text_body, COALESCE(html_body, '') FROM outbox ORDER BY created_at, rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The time of a booking at `start` (an hour) as `lang` writes it on `zone`, on a line of its own.
fn when(lang: &str, start: &str, zone: chrono_tz::Tz) -> String {
    let s = chrono::DateTime::parse_from_rfc3339(start).unwrap().with_timezone(&Utc);
    capitalized(&Texts::new(lang).when(s, s + CDuration::hours(1), zone))
}

#[tokio::test]
async fn a_german_booker_gets_german_mails_and_the_guests_the_owners_language() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "rules": { "time_zone": "UTC", "weekly": every_day("09:00", "17:00"), "durations": [60], "step": 60, "min_notice": 0, "horizon_days": 60, "max_guests": 1 } })).await;
    let body = json!({ "start": at(10, 11), "name": "Dana", "email": "dana@example.org", "note": "Erster Besuch", "time_zone": "Europe/Berlin", "language": "de", "guests": ["finn@example.net"] });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("unverified")), "{v}");
    let (to, subject, text, html) = outbox_html(&e).last().unwrap().clone();
    assert!(to.contains("dana@example.org"), "{to}");
    assert_eq!(subject, "Bitte bestätige deine Buchung: Consultation");
    let time = when("de", &at(10, 11), chrono_tz::Europe::Berlin);
    assert!(["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"].iter().any(|d| time.starts_with(d)), "{time}");
    for part in [&text, &html] {
        assert!(part.contains("Buchung bestätigen") && part.contains(&time), "{part}");
        assert!(!part.contains("Dana") && !part.contains("Erster Besuch"), "an unconfirmed address gets none of the booker's words: {part}");
    }
    assert!(text.starts_with("Hallo,\r\n"), "{text}");
    assert!(html.contains("<html lang=\"de\">"), "{html}");

    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": reference(&text, "v") }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    let mails = outbox_html(&e);
    let (_, subject, text, html) = mails.iter().find(|m| m.0.contains("dana@example.org") && m.1.starts_with("Buchung bestätigt")).unwrap().clone();
    assert_eq!(subject, "Buchung bestätigt: Consultation");
    for part in [&text, &html] {
        for words in ["Hallo Dana,", "Deine Buchung ist bestätigt.", "Nachricht", "Erster Besuch", "Stornieren oder verschieben", time.as_str()] {
            assert!(part.contains(words), "{words} missing: {part}");
        }
    }
    assert!(html.contains("<html lang=\"de\">"), "{html}");
    // The guest's language is not known: the owner's (alice has English).
    let (_, subject, text, html) = mails.iter().find(|m| m.0.contains("finn@example.net")).unwrap().clone();
    assert_eq!(subject, "Invitation: Consultation");
    assert!(text.starts_with("Hello,\r\n\r\nYou are invited to \"Consultation\" on "), "{text}");
    assert!(html.is_empty() && !text.contains("Dana"), "{text}");

    // Cancelled with the link: still German.
    let (st, _) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": reference(&text_of(&mails, "Buchung bestätigt"), "m") }))).await;
    assert_eq!(st, StatusCode::OK);
    let mails = outbox_html(&e);
    assert!(mails.iter().any(|m| m.0.contains("dana@example.org") && m.1 == "Buchung storniert: Consultation" && m.2.contains("Deine Buchung wurde storniert.")), "{mails:?}");
    assert!(mails.iter().any(|m| m.0.contains("finn@example.net") && m.1 == "Cancelled: Consultation"), "{mails:?}");

    // A language Rave lacks: the owner's.
    let body = json!({ "start": at(11, 11), "name": "Eve", "email": "eve@example.org", "language": "tlh" });
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let (to, subject, _, html) = outbox_html(&e).last().unwrap().clone();
    assert!(to.contains("eve@example.org") && subject == "Confirm your booking: Consultation", "{to} {subject}");
    assert!(html.contains("<html lang=\"en\">"));
}

/// The text of the first mail whose subject starts with `subject`.
fn text_of(mails: &[(String, String, String, String)], subject: &str) -> String {
    mails.iter().find(|m| m.1.starts_with(subject)).unwrap().2.clone()
}

#[tokio::test]
async fn without_a_language_the_booker_reads_the_owners() {
    // An owner of their own: the language is cached per user, and alice's
    // is English in every other test.
    let t = TestEnv::builder("erin@example.com").config(|c| c.webauthn_rp_origin = Some("https://rave.example.com".into())).build();
    let (bob, bob_hash) = t.add_user(BOB);
    let (carol, _) = t.add_user(CAROL);
    let owner = t.hash.clone();
    crate::db::server::with_server_db(&t.services.server_db, move |c| crate::db::server::record_login(c, "erin@example.com", &owner, 1)).await.unwrap();
    let change = crate::db::display_preferences::UpdateDisplayPreferences { language: Some("sv".into()), ..Default::default() };
    crate::db::display_preferences::update_preferences(&t.db(), &change).unwrap();
    rave_core::lang::forget(&t.hash);
    let app = create_router(t.services.clone());
    let e = Env { t, app, bob, bob_hash, carol, ip: random_ip() };
    let (slug, _) = e.page(json!({})).await;
    for (n, (who, language)) in [("dana@example.org", None), ("eve@example.org", Some("xx"))].into_iter().enumerate() {
        let mut body = json!({ "start": at(10, 11 + n as u32), "name": "Dana", "email": who });
        if let Some(l) = language {
            body["language"] = json!(l);
        }
        let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        let (to, subject, text, html) = outbox_html(&e).last().unwrap().clone();
        assert!(to.contains(who), "{to}");
        assert_eq!(subject, "Bekräfta din bokning: Consultation");
        let time = when("sv", &at(10, 11 + n as u32), chrono_tz::UTC);
        for part in [&text, &html] {
            assert!(part.contains("Bekräfta bokningen") && part.contains(&time), "{part}");
        }
        assert!(text.starts_with("Hej,\r\n") && html.contains("<html lang=\"sv\">"), "{text}");
    }
    rave_core::lang::forget(&e.t.hash);
}
