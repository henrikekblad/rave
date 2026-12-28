//! Which times a page offers (pure: no database).
//!
//! The weekly times are on the page's clock ([`Rules::time_zone`]) and the
//! slots are instants: a slot at 09:00 stays at 09:00 across a daylight
//! saving change, a time the clock skips that day (02:30 when it springs
//! forward) is not offered, and one it passes twice is the first of the two.
//! A free-times slot lasts its duration in real time.
//!
//! - **Free times**: within each opening stretch, a slot starts every
//!   `step` minutes and must end within it; it is offered when no busy time
//!   (the owner's events and bookings) comes within `buffer_before` of its
//!   start or `buffer_after` of its end.
//! - **Fixed slots**: each stretch is one slot; it is shown with how many
//!   places are left (`capacity` minus the bookings that hold it); busy
//!   times in the chosen calendars close it.
//! - Both: not before `min_notice` from now, and not later than
//!   `horizon_days` ahead.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Serialize;

use super::{Mode, Rules, time_of};

/// A time offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slot {
    #[serde(serialize_with = "super::ser_utc")]
    pub start: DateTime<Utc>,
    #[serde(serialize_with = "super::ser_utc")]
    pub end: DateTime<Utc>,
    /// Places left (fixed slots; 1 for a free time).
    pub left: u32,
}

/// What the computation looks at.
pub struct Ask<'a> {
    pub rules: &'a Rules,
    pub mode: Mode,
    /// Free times: the length asked for (minutes); one of `rules.durations`.
    pub duration: u32,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub now: DateTime<Utc>,
    /// Busy times that block (merged or not).
    pub busy: &'a [(DateTime<Utc>, DateTime<Utc>)],
    /// Fixed slots: the bookings that hold places.
    pub taken: &'a [(DateTime<Utc>, DateTime<Utc>)],
}

/// The wall-clock time `minutes` after midnight of `day` on `zone` as an
/// instant: the first of two, none when the clock skips it. `1440` is the
/// next midnight.
pub fn local(zone: Tz, day: NaiveDate, minutes: u32) -> Option<DateTime<Utc>> {
    let (day, minutes) = if minutes >= 1440 { (day.succ_opt()?, minutes - 1440) } else { (day, minutes) };
    match zone.from_local_datetime(&day.and_time(time_of(minutes)?)) {
        LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
        LocalResult::Ambiguous(a, _) => Some(a.with_timezone(&Utc)),
        LocalResult::None => None,
    }
}

/// The end of a stretch: as [`local`], but a skipped time is the first
/// instant after the gap (an opening that ends at 02:30 on the night the
/// clock goes from 02:00 to 03:00 ends at 03:00).
fn local_end(zone: Tz, day: NaiveDate, minutes: u32) -> Option<DateTime<Utc>> {
    local(zone, day, minutes).or_else(|| (1..=180).find_map(|m| local(zone, day, minutes + m)))
}

fn overlaps(a: (DateTime<Utc>, DateTime<Utc>), b: &(DateTime<Utc>, DateTime<Utc>)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// The slots in `[ask.from, ask.to)`, earliest first.
pub fn offered(ask: &Ask) -> Vec<Slot> {
    let r = ask.rules;
    let zone = r.zone();
    let earliest = ask.now + Duration::minutes(i64::from(r.min_notice));
    let latest = ask.now + Duration::days(i64::from(r.horizon_days));
    let (from, to) = (ask.from.max(earliest), ask.to.min(latest));
    if to <= from {
        return Vec::new();
    }
    let before = Duration::minutes(i64::from(r.buffer_before));
    let after = Duration::minutes(i64::from(r.buffer_after));
    let blocked = |s: DateTime<Utc>, e: DateTime<Utc>| ask.busy.iter().any(|b| overlaps((s - before, e + after), b));
    let mut out = Vec::new();
    let mut day = from.with_timezone(&zone).date_naive().pred_opt().unwrap_or(NaiveDate::MIN);
    let last = to.with_timezone(&zone).date_naive();
    while day <= last {
        let weekday = day.weekday().num_days_from_monday() as u8;
        for span in r.weekly.iter().filter(|s| s.day == weekday) {
            let Some((a, b)) = span.minutes() else { continue };
            match ask.mode {
                Mode::Free => {
                    let Some(close) = local_end(zone, day, b) else { continue };
                    let len = Duration::minutes(i64::from(ask.duration));
                    let mut t = a;
                    while t + ask.duration <= b {
                        if let Some(s) = local(zone, day, t) {
                            let e = s + len;
                            if e <= close && s >= from && s < to && !blocked(s, e) {
                                out.push(Slot { start: s, end: e, left: 1 });
                            }
                        }
                        t += r.step.max(1);
                    }
                }
                Mode::Slots => {
                    let (Some(s), Some(e)) = (local(zone, day, a), local_end(zone, day, b)) else { continue };
                    if e <= s || s < from || s >= to || blocked(s, e) {
                        continue;
                    }
                    let held = ask.taken.iter().filter(|t| overlaps((s, e), t)).count() as u32;
                    out.push(Slot { start: s, end: e, left: r.capacity.saturating_sub(held) });
                }
            }
        }
        let Some(next) = day.succ_opt() else { break };
        day = next;
    }
    out.sort_by_key(|s| (s.start, s.end));
    out.dedup_by_key(|s| s.start);
    out
}

/// The slot starting at `start` if it is offered with a place left: what a
/// booking is checked against (in the write transaction that makes it).
pub fn slot_at(ask: &Ask, start: DateTime<Utc>) -> Option<Slot> {
    let ask = Ask { from: start - Duration::days(1), to: start + Duration::days(1), ..*ask };
    offered(&ask).into_iter().find(|s| s.start == start && s.left > 0)
}

/// Whether one more booking at `start` keeps the booker within the page's
/// limits; `mine`: their bookings on the page that hold a place.
pub fn within_limits(rules: &Rules, start: DateTime<Utc>, now: DateTime<Utc>, mine: &[(DateTime<Utc>, DateTime<Utc>)]) -> bool {
    let zone = rules.zone();
    let at = |t: DateTime<Utc>| t.with_timezone(&zone);
    let s = at(start);
    let week = s.iso_week();
    if let Some(max) = rules.max_per_week
        && mine.iter().filter(|(t, _)| at(*t).iso_week() == week).count() as u32 >= max
    {
        return false;
    }
    if let Some(max) = rules.max_per_month
        && mine.iter().filter(|(t, _)| at(*t).year() == s.year() && at(*t).month() == s.month()).count() as u32 >= max
    {
        return false;
    }
    if let Some(max) = rules.max_open
        && mine.iter().filter(|(_, e)| *e > now).count() as u32 >= max
    {
        return false;
    }
    true
}
