use super::*;
use std::collections::BTreeSet;

/// An account with one calendar: a meeting with guests, an all-day event, a
/// cancelled one and a weekly series of four (the 11th removed at Google, the
/// 18th moved an hour later).
fn fixture() -> Connection {
    let conn = db::pool::open_test_db();
    conn.execute("INSERT INTO google_accounts (id, email, refresh_token_enc) VALUES (1, 'alice@example.com', x'00')", []).unwrap();
    synced(&conn);
    conn
}

/// What a sync of the fixture's account stores.
fn synced(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO google_calendars (account_id, calendar_id, summary, color, selected, access_role, is_primary, default_reminders)
           VALUES (1, 'primary', 'Alice', '#d50000', 1, 'owner', 1, '[10]');
         INSERT INTO google_events (account_id, calendar_id, event_id, summary, description, location, start_time, end_time, all_day,
             organizer, attendees, status, reminders)
           VALUES (1, 'primary', 'm1', 'Planning', 'Agenda', 'Room 2', '2027-01-05T08:00:00Z', '2027-01-05T09:00:00Z', 0,
                   'bob@example.com', '[\"bob@example.com\",\"carol@example.com\"]', 'confirmed', '[30,5]'),
                  (1, 'primary', 'd1', 'Trip', '', '', '2027-01-06', '2027-01-08', 1, '', '[]', 'confirmed', NULL),
                  (1, 'primary', 'x1', 'Called off', '', '', '2027-01-07T08:00:00Z', '2027-01-07T09:00:00Z', 0, '', '[]', 'cancelled', NULL);
         INSERT INTO google_series (account_id, calendar_id, event_id, rule) VALUES (1, 'primary', 'ser1', 'FREQ=WEEKLY;COUNT=4');
         INSERT INTO google_events (account_id, calendar_id, event_id, summary, start_time, end_time, recurring_event_id, original_start)
           VALUES (1, 'primary', 'ser1_a', 'Standup', '2027-01-04T08:00:00Z', '2027-01-04T08:15:00Z', 'ser1', '2027-01-04T08:00:00Z'),
                  (1, 'primary', 'ser1_c', 'Standup', '2027-01-18T09:00:00Z', '2027-01-18T09:15:00Z', 'ser1', '2027-01-18T08:00:00Z'),
                  (1, 'primary', 'ser1_d', 'Standup', '2027-01-25T08:00:00Z', '2027-01-25T08:15:00Z', 'ser1', '2027-01-25T08:00:00Z');",
    )
    .unwrap();
}

struct Kept {
    title: String,
    description: String,
    start: String,
    end: String,
    all_day: bool,
    rule: Option<String>,
    exdates: Option<String>,
    attendees: String,
    reminder: Option<i64>,
    time_zone: Option<String>,
}

