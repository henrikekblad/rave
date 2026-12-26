//! Slot computation: hours, buffers, notice, horizon, daylight saving,
//! capacity and the per-booker limits.

use chrono::{DateTime, Duration, TimeZone, Utc};

use super::slots::{Ask, offered, slot_at, within_limits};
use super::{Mode, Rules, Span};

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn span(day: u8, start: &str, end: &str) -> Span {
    Span { day, start: start.into(), end: end.into() }
}

fn free(zone: &str, weekly: Vec<Span>) -> Rules {
    Rules { weekly, min_notice: 0, horizon_days: 366, ..Rules::defaults(Mode::Free, zone) }
}

fn ask<'a>(rules: &'a Rules, mode: Mode, duration: u32, from: &str, to: &str, busy: &'a [(DateTime<Utc>, DateTime<Utc>)], taken: &'a [(DateTime<Utc>, DateTime<Utc>)]) -> Ask<'a> {
    Ask { rules, mode, duration, from: utc(from), to: utc(to), now: utc("2027-01-01T00:00:00Z"), busy, taken }
}

fn starts(slots: &[super::slots::Slot]) -> Vec<String> {
    slots.iter().map(|s| s.start.format("%Y-%m-%dT%H:%MZ").to_string()).collect()
}

#[test]
fn free_times_follow_the_hours_on_the_pages_clock() {
    // Monday 2027-03-01, Stockholm is UTC+1 in winter.
    let r = free("Europe/Stockholm", vec![span(0, "09:00", "11:00")]);
    let a = ask(&r, Mode::Free, 60, "2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z", &[], &[]);
    assert_eq!(starts(&offered(&a)), ["2027-03-01T08:00Z", "2027-03-01T08:30Z", "2027-03-01T09:00Z"]);
    // Every slot lasts the duration asked for.
    assert!(offered(&a).iter().all(|s| s.end - s.start == Duration::minutes(60)));
    // Tuesday has no hours.
    let a = ask(&r, Mode::Free, 60, "2027-03-02T00:00:00Z", "2027-03-03T00:00:00Z", &[], &[]);
    assert!(offered(&a).is_empty());
}

#[test]
fn busy_times_and_buffers_block_slots() {
    let mut r = free("UTC", vec![span(0, "09:00", "12:00")]);
    let busy = [(utc("2027-03-01T10:00:00Z"), utc("2027-03-01T10:30:00Z"))];
    let a = ask(&r, Mode::Free, 30, "2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z", &busy, &[]);
    assert_eq!(starts(&offered(&a)), ["2027-03-01T09:00Z", "2027-03-01T09:30Z", "2027-03-01T10:30Z", "2027-03-01T11:00Z", "2027-03-01T11:30Z"]);
    // 15 minutes kept free on both sides of every booking and busy time.
    r.buffer_before = 15;
    r.buffer_after = 15;
    let a = ask(&r, Mode::Free, 30, "2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z", &busy, &[]);
    assert_eq!(starts(&offered(&a)), ["2027-03-01T09:00Z", "2027-03-01T11:00Z", "2027-03-01T11:30Z"]);
}

#[test]
fn notice_and_horizon_bound_the_offer() {
    let mut r = free("UTC", (0..7).map(|d| span(d, "09:00", "10:00")).collect());
    r.min_notice = 24 * 60;
    r.horizon_days = 3;
    // now = 2027-01-01T00:00Z (a Friday): nothing on the 1st, the 2nd and 3rd, not the 4th.
    let a = ask(&r, Mode::Free, 60, "2027-01-01T00:00:00Z", "2027-01-10T00:00:00Z", &[], &[]);
    assert_eq!(starts(&offered(&a)), ["2027-01-02T09:00Z", "2027-01-03T09:00Z"]);
}

#[test]
fn spring_forward_skips_the_missing_hour_and_keeps_the_wall_clock() {
    // Sunday 2027-03-28: Stockholm goes from 02:00 to 03:00.
    let r = free("Europe/Stockholm", vec![span(6, "01:00", "04:00")]);
    let a = ask(&r, Mode::Free, 30, "2027-03-27T00:00:00Z", "2027-03-29T00:00:00Z", &[], &[]);
    // 01:00 and 01:30 are +01:00; 02:00 and 02:30 do not exist; 03:00 and 03:30 are +02:00.
    assert_eq!(starts(&offered(&a)), ["2027-03-28T00:00Z", "2027-03-28T00:30Z", "2027-03-28T01:00Z", "2027-03-28T01:30Z"]);
    // A 60-minute slot from 01:30 would end at 03:30 on the clock (60 real minutes later): offered.
    let a = ask(&r, Mode::Free, 60, "2027-03-27T00:00:00Z", "2027-03-29T00:00:00Z", &[], &[]);
    assert!(starts(&offered(&a)).contains(&"2027-03-28T00:30Z".to_string()));
    // The next Sunday 09:00 is 07:00Z, not 08:00Z.
    let r = free("Europe/Stockholm", vec![span(6, "09:00", "10:00")]);
    let a = ask(&r, Mode::Free, 60, "2027-03-21T00:00:00Z", "2027-04-05T00:00:00Z", &[], &[]);
    assert_eq!(starts(&offered(&a)), ["2027-03-21T08:00Z", "2027-03-28T07:00Z", "2027-04-04T07:00Z"]);
}

