//! The edits on their own (no server): what each change writes into an
//! object. The protocol side is in `caldav_tests`.

use super::*;

const STOCKHOLM: Tz = chrono_tz::Europe::Stockholm;

fn ctx() -> Ctx {
    Ctx {
        zone: STOCKHOLM,
        now: DateTime::parse_from_rfc3339("2027-02-01T12:00:00Z").unwrap().with_timezone(&Utc),
        me: vec!["alex@example.com".into()],
        uid_host: "example.com".into(),
    }
}

fn input(title: &str, start: &str, end: &str, all_day: bool) -> EventInput {
    EventInput {
        title: title.into(),
        description: String::new(),
        location: String::new(),
        start: start.into(),
        end: end.into(),
        all_day,
        zone: STOCKHOLM,
        meeting_url: None,
        attendees: vec![],
        rule: None,
        reminder_minutes: None,
    }
}

fn put(plan: Plan) -> String {
    match plan {
        Plan::Put(s) => s,
        other => panic!("{other:?}"),
    }
}

/// Weekly all-day, Mondays from 1 March 2027, five times.
const DAYS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Test//EN\r\nBEGIN:VEVENT\r\nUID:days@example.com\r\n\
DTSTART;VALUE=DATE:20270301\r\nDTEND;VALUE=DATE:20270302\r\nRRULE:FREQ=WEEKLY;COUNT=5\r\nEXDATE;VALUE=DATE:20270315\r\n\
SUMMARY:Gym\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn new_events_have_a_zone_or_dates_and_nothing_else() {
    let timed = new_object(&input("Call", "2027-07-01T09:00:00", "2027-07-01T09:30:00", false), "u1@example.com", &ctx()).unwrap();
    assert!(
        timed.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Rave//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Stockholm\r\n"),
        "{timed}"
    );
    assert!(timed.contains("DTSTART;TZID=Europe/Stockholm:20270701T090000\r\n") && timed.contains("UID:u1@example.com\r\n"));
    assert!(!timed.contains("ORGANIZER") && !timed.contains("VALARM"));
    assert!(timed.ends_with("END:VEVENT\r\nEND:VCALENDAR\r\n"));
    // All day: dates, the day after the last as DTEND, no zone needed.
    let day = new_object(&input("Trip", "2027-07-01T00:00:00", "2027-07-03T23:59:59", true), "u2@example.com", &ctx()).unwrap();
    assert!(day.contains("DTSTART;VALUE=DATE:20270701\r\nDTEND;VALUE=DATE:20270704\r\n") && !day.contains("VTIMEZONE"), "{day}");
    // A UTC user: UTC times; guests: the user organizes.
    let mut utc = input("Call", "2027-07-01T09:00:00", "2027-07-01T09:30:00", false);
    utc.zone = chrono_tz::UTC;
    utc.attendees = vec!["sam@example.com".into()];
    utc.rule = Some("FREQ=DAILY;UNTIL=20270705".into());
    let utc = new_object(&utc, "u3@example.com", &Ctx { zone: chrono_tz::UTC, ..ctx() }).unwrap();
    assert!(utc.contains("DTSTART:20270701T090000Z\r\n") && !utc.contains("VTIMEZONE"), "{utc}");
    assert!(utc.contains("RRULE:FREQ=DAILY;UNTIL=20270705T235959Z\r\n"), "{utc}");
    assert!(utc.contains("ORGANIZER:mailto:alex@example.com\r\nATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:sam@example.com\r\n"));
}

#[test]
fn a_single_event_gets_a_rule_and_guests_fitted_to_it() {
    let raw = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:one@example.com\r\nDTSTART;TZID=Europe/Stockholm:20270301T090000\r\n\
DTEND;TZID=Europe/Stockholm:20270301T100000\r\nSUMMARY:One\r\nATTENDEE;CN=Kim;PARTSTAT=ACCEPTED:mailto:kim@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let change = Change {
        rule: Some("FREQ=WEEKLY;UNTIL=20270331".into()),
        attendees: Some(vec!["kim@example.com".into(), "sam@example.com".into()]),
        ..Change::default()
    };
    let shown = Times::Dates(date(2027, 3, 1), date(2027, 3, 2));
    let out = put(plan_update(raw, "one@example.com", None, shown, &change, Scope::This, &ctx()).unwrap());
    // UNTIL: the end of 31 March in Stockholm, in UTC.
    assert!(out.contains("RRULE:FREQ=WEEKLY;UNTIL=20270331T215959Z\r\n"), "{out}");
    // Kim's answer kept; Sam added; the user organizes.
    assert!(
        out.contains("ATTENDEE;CN=Kim;PARTSTAT=ACCEPTED:mailto:kim@example.com\r\nATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:sam@example.com\r\n"),
        "{out}"
    );
    assert!(out.contains("ORGANIZER:mailto:alex@example.com\r\n") && out.contains("SEQUENCE:1\r\n"));
}

