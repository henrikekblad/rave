//! Updates held back while a meeting is dragged: coalescing, back to the
//! baseline, the limits, and changes sent at once meanwhile. The route tests
//! (`routes/tests/calendar_invites.rs`) go through the web's PUT.

use chrono::{TimeZone, Utc};
use rusqlite::Connection;

use super::*;
use crate::calendar::scheduling::{deliver, plan, Settings};

const ME: &str = "alice@example.com";

fn db() -> Connection {
    db::pool::open_test_db()
}

fn t0() -> i64 {
    Utc.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap().timestamp()
}

fn sender() -> Sender {
    Sender { identity_id: None, email: ME.into(), name: String::new() }
}

fn settings() -> Settings {
    Settings { per_hour: 200, per_day: 1000, trusted_authserv_ids: Vec::new() }
}

/// The meeting `m@example.com` at `hour` o'clock (an hour long), SEQUENCE `seq`.
fn at(hour: u32, seq: i64, guests: &[&str]) -> Object {
    Object::parse(&ics(hour, seq, guests), None).unwrap()
}

fn ics(hour: u32, seq: i64, guests: &[&str]) -> String {
    let mut s = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:m@example.com\r\nDTSTAMP:20261220T090000Z\r\nDTSTART:20270105T{hour:02}0000Z\r\nDTEND:20270105T{:02}0000Z\r\nSEQUENCE:{seq}\r\nSUMMARY:Planning\r\nORGANIZER:mailto:{ME}\r\n",
        hour + 1
    );
    for g in guests {
        s.push_str(&format!("ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:{g}\r\n"));
    }
    s.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
    s
}

const GUESTS: [&str; 2] = ["bob@example.com", "carol@example.com"];

fn moved(from: &Object, to: &Object) -> Vec<Message> {
    plan(Some(from), Some(to), &[ME.to_string()], Utc::now())
}

/// The guests have the meeting at `hour`.
fn baseline(hour: u32) -> Baseline {
    Baseline { ics: ics(hour, 0, &GUESTS) }
}

/// (outcome, baseline set) of the outgoing log rows.
fn log(conn: &Connection) -> Vec<(String, bool)> {
    conn.prepare("SELECT outcome, baseline IS NOT NULL FROM itip_log WHERE direction = 'out' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The outbox: (to, send_after).
fn outbox(conn: &Connection) -> Vec<(Vec<String>, String)> {
    conn.prepare("SELECT to_addrs, send_after FROM outbox ORDER BY rowid")
        .unwrap()
        .query_map([], |r| {
            let to: String = r.get(0)?;
            Ok((serde_json::from_str(&to).unwrap(), r.get(1)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn only_whole_event_requests_are_held_back() {
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    assert!(deferrable(&moved(&nine, &ten)));
    // A guest removed: their cancellation goes at once.
    assert!(!deferrable(&moved(&nine, &at(10, 1, &GUESTS[..1]))));
    assert!(!deferrable(&[]));
}

#[test]
fn each_change_replaces_the_waiting_update_and_restarts_the_minute() {
    let conn = db();
    let (nine, ten, eleven) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS), at(11, 2, &GUESTS));
    let d = defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    assert_eq!((d.ids.len(), d.guests, d.due, d.withdrawn), (1, 2, t0() + DEFER_SECS, false));
    let d = defer(&conn, &sender(), &moved(&ten, &eleven), "ev1", t0() + 20, &settings(), &baseline(10)).unwrap();
    assert_eq!(d.due, t0() + 20 + DEFER_SECS, "the minute starts again");
    assert_eq!(log(&conn), [("superseded".to_string(), true), ("queued".to_string(), true)]);
    let o = outbox(&conn);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0], (GUESTS.map(String::from).to_vec(), stamp(t0() + 20 + DEFER_SECS)));
    // The first change's baseline is carried: back to nine sends nothing.
    let d = defer(&conn, &sender(), &moved(&eleven, &at(9, 3, &GUESTS)), "ev1", t0() + 30, &settings(), &baseline(11)).unwrap();
    assert!(d.ids.is_empty());
    assert!(d.withdrawn);
    assert!(outbox(&conn).is_empty());
}

#[test]
fn an_update_already_due_is_not_replaced() {
    let conn = db();
    let (nine, ten, eleven) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS), at(11, 2, &GUESTS));
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    // A minute and more later it is the worker's: a new change waits on its own.
    let d = defer(&conn, &sender(), &moved(&ten, &eleven), "ev1", t0() + DEFER_SECS + 1, &settings(), &baseline(10)).unwrap();
    assert_eq!(d.ids.len(), 1);
    assert_eq!(log(&conn), [("queued".to_string(), true), ("queued".to_string(), true)]);
    assert_eq!(outbox(&conn).len(), 2);
}

#[test]
fn without_a_known_baseline_the_update_still_goes() {
    let conn = db();
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    let unknown = Baseline::default();
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &unknown).unwrap();
    let d = defer(&conn, &sender(), &moved(&ten, &at(9, 2, &GUESTS)), "ev1", t0() + 5, &settings(), &baseline(10)).unwrap();
    assert_eq!((d.ids.len(), d.withdrawn), (1, false), "nothing tells what the guests have");
}

