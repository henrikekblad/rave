//! The owner's busy times that block a page's slots, from the calendars the
//! page names (`Rules::busy_calendars`, as the calendar's quick list names
//! them), read in the owner's database:
//!
//! - Rave's own calendars (`rave:<id>`) through `calendar::freebusy`: the
//!   free/busy rules every other busy view uses (cancelled and transparent
//!   events are free, all-day events free unless marked busy).
//! - Calendars kept from elsewhere (`google:…`, `cal:<id>`: Google, CalDAV,
//!   Microsoft, subscriptions): their timed events that are not cancelled.
//!
//! A fixed-slots page's own bookings are counted from the bookings, not
//! from their events ([`for_page`] leaves those out), so one booking never
//! takes a place twice. So are a team page's (#331, [`for_team_owner`]):
//! its calendar holds the bookings of every host.
//!
//! A team page's other hosts' busy times are read in each host's own
//! database ([`for_host`]); only the intervals leave it.

use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;

use super::Mode;
use crate::db;
use crate::db::DbResult;

pub type Interval = (DateTime<Utc>, DateTime<Utc>);

/// The `source` of events made from bookings.
pub const EVENT_SOURCE: &str = "booking";

/// A key of the quick list's shape: `rave:<n>`, `cal:<n>`, `google:<n>:<id>`.
pub fn key_shape_ok(key: &str) -> bool {
    !key.starts_with("share:") && !key.starts_with("tasks:") && db::display_preferences::valid_calendar_quick_key(key)
}

fn own_id(key: &str) -> Option<i64> {
    key.strip_prefix("rave:")?.parse().ok()
}

/// Busy times of the page's calendars overlapping `[from, to)`.
/// `calendar`: the page's own calendar (always counted for free times;
/// for fixed slots only its events that are not bookings).
pub fn for_page(conn: &Connection, mode: Mode, calendar: i64, keys: &[String], from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Interval>> {
    let mut own: Vec<i64> = keys.iter().filter_map(|k| own_id(k)).filter(|id| *id != calendar).collect();
    let mut out: Vec<Interval> = Vec::new();
    match mode {
        Mode::Free => own.push(calendar),
        Mode::Slots => out.extend(non_booking_events(conn, calendar, from, to)?),
    }
    own.sort_unstable();
    own.dedup();
    out.extend(crate::calendar::freebusy::busy_in(conn, &own, from, to)?.into_iter().map(|p| (p.start, p.end)));
    let remote: Vec<&String> = keys.iter().filter(|k| own_id(k).is_none()).collect();
    if !remote.is_empty() {
        out.extend(remote_busy(conn, &remote, from, to)?);
    }
    Ok(out)
}

/// The owner's busy times on a team page: as a fixed-slots page reads them
/// (the page calendar's events that are not bookings, and the calendars
/// named), since the page's bookings are counted per host from the bookings.
pub fn for_team_owner(conn: &Connection, calendar: i64, keys: &[String], from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Interval>> {
    for_page(conn, Mode::Slots, calendar, keys, from, to)
}

/// A team page's host's busy times, in the host's database: the timed
/// events that are not cancelled in the calendar their bookings go into,
/// or (`all`) in all their own calendars and the calendars kept from
/// elsewhere. `ignore`: events not counted (the copies of a booking being
/// moved).
pub fn for_host(conn: &Connection, calendar: i64, all: bool, ignore: &[String], from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Interval>> {
    let zone = crate::calendar::freebusy::owner_zone(conn);
    let (lo, hi) = text_window(from, to);
    let ids: Option<Vec<i64>> = if all { None } else { Some(vec![calendar]) };
    let mut out = Vec::new();
    for e in db::calendar::list_events_in(conn, &lo, &hi, ids.as_deref())? {
        if e.all_day || e.status.eq_ignore_ascii_case("cancelled") || ignore.contains(&e.id) {
            continue;
        }
        let z = e.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(zone);
        let (Some(s), Some(x)) = (rave_calendar::free_time::parse_time(&e.start_time, z), rave_calendar::free_time::parse_time(&e.end_time, z)) else { continue };
        if x > s && s < to && x > from {
            out.push((s, x));
        }
    }
    if all {
        for e in crate::calendar::store::events_in_range(conn, &lo, &hi)? {
            if e.all_day || e.status.eq_ignore_ascii_case("cancelled") || !e.calendars.iter().any(|c| own_id(c).is_none() && key_shape_ok(c)) {
                continue;
            }
            let z = e.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(zone);
            let (Some(s), Some(x)) = (rave_calendar::free_time::parse_time(&e.start_time, z), rave_calendar::free_time::parse_time(&e.end_time, z)) else { continue };
            if x > s && s < to && x > from {
                out.push((s, x));
            }
        }
    }
    Ok(out)
}

/// The text window stored times are compared in: floating times on any
/// clock, two days either side (each is checked exactly after).
fn text_window(from: DateTime<Utc>, to: DateTime<Utc>) -> (String, String) {
    let fmt = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S").to_string();
    (fmt(from - Duration::days(2)), fmt(to + Duration::days(2)))
}

/// Timed events of the resource's own calendar that are not bookings (the
/// sauna closed for cleaning).
fn non_booking_events(conn: &Connection, calendar: i64, from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Interval>> {
    let zone = crate::calendar::freebusy::owner_zone(conn);
    let (lo, hi) = text_window(from, to);
    let mut out = Vec::new();
    for e in db::calendar::list_events_in(conn, &lo, &hi, Some(&[calendar]))? {
        if e.all_day || e.source == EVENT_SOURCE || e.status.eq_ignore_ascii_case("cancelled") {
            continue;
        }
        let z = e.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(zone);
        let (Some(s), Some(x)) = (rave_calendar::free_time::parse_time(&e.start_time, z), rave_calendar::free_time::parse_time(&e.end_time, z)) else { continue };
        if x > s && s < to && x > from {
            out.push((s, x));
        }
    }
    Ok(out)
}

/// Timed events of the other calendars named that are not cancelled.
fn remote_busy(conn: &Connection, keys: &[&String], from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Interval>> {
    let zone = crate::calendar::freebusy::owner_zone(conn);
    let (lo, hi) = text_window(from, to);
    let mut out = Vec::new();
    for e in crate::calendar::store::events_in_range(conn, &lo, &hi)? {
        if e.all_day || e.status.eq_ignore_ascii_case("cancelled") || !e.calendars.iter().any(|c| keys.contains(&c)) {
            continue;
        }
        let z = e.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(zone);
        let (Some(s), Some(x)) = (rave_calendar::free_time::parse_time(&e.start_time, z), rave_calendar::free_time::parse_time(&e.end_time, z)) else { continue };
        if x > s && s < to && x > from {
            out.push((s, x));
        }
    }
    Ok(out)
}
