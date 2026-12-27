//! `find_free_time`: the gaps between the user's events within working hours.
//! Events come from the calendar listing (the server's `calendar::events::list`),
//! whose times are either instants (`…Z`, `+01:00`) or floating local times
//! (`2027-01-04T18:00:00`, in the event's own zone when it has one, else the
//! zone asked for); all-day events are dates.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

/// A time as the calendar stores it, as an instant. Floating times are in
/// `zone`. A bare date is its midnight.
pub fn parse_time(s: &str, zone: Tz) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M"))
        .ok()
        .or_else(|| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)))?;
    zone.from_local_datetime(&naive).earliest().map(|t| t.with_timezone(&Utc))
}

/// What the search looks at.
pub struct Window {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub zone: Tz,
    pub day_start: NaiveTime,
    pub day_end: NaiveTime,
    pub weekends: bool,
    pub min_length: Duration,
    pub max_results: usize,
}

/// Free stretches at least `min_length` long, within working hours on the
/// days asked for, outside every busy interval; the earliest first.
pub fn free_slots(mut busy: Vec<(DateTime<Utc>, DateTime<Utc>)>, w: &Window) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
    busy.retain(|(s, e)| e > s);
    busy.sort();
    let mut out = Vec::new();
    let mut day = w.start.with_timezone(&w.zone).date_naive();
    let last = w.end.with_timezone(&w.zone).date_naive();
    while day <= last && out.len() < w.max_results {
        let weekend = matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
        if w.weekends || !weekend {
            let open = w.zone.from_local_datetime(&day.and_time(w.day_start)).earliest().map(|t| t.with_timezone(&Utc));
            let close = w.zone.from_local_datetime(&day.and_time(w.day_end)).latest().map(|t| t.with_timezone(&Utc));
            if let (Some(open), Some(close)) = (open, close) {
                let mut cursor = open.max(w.start);
                let close = close.min(w.end);
                for (s, e) in &busy {
                    if *e <= cursor || *s >= close {
                        continue;
                    }
                    if *s > cursor && *s - cursor >= w.min_length {
                        out.push((cursor, *s));
                    }
                    cursor = cursor.max(*e);
                }
                if close > cursor && close - cursor >= w.min_length {
                    out.push((cursor, close));
                }
            }
        }
        day = match day.succ_opt() {
            Some(d) => d,
            None => break,
        };
    }
    out.truncate(w.max_results);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn window(start: &str, end: &str) -> Window {
        Window {
            start: utc(start),
            end: utc(end),
            zone: chrono_tz::Europe::Stockholm,
            day_start: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            day_end: NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            weekends: false,
            min_length: Duration::minutes(30),
            max_results: 10,
        }
    }

    #[test]
    fn floating_and_instant_times_parse() {
        let z = chrono_tz::Europe::Stockholm;
        assert_eq!(parse_time("2027-01-04T18:00:00", z), Some(utc("2027-01-04T17:00:00Z")));
        assert_eq!(parse_time("2027-01-04T18:00:00Z", z), Some(utc("2027-01-04T18:00:00Z")));
        assert_eq!(parse_time("2027-01-04", z), Some(utc("2027-01-03T23:00:00Z")));
        assert_eq!(parse_time("soon", z), None);
    }

    #[test]
    fn gaps_between_meetings_within_working_hours() {
        // Monday 4 Jan 2027, Stockholm (UTC+1): busy 10–11 and 11:30–16:45 local.
        let busy = vec![
            (utc("2027-01-04T09:00:00Z"), utc("2027-01-04T10:00:00Z")),
            (utc("2027-01-04T10:30:00Z"), utc("2027-01-04T15:45:00Z")),
        ];
        let slots = free_slots(busy, &window("2027-01-04T00:00:00Z", "2027-01-04T23:00:00Z"));
        assert_eq!(slots, vec![
            (utc("2027-01-04T08:00:00Z"), utc("2027-01-04T09:00:00Z")),
            (utc("2027-01-04T10:00:00Z"), utc("2027-01-04T10:30:00Z")),
        ], "the 15 minutes before five are too short");
    }

    #[test]
    fn weekends_are_skipped_unless_asked_and_results_capped() {
        // Sat 2 – Mon 4 Jan 2027: only Monday.
        let slots = free_slots(vec![], &window("2027-01-02T00:00:00Z", "2027-01-04T23:00:00Z"));
        assert_eq!(slots, vec![(utc("2027-01-04T08:00:00Z"), utc("2027-01-04T16:00:00Z"))]);
        let mut w = window("2027-01-02T00:00:00Z", "2027-01-04T23:00:00Z");
        w.weekends = true;
        w.max_results = 2;
        assert_eq!(free_slots(vec![], &w).len(), 2);
    }
}