#[test]
fn held_back_updates_count_against_the_limits_once() {
    let conn = db();
    let (nine, ten, eleven) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS), at(11, 2, &GUESTS));
    let tight = Settings { per_hour: 2, ..settings() };
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &tight, &baseline(9)).unwrap();
    // The replaced update no longer counts: the next fits.
    defer(&conn, &sender(), &moved(&ten, &eleven), "ev1", t0() + 5, &tight, &baseline(10)).unwrap();
    assert_eq!(deliver::sent_since(&conn, t0() - 1).unwrap(), 2);
}

#[test]
fn a_change_sent_at_once_takes_the_place_of_the_waiting_update() {
    let conn = db();
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    // Moved again and Carol removed in the form: Bob's update and Carol's cancellation go now.
    let edited = at(11, 2, &GUESTS[..1]);
    let msgs = moved(&ten, &edited);
    deliver::queue(&conn, &sender(), &msgs, "ev1", t0() + 10, &settings()).unwrap();
    let rows = log(&conn);
    assert_eq!(rows[0], ("superseded".to_string(), true), "{rows:?}");
    assert!(rows[1..].iter().all(|(o, b)| o == "queued" && !b));
    assert!(outbox(&conn).iter().all(|(_, due)| *due == stamp(t0() + 10)));
}

#[test]
fn what_a_change_sent_at_once_does_not_cover_goes_now() {
    let conn = db();
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    // An answer-only message for one occurrence: the waiting update is sent first.
    settle_pending(&conn, &[Message { recurrence_id: "20270112T090000Z".into(), ..moved(&nine, &ten)[0].clone() }], ME, t0() + 10).unwrap();
    let o = outbox(&conn);
    assert_eq!(o, [(GUESTS.map(String::from).to_vec(), stamp(t0() + 10))]);
    assert_eq!(log(&conn), [("queued".to_string(), false)]);
}

#[test]
fn a_change_the_guests_are_not_told_of_withdraws_the_waiting_update() {
    let conn = db();
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    // Another meeting's update is not touched.
    let other: Vec<Message> = moved(&nine, &ten).into_iter().map(|m| Message { uid: "other@example.com".into(), ..m }).collect();
    defer(&conn, &sender(), &other, "ev2", t0(), &settings(), &baseline(9)).unwrap();
    let dropped = drop_pending(&conn, "m@example.com", t0() + 10).unwrap();
    assert_eq!(dropped.len(), 1);
    assert_eq!(log(&conn), [("superseded".to_string(), true), ("queued".to_string(), true)]);
    assert_eq!(outbox(&conn).len(), 1, "only the other meeting's update waits");
    // An update already due is the worker's.
    assert!(drop_pending(&conn, "other@example.com", t0() + DEFER_SECS + 1).unwrap().is_empty());
}

#[test]
fn a_change_held_until_sign_in_only_takes_its_recipients_out_of_the_waiting_update() {
    let conn = db();
    let (nine, ten) = (at(9, 0, &GUESTS), at(10, 1, &GUESTS));
    defer(&conn, &sender(), &moved(&nine, &ten), "ev1", t0(), &settings(), &baseline(9)).unwrap();
    let due = stamp(t0() + DEFER_SECS);
    let to = |who: &[&str]| Message { to: who.iter().map(|w| w.to_string()).collect(), ..moved(&nine, &ten)[0].clone() };
    // A phone adds Dave within the minute: Bob and Carol still get the move.
    assert!(withdraw_covered(&conn, &[to(&["dave@example.com"])], t0() + 10).unwrap().is_empty());
    assert_eq!(outbox(&conn), [(GUESTS.map(String::from).to_vec(), due.clone())]);
    assert_eq!(log(&conn), [("queued".to_string(), true)]);
    // A held update to Bob takes him out; Carol's still goes when due.
    assert!(withdraw_covered(&conn, &[to(&["bob@example.com"])], t0() + 20).unwrap().is_empty());
    assert_eq!(outbox(&conn), [(vec!["carol@example.com".to_string()], due)]);
    assert_eq!(log(&conn), [("queued".to_string(), true)], "still held back");
    // One to Carol too: nothing is left of it.
    assert_eq!(withdraw_covered(&conn, &[to(&["carol@example.com"])], t0() + 30).unwrap().len(), 1);
    assert!(outbox(&conn).is_empty());
    assert_eq!(log(&conn), [("superseded".to_string(), true)]);
}