fn kept(conn: &Connection, calendar: i64) -> Vec<Kept> {
    conn.prepare(
        "SELECT title, description, start_time, end_time, all_day, recurrence_rule, exdates, attendees, reminder_minutes, time_zone
         FROM calendar_events WHERE calendar_id = ?1 ORDER BY start_time",
    )
    .unwrap()
    .query_map([calendar], |r| {
        Ok(Kept {
            title: r.get(0)?,
            description: r.get(1)?,
            start: r.get(2)?,
            end: r.get(3)?,
            all_day: r.get::<_, i64>(4)? != 0,
            rule: r.get(5)?,
            exdates: r.get(6)?,
            attendees: r.get(7)?,
            reminder: r.get(8)?,
            time_zone: r.get(9)?,
        })
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE account_id = 1"), [], |r| r.get(0)).unwrap()
}

#[test]
fn keeping_moves_the_events_into_a_calendar_of_your_own() {
    let conn = fixture();
    let released = release(&conn, 1, true).unwrap();
    let calendar = released.calendar_id.expect("a calendar was made");
    let (name, color): (String, String) =
        conn.query_row("SELECT name, color FROM calendars WHERE id = ?1", [calendar], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(name, "Google – alice@example.com");
    assert_eq!(color, crate::calendar::store::nearest_color("#d50000"));

    let events = kept(&conn, calendar);
    // The series, its moved occurrence, the meeting and the trip; not the cancelled one.
    assert_eq!(events.len(), 4, "{:?}", events.iter().map(|e| &e.title).collect::<Vec<_>>());
    assert_eq!(released.events, 4);
    assert!(events.iter().all(|e| e.title != "Called off"));

    let meeting = events.iter().find(|e| e.title == "Planning").unwrap();
    assert!(meeting.start.starts_with("2027-01-05T08:00:00"));
    assert!(meeting.end.starts_with("2027-01-05T09:00:00"));
    assert_eq!(meeting.description, "Agenda\n\nOrganizer: bob@example.com\nGuests: bob@example.com, carol@example.com");
    assert_eq!(meeting.attendees, "[]", "guests are not invited from Rave");
    assert_eq!(meeting.reminder, Some(30));

    let trip = events.iter().find(|e| e.title == "Trip").unwrap();
    assert!(trip.all_day);
    assert_eq!((trip.start.as_str(), trip.end.as_str()), ("2027-01-06T00:00:00", "2027-01-07T23:59:59"));

    let series: Vec<&Kept> = events.iter().filter(|e| e.title == "Standup").collect();
    let master = series.iter().find(|e| e.rule.is_some()).unwrap();
    assert!(master.rule.as_deref().unwrap().contains("FREQ=WEEKLY"));
    assert!(master.start.starts_with("2027-01-04T08:00:00"));
    assert!(master.end.starts_with("2027-01-04T08:15:00"));
    assert_eq!(master.reminder, Some(10), "the calendar's default reminder");
    let exdates: Vec<String> = serde_json::from_str(master.exdates.as_deref().unwrap()).unwrap();
    assert_eq!(exdates.len(), 2, "{exdates:?}");
    assert!(exdates[0].starts_with("2027-01-11T08:00:00"));
    assert!(exdates[1].starts_with("2027-01-18T08:00:00"));
    let moved = series.iter().find(|e| e.rule.is_none()).unwrap();
    assert!(moved.start.starts_with("2027-01-18T09:00:00"));

    // Google's copy is gone and the calendar is off.
    for table in ["google_events", "google_series", "google_calendars"] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
    assert!(!is_on(&conn, 1).unwrap());
}

#[test]
fn a_series_kept_in_your_zone_keeps_its_wall_clock_time() {
    let conn = fixture();
    conn.execute("INSERT INTO calendar_settings (id, time_zone) VALUES (1, 'Europe/Stockholm')", []).unwrap();
    let calendar = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    let events = kept(&conn, calendar);
    let master = events.iter().find(|e| e.rule.is_some()).unwrap();
    assert_eq!(master.start, "2027-01-04T09:00:00");
    assert_eq!(master.end, "2027-01-04T09:15:00");
    assert_eq!(master.time_zone.as_deref(), Some("Europe/Stockholm"));
    let exdates: Vec<String> = serde_json::from_str(master.exdates.as_deref().unwrap()).unwrap();
    assert_eq!(exdates, ["2027-01-11T09:00:00", "2027-01-18T09:00:00"]);
}

#[test]
fn removing_forgets_the_events_without_a_new_calendar() {
    let conn = fixture();
    let before: i64 = conn.query_row("SELECT COUNT(*) FROM calendars", [], |r| r.get(0)).unwrap();
    let released = release(&conn, 1, false).unwrap();
    assert_eq!(released, Released { calendar_id: None, events: 0 });
    let after: i64 = conn.query_row("SELECT COUNT(*) FROM calendars", [], |r| r.get(0)).unwrap();
    assert_eq!(before, after);
    let own: i64 = conn.query_row("SELECT COUNT(*) FROM calendar_events WHERE source = 'manual'", [], |r| r.get(0)).unwrap();
    assert_eq!(own, 0);
    for table in ["google_events", "google_series", "google_calendars"] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
    assert!(!is_on(&conn, 1).unwrap());
    // The account itself stays connected.
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM google_accounts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn turning_it_on_again_leaves_the_kept_copy_alone() {
    let conn = fixture();
    let calendar = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    assert!(turn_on(&conn, 1).unwrap());
    assert!(is_on(&conn, 1).unwrap());
    assert_eq!(kept(&conn, calendar).len(), 4);
    assert!(!turn_on(&conn, 99).unwrap(), "no such account");
}

#[test]
fn keeping_again_updates_the_calendar_kept_before() {
    let conn = fixture();
    let calendar = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    // The user renames the kept calendar and adds an event of their own to it.
    conn.execute("UPDATE calendars SET name = 'Old work' WHERE id = ?1", [calendar]).unwrap();
    conn.execute(
        "INSERT INTO calendar_events (id, title, start_time, end_time, calendar_id, uid)
         VALUES ('own1', 'Dentist', '2027-01-08T10:00:00Z', '2027-01-08T11:00:00Z', ?1, 'own1@rave')",
        [calendar],
    )
    .unwrap();

    // On again: synced afresh, the meeting renamed at Google meanwhile and a new event there.
    assert!(turn_on(&conn, 1).unwrap());
    synced(&conn);
    conn.execute_batch(
        "UPDATE google_events SET summary = 'Planning (moved room)', location = 'Room 3' WHERE event_id = 'm1';
         INSERT INTO google_events (account_id, calendar_id, event_id, summary, start_time, end_time)
           VALUES (1, 'primary', 'n1', 'Review', '2027-01-12T13:00:00Z', '2027-01-12T14:00:00Z');",
    )
    .unwrap();
    let before: i64 = conn.query_row("SELECT COUNT(*) FROM calendars", [], |r| r.get(0)).unwrap();

    let released = release(&conn, 1, true).unwrap();
    assert_eq!(released.calendar_id, Some(calendar), "the same calendar");
    assert_eq!(released.events, 5);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM calendars", [], |r| r.get::<_, i64>(0)).unwrap(), before);
    let name: String = conn.query_row("SELECT name FROM calendars WHERE id = ?1", [calendar], |r| r.get(0)).unwrap();
    assert_eq!(name, "Old work", "the user's name stays");

    let mut titles: Vec<String> = kept(&conn, calendar).into_iter().map(|e| e.title).collect();
    titles.sort();
    assert_eq!(titles, ["Dentist", "Planning (moved room)", "Review", "Standup", "Standup", "Trip"]);
    let exdates: Option<String> =
        conn.query_row("SELECT exdates FROM calendar_events WHERE calendar_id = ?1 AND recurrence_rule IS NOT NULL", [calendar], |r| r.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Vec<String>>(&exdates.unwrap()).unwrap().len(), 2);
}

#[test]
fn keeping_again_after_the_kept_calendar_was_deleted_makes_a_new_one() {
    let conn = fixture();
    let first = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    db::calendars::delete(&conn, first).unwrap();
    turn_on(&conn, 1).unwrap();
    synced(&conn);
    let second = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    assert_ne!(first, second);
    assert_eq!(kept(&conn, second).len(), 4);
}

#[test]
fn kept_events_do_not_take_google_ids() {
    let conn = fixture();
    conn.execute("UPDATE google_events SET ical_uid = 'm1@example.com' WHERE event_id = 'm1'", []).unwrap();
    let calendar = release(&conn, 1, true).unwrap().calendar_id.unwrap();
    let uids: Vec<String> = conn
        .prepare("SELECT uid FROM calendar_events WHERE calendar_id = ?1")
        .unwrap()
        .query_map([calendar], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(uids.len(), 4);
    assert!(uids.iter().all(|u| u != "m1@example.com"), "invitation mail for the meeting must not find the kept copy");
    assert_eq!(uids.iter().collect::<BTreeSet<_>>().len(), 4, "one uid per kept event");
}

#[test]
fn an_unknown_account_is_refused() {
    let conn = fixture();
    assert_eq!(release(&conn, 99, true), Err(CalendarsError::NotFound));
    assert_eq!(count(&conn, "google_events"), 6);
}

#[test]
fn keeping_at_the_calendar_limit_is_refused_and_changes_nothing() {
    let conn = fixture();
    let mut n = 0;
    while db::calendars::create(&conn, &format!("Mine {n}"), "blue").is_ok() {
        n += 1;
    }
    assert_eq!(release(&conn, 1, true), Err(CalendarsError::Limit));
    assert!(is_on(&conn, 1).unwrap(), "still on");
    assert_eq!(count(&conn, "google_events"), 6);
    assert_eq!(count(&conn, "google_calendars"), 1);
    // Removing the events needs no calendar.
    assert_eq!(release(&conn, 1, false).unwrap(), Released { calendar_id: None, events: 0 });
}

#[test]
fn nothing_to_keep_makes_no_empty_calendar() {
    let conn = fixture();
    conn.execute("DELETE FROM google_events", []).unwrap();
    assert_eq!(release(&conn, 1, true).unwrap(), Released { calendar_id: None, events: 0 });
    assert!(!is_on(&conn, 1).unwrap());
}