#[test]
fn all_day_series_split_and_shift_by_days() {
    let c = ctx();
    // This and following from 22 March: UNTIL the day before, COUNT=2 for the rest.
    let change = Change { summary: Some("Gym (new place)".into()), ..Change::default() };
    let shown = Times::Dates(date(2027, 3, 22), date(2027, 3, 23));
    match plan_update(DAYS, "days@example.com", Some("D20270322"), shown, &change, Scope::Following, &c).unwrap() {
        Plan::Split { old, new } => {
            assert!(old.contains("RRULE:FREQ=WEEKLY;UNTIL=20270321\r\n") && old.contains("EXDATE;VALUE=DATE:20270315\r\n"), "{old}");
            assert!(new.contains("DTSTART;VALUE=DATE:20270322\r\nDTEND;VALUE=DATE:20270323\r\n"), "{new}");
            assert!(new.contains("RRULE:FREQ=WEEKLY;COUNT=2\r\n") && new.contains("SUMMARY:Gym (new place)\r\n") && new.contains("SEQUENCE:0\r\n"), "{new}");
        }
        other => panic!("{other:?}"),
    }
    // All, the 8 March occurrence moved to Tuesday: the series and its EXDATE move a day.
    let change = Change { times: Some(Times::Dates(date(2027, 3, 9), date(2027, 3, 10))), ..Change::default() };
    let shown = Times::Dates(date(2027, 3, 8), date(2027, 3, 9));
    let out = put(plan_update(DAYS, "days@example.com", Some("D20270308"), shown, &change, Scope::All, &c).unwrap());
    assert!(out.contains("DTSTART;VALUE=DATE:20270302\r\nDTEND;VALUE=DATE:20270303\r\n"), "{out}");
    assert!(out.contains("EXDATE;VALUE=DATE:20270316\r\n"), "{out}");
    // Deleting the first occurrence alone: an EXDATE for it.
    let out = put(plan_delete(DAYS, "days@example.com", Some("D20270301"), Scope::This, &c).unwrap());
    assert!(out.contains("EXDATE;VALUE=DATE:20270315\r\nEXDATE;VALUE=DATE:20270301\r\n"), "{out}");
    // The first with the following ones: everything.
    assert_eq!(plan_delete(DAYS, "days@example.com", Some("D20270301"), Scope::Following, &c).unwrap(), Plan::Delete);
}

#[test]
fn extra_dates_from_the_split_on_go_with_the_new_series() {
    let raw = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:clinic@example.com\r\nDTSTART:20270301T090000Z\r\nDTEND:20270301T100000Z\r\n\
RRULE:FREQ=WEEKLY;COUNT=5\r\nRDATE:20270303T090000Z,20270324T090000Z,20270326T090000Z\r\nEXDATE:20270326T090000Z\r\nSUMMARY:Clinic\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    // A new rule from 22 March on: the removed 26 March stays removed.
    let change = Change { rule: Some("FREQ=DAILY;COUNT=2".into()), ..Change::default() };
    let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    let shown = Times::Timed(at("2027-03-22T09:00:00Z"), at("2027-03-22T10:00:00Z"));
    match plan_update(raw, "clinic@example.com", Some("T20270322T090000"), shown, &change, Scope::Following, &ctx()).unwrap() {
        Plan::Split { old, new } => {
            assert!(old.contains("RDATE:20270303T090000Z\r\n"), "{old}");
            assert!(new.contains("RDATE:20270324T090000Z\r\n") && !new.contains("20270326"), "{new}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_override_only_object_and_guest_copies() {
    // Invited to one occurrence only: deleting it deletes the object.
    let raw = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s@example.org\r\nRECURRENCE-ID:20270308T090000Z\r\n\
DTSTART:20270308T100000Z\r\nDTEND:20270308T110000Z\r\nSUMMARY:Once\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    assert_eq!(plan_delete(raw, "s@example.org", Some("T20270308T090000"), Scope::This, &ctx()).unwrap(), Plan::Delete);
    let shown = Times::Timed(Utc::now(), Utc::now());
    let change = Change { summary: Some("Renamed".into()), ..Change::default() };
    let out = put(plan_update(raw, "s@example.org", Some("T20270308T090000"), shown, &change, Scope::All, &ctx()).unwrap());
    assert!(out.contains("SUMMARY:Renamed\r\n") && out.contains("RECURRENCE-ID:20270308T090000Z\r\n"), "{out}");
    // Someone else's meeting.
    let theirs = raw.replace("SUMMARY:Once", "SUMMARY:Once\r\nORGANIZER:mailto:olle@example.org\r\nATTENDEE:mailto:alex@example.com");
    assert_eq!(plan_update(&theirs, "s@example.org", Some("T20270308T090000"), shown, &change, Scope::This, &ctx()).unwrap_err(), EditError::NotOrganizer);
}

#[test]
fn changes_are_what_differs_from_what_was_shown() {
    let shown = Shown {
        cal: 1,
        source: 1,
        collection: String::new(),
        href: String::new(),
        url_path: String::new(),
        etag: None,
        raw: String::new(),
        uid: None,
        occurrence: None,
        summary: "Call".into(),
        description: String::new(),
        location: String::new(),
        start: "2027-07-01T07:00:00Z".into(),
        end: "2027-07-01T07:30:00Z".into(),
        all_day: false,
        meeting_url: None,
        attendees: vec!["Sam@example.com".into()],
        rule: Some("FREQ=WEEKLY;COUNT=3".into()),
    };
    // The form's floating 09:00 in Stockholm is 07:00Z: no change of time.
    let mut i = input("Call", "2027-07-01T09:00:00", "2027-07-01T09:30:00", false);
    i.attendees = vec!["sam@example.com".into()];
    i.rule = Some("COUNT=3;FREQ=WEEKLY".into());
    assert_eq!(change_of(&i, &shown), Change::default());
    i.start = "2027-07-01T09:15:00".into();
    i.rule = Some(String::new());
    let c = change_of(&i, &shown);
    assert!(c.times.is_some() && c.rule.as_deref() == Some("") && c.summary.is_none());
}