#[test]
fn fall_back_offers_the_repeated_hour_once() {
    // Sunday 2027-10-31: Stockholm goes from 03:00 back to 02:00.
    let r = free("Europe/Stockholm", vec![span(6, "02:00", "03:00")]);
    let a = ask(&r, Mode::Free, 30, "2027-10-30T00:00:00Z", "2027-11-01T00:00:00Z", &[], &[]);
    // 02:00 and 02:30 the first time (+02:00).
    assert_eq!(starts(&offered(&a)), ["2027-10-31T00:00Z", "2027-10-31T00:30Z"]);
}

#[test]
fn fixed_slots_count_places_and_close_on_busy_times() {
    let mut r = Rules { min_notice: 0, horizon_days: 366, ..Rules::defaults(Mode::Slots, "UTC") };
    r.weekly = vec![span(0, "16:00", "17:00"), span(0, "17:00", "18:00"), span(0, "18:00", "24:00")];
    r.capacity = 2;
    let taken = [(utc("2027-03-01T16:00:00Z"), utc("2027-03-01T17:00:00Z")), (utc("2027-03-01T17:00:00Z"), utc("2027-03-01T18:00:00Z")), (utc("2027-03-01T17:00:00Z"), utc("2027-03-01T18:00:00Z"))];
    let busy = [(utc("2027-03-01T19:00:00Z"), utc("2027-03-01T19:30:00Z"))];
    let a = ask(&r, Mode::Slots, 0, "2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z", &[], &taken);
    let got: Vec<(String, u32)> = offered(&a).iter().map(|s| (s.start.format("%H:%M").to_string(), s.left)).collect();
    assert_eq!(got, [("16:00".to_string(), 1), ("17:00".to_string(), 0), ("18:00".to_string(), 2)]);
    // The last slot runs to midnight.
    assert_eq!(offered(&a)[2].end, utc("2027-03-02T00:00:00Z"));
    // A full slot cannot be booked; one with a place can.
    assert!(slot_at(&a, utc("2027-03-01T17:00:00Z")).is_none());
    assert!(slot_at(&a, utc("2027-03-01T16:00:00Z")).is_some());
    // A time that is not a slot's start is not a slot.
    assert!(slot_at(&a, utc("2027-03-01T16:30:00Z")).is_none());
    // The owner's busy time in a chosen calendar closes the evening slot.
    let a = ask(&r, Mode::Slots, 0, "2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z", &busy, &taken);
    assert_eq!(offered(&a).len(), 2);
}

#[test]
fn per_booker_limits() {
    let mut r = Rules::defaults(Mode::Slots, "Europe/Stockholm");
    let now = utc("2027-03-01T00:00:00Z");
    // Two this week (Monday 1 and Wednesday 3 March).
    let mine = [(utc("2027-03-01T15:00:00Z"), utc("2027-03-01T16:00:00Z")), (utc("2027-03-03T15:00:00Z"), utc("2027-03-03T16:00:00Z"))];
    r.max_per_week = Some(2);
    assert!(!within_limits(&r, utc("2027-03-05T15:00:00Z"), now, &mine));
    // Next week is a new week: Sunday 23:30 in Stockholm is still this week.
    assert!(!within_limits(&r, utc("2027-03-07T22:30:00Z"), now, &mine));
    assert!(within_limits(&r, utc("2027-03-07T23:30:00Z"), now, &mine));
    r.max_per_week = None;
    r.max_per_month = Some(2);
    assert!(!within_limits(&r, utc("2027-03-20T15:00:00Z"), now, &mine));
    assert!(within_limits(&r, utc("2027-04-02T15:00:00Z"), now, &mine));
    r.max_per_month = None;
    r.max_open = Some(2);
    assert!(!within_limits(&r, utc("2027-05-02T15:00:00Z"), now, &mine));
    // Once one is over, it no longer counts as open.
    assert!(within_limits(&r, utc("2027-05-02T15:00:00Z"), utc("2027-03-02T00:00:00Z"), &mine));
}

#[test]
fn slots_beyond_the_window_are_not_listed() {
    let r = free("America/New_York", vec![span(0, "23:00", "24:00")]);
    // Monday 23:00 New York is Tuesday 04:00Z: listed when asked about Tuesday UTC.
    let a = ask(&r, Mode::Free, 60, "2027-03-02T00:00:00Z", "2027-03-03T00:00:00Z", &[], &[]);
    assert_eq!(starts(&offered(&a)), ["2027-03-02T04:00Z"]);
    let monday = Utc.with_ymd_and_hms(2027, 3, 1, 0, 0, 0).unwrap();
    let a = Ask { from: monday, to: monday + Duration::hours(24), ..a };
    assert!(offered(&a).is_empty());
}
