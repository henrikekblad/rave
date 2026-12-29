use ical::parser::ical::component::IcalCalendar;
use ical::IcalParser;
use std::io::BufReader;

use crate::db::calendar::CreateEvent;

/// Limits for an imported `.ics` file (`POST /api/calendar/events/import-ics`
/// and invitations). A file over a limit is refused; a field over its limit
/// is shortened or dropped.
pub const MAX_ICS_BYTES: usize = 2 * 1024 * 1024;
/// Events in one file.
pub const MAX_EVENTS: usize = 5_000;
/// VALARMs looked at per event (the first usable one becomes the reminder).
pub const MAX_ALARMS_PER_EVENT: usize = 5;
/// VALARMs in the whole file.
pub const MAX_ALARMS: usize = 10_000;
/// Longest description kept, in bytes (cut at a character boundary).
pub const MAX_DESCRIPTION_BYTES: usize = 32 * 1024;
/// Longest title and location kept, in characters.
pub const MAX_TEXT_CHARS: usize = 1_000;
/// Longest UID and RRULE accepted (an event with a longer UID is skipped, a
/// longer rule is dropped and the event imported once).
pub const MAX_UID_LEN: usize = 1_000;
pub const MAX_RRULE_LEN: usize = 1_000;
/// Attendees kept per event.
pub const MAX_ATTENDEES: usize = 500;
/// Reminders further ahead than four weeks never fire (see `calendar::reminders`).
const MAX_REMINDER_MINUTES: i64 = 28 * 24 * 60;
/// Years an event may start in.
const YEARS: std::ops::RangeInclusive<i32> = 1900..=2200;

/// Parse iCalendar text and return a list of events ready for database insertion.
pub fn parse_ics(ics_text: &str) -> Result<Vec<CreateEvent>, String> {
    if ics_text.len() > MAX_ICS_BYTES {
        return Err(format!("the file is larger than {} MB", MAX_ICS_BYTES / (1024 * 1024)));
    }
    let reader = BufReader::new(ics_text.as_bytes());
    let parser = IcalParser::new(reader);

    let mut events = Vec::new();
    let mut seen_events = 0usize;
    let mut seen_alarms = 0usize;

    for calendar_result in parser {
        let calendar: IcalCalendar =
            calendar_result.map_err(|e| format!("Failed to parse ICS: {e}"))?;

        seen_events += calendar.events.len();
        if seen_events > MAX_EVENTS {
            return Err(format!("more than {MAX_EVENTS} events"));
        }
        seen_alarms += calendar.events.iter().map(|e| e.alarms.len()).sum::<usize>();
        if seen_alarms > MAX_ALARMS {
            return Err(format!("more than {MAX_ALARMS} alarms"));
        }

        // A changed occurrence (RECURRENCE-ID) beside its series' master is
        // part of that series, which these rows cannot hold, not an event of
        // its own: Google's export writes moved occurrences that way. One
        // alone (an invitation to one occurrence) is the whole event.
        let prop = |v: &ical::parser::ical::component::IcalEvent, name: &str| {
            v.properties.iter().find(|p| p.name == name).and_then(|p| p.value.clone())
        };
        let masters: std::collections::HashSet<String> = calendar
            .events
            .iter()
            .filter(|v| prop(v, "RECURRENCE-ID").is_none())
            .filter_map(|v| prop(v, "UID"))
            .collect();

        for vevent in calendar.events {
            if prop(&vevent, "RECURRENCE-ID").is_some() && prop(&vevent, "UID").is_some_and(|u| masters.contains(&u)) {
                continue;
            }
            let mut title = String::new();
            let mut description = String::new();
            let mut location = String::new();
            let mut start_time = String::new();
            let mut end_time = String::new();
            let mut all_day = false;
            let mut uid = None;
            let mut rrule = None;
            let mut organizer = String::new();
            let mut attendees: Vec<String> = Vec::new();
            let mut url = None;
            let mut time_zone = None;

            for prop in &vevent.properties {
                let value = prop.value.as_deref().unwrap_or("");

                match prop.name.as_str() {
                    "SUMMARY" => {
                        title = clip_chars(value, MAX_TEXT_CHARS);
                    }
                    "DESCRIPTION" => {
                        description = clip_bytes(value, MAX_DESCRIPTION_BYTES);
                    }
                    "LOCATION" => {
                        location = clip_chars(value, MAX_TEXT_CHARS);
                    }
                    "DTSTART" => {
                        let parsed = parse_ical_datetime(value, &prop.params);
                        all_day = is_date_only(value);
                        start_time = parsed;
                        time_zone = crate::db::calendar::valid_time_zone(param(&prop.params, "TZID"));
                    }
                    "DTEND" => {
                        end_time = parse_ical_datetime(value, &prop.params);
                    }
                    "UID" => {
                        uid = Some(value.to_string());
                    }
                    "RRULE" if value.len() <= MAX_RRULE_LEN => {
                        rrule = Some(value.to_string());
                    }
                    "ORGANIZER" => {
                        organizer = clip_chars(&extract_email_from_cal_address(value), MAX_TEXT_CHARS);
                    }
                    "ATTENDEE" if attendees.len() < MAX_ATTENDEES => {
                        attendees.push(clip_chars(&extract_email_from_cal_address(value), MAX_TEXT_CHARS));
                    }
                    // Shown as a link: http(s) only.
                    "URL" => {
                        url = super::safe_link(value, false);
                    }
                    _ => {}
                }
            }

            if title.is_empty() {
                title = "(No title)".to_string();
            }

            if start_time.is_empty() {
                // Skip events without a start time
                continue;
            }
            if uid.as_ref().is_some_and(|u| u.len() > MAX_UID_LEN) {
                continue;
            }
            let start = crate::db::calendar::parse_stored_time(&start_time);
            if !start.is_some_and(|(s, _)| YEARS.contains(&chrono::Datelike::year(&s))) {
                continue;
            }

            // No end, or one before the start: the event ends where it starts.
            let end = crate::db::calendar::parse_stored_time(&end_time);
            if end.is_none() || end.map(|e| e.0) < start.map(|s| s.0) {
                end_time = start_time.clone();
            }

            let attendees_json =
                serde_json::to_string(&attendees).unwrap_or_else(|_| "[]".to_string());

            events.push(CreateEvent {
                title,
                description,
                location,
                start_time,
                end_time,
                all_day,
                recurrence_rule: rrule,
                attendees: attendees_json,
                organizer,
                status: "confirmed".to_string(),
                source: "ics".to_string(),
                source_uid: uid,
                source_message_uid: None,
                source_message_folder: None,
                meeting_url: url,
                color: None,
                reminder_minutes: if all_day { None } else { reminder_minutes(&vevent.alarms) },
                // Floating and TZID times are stored as wall-clock times; the
                // zone tells reminders when they happen.
                time_zone,
            });
        }
    }

    Ok(events)
}

fn param<'a>(params: &'a Option<Vec<(String, Vec<String>)>>, name: &str) -> Option<&'a str> {
    params.as_ref()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))?.1.first().map(String::as_str)
}

/// Minutes before the start of the first usable alarm among the first
/// `MAX_ALARMS_PER_EVENT`: a DISPLAY or AUDIO alarm (not EMAIL or PROCEDURE)
/// with a trigger relative to the start, at most four weeks ahead. REPEAT and
/// alarm attachments are ignored.
fn reminder_minutes(alarms: &[ical::parser::ical::component::IcalAlarm]) -> Option<i64> {
    alarms.iter().take(MAX_ALARMS_PER_EVENT).find_map(|alarm| {
        let prop = |name: &str| alarm.properties.iter().find(|p| p.name.eq_ignore_ascii_case(name));
        let action = prop("ACTION").and_then(|p| p.value.as_deref()).unwrap_or("DISPLAY");
        if !action.eq_ignore_ascii_case("DISPLAY") && !action.eq_ignore_ascii_case("AUDIO") {
            return None;
        }
        let trigger = prop("TRIGGER")?;
        if param(&trigger.params, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME"))
            || param(&trigger.params, "RELATED").is_some_and(|v| v.eq_ignore_ascii_case("END"))
        {
            return None;
        }
        let seconds = parse_duration_seconds(trigger.value.as_deref()?)?;
        // A trigger before the start is negative; one after it does not remind.
        let minutes = (-seconds).div_euclid(60);
        (seconds <= 0 && minutes <= MAX_REMINDER_MINUTES).then_some(minutes)
    })
}

/// An RFC 5545 duration (`-PT15M`, `P1DT2H`, `-P1W`) in seconds.
pub fn parse_duration_seconds(value: &str) -> Option<i64> {
    let value = value.trim();
    let (sign, rest) = match value.as_bytes().first()? {
        b'-' => (-1, &value[1..]),
        b'+' => (1, &value[1..]),
        _ => (1, value),
    };
    let rest = rest.strip_prefix(['P', 'p'])?;
    let mut total: i64 = 0;
    let mut number = String::new();
    let mut in_time = false;
    let mut units = 0;
    for c in rest.chars() {
        match c.to_ascii_uppercase() {
            '0'..='9' if number.len() < 9 => number.push(c),
            'T' if number.is_empty() => in_time = true,
            unit @ ('W' | 'D' | 'H' | 'M' | 'S') => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                let secs = match (unit, in_time) {
                    ('W', false) => 7 * 86_400,
                    ('D', false) => 86_400,
                    ('H', true) => 3_600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                total = total.checked_add(n.checked_mul(secs)?)?;
                units += 1;
            }
            _ => return None,
        }
    }
    (number.is_empty() && units > 0).then_some(sign * total)
}

pub fn clip_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

pub fn clip_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Check if a DTSTART/DTEND value is date-only (no time component).
fn is_date_only(value: &str) -> bool {
    // Date-only values are 8 characters: YYYYMMDD
    // Date-time values are at least 15: YYYYMMDDTHHmmSS
    value.len() == 8 && value.chars().all(|c| c.is_ascii_digit())
}

/// Parse an iCalendar date/datetime value to ISO 8601 format.
fn parse_ical_datetime(
    value: &str,
    params: &Option<Vec<(String, Vec<String>)>>,
) -> String {
    // Check for TZID parameter
    let _tzid = params.as_ref().and_then(|ps| {
        ps.iter()
            .find(|(k, _)| k == "TZID")
            .and_then(|(_, v)| v.first())
            .cloned()
    });

    let value = value.trim();

    if value.len() == 8 && value.chars().all(|c| c.is_ascii_digit()) {
        // Date only: YYYYMMDD -> YYYY-MM-DD
        return format!(
            "{}-{}-{}",
            &value[0..4],
            &value[4..6],
            &value[6..8]
        );
    }

    if value.len() >= 15 && value.contains('T') {
        // DateTime: YYYYMMDDTHHmmSS or YYYYMMDDTHHmmSSZ
        let date_part = &value[0..8];
        let time_part = &value[9..];

        let year = &date_part[0..4];
        let month = &date_part[4..6];
        let day = &date_part[6..8];

        let hour = &time_part[0..2];
        let min = &time_part[2..4];
        let sec = if time_part.len() >= 6 {
            &time_part[4..6]
        } else {
            "00"
        };

        let is_utc = value.ends_with('Z');
        let suffix = if is_utc { "Z" } else { "" };

        return format!("{year}-{month}-{day}T{hour}:{min}:{sec}{suffix}");
    }

    // Fallback: return as-is
    value.to_string()
}

/// Extract email address from a cal-address value (e.g., "mailto:user@example.com").
fn extract_email_from_cal_address(value: &str) -> String {
    if let Some(stripped) = value.strip_prefix("mailto:") {
        stripped.to_string()
    } else if let Some(stripped) = value.strip_prefix("MAILTO:") {
        stripped.to_string()
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ICS: &str = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
DTSTART:20250306T090000Z
DTEND:20250306T100000Z
SUMMARY:Team Meeting
DESCRIPTION:Weekly team sync
LOCATION:Conference Room A
UID:event-123@example.com
ORGANIZER:mailto:boss@example.com
ATTENDEE:mailto:alice@example.com
ATTENDEE:mailto:bob@example.com
URL:https://zoom.us/j/12345
END:VEVENT
END:VCALENDAR"#;

    #[test]
    fn test_parse_basic_event() {
        let events = parse_ics(SAMPLE_ICS).unwrap();
        assert_eq!(events.len(), 1);

        let event = &events[0];
        assert_eq!(event.title, "Team Meeting");
        assert_eq!(event.description, "Weekly team sync");
        assert_eq!(event.location, "Conference Room A");
        assert_eq!(event.start_time, "2025-03-06T09:00:00Z");
        assert_eq!(event.end_time, "2025-03-06T10:00:00Z");
        assert!(!event.all_day);
        assert_eq!(event.organizer, "boss@example.com");
        assert_eq!(
            event.source_uid.as_deref(),
            Some("event-123@example.com")
        );
        assert_eq!(event.meeting_url.as_deref(), Some("https://zoom.us/j/12345"));
        assert_eq!(event.source, "ics");

        let attendees: Vec<String> = serde_json::from_str(&event.attendees).unwrap();
        assert_eq!(attendees.len(), 2);
        assert!(attendees.contains(&"alice@example.com".to_string()));
        assert!(attendees.contains(&"bob@example.com".to_string()));
    }

    #[test]
    fn test_parse_all_day_event() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
DTSTART;VALUE=DATE:20250306
DTEND;VALUE=DATE:20250307
SUMMARY:All Day Event
UID:allday-1@example.com
END:VEVENT
END:VCALENDAR"#;

        let events = parse_ics(ics).unwrap();
        assert_eq!(events.len(), 1);
        assert!(events[0].all_day);
        assert_eq!(events[0].start_time, "2025-03-06");
        assert_eq!(events[0].end_time, "2025-03-07");
    }

    #[test]
    fn test_parse_multiple_events() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
DTSTART:20250306T090000Z
DTEND:20250306T100000Z
SUMMARY:Event 1
UID:e1@example.com
END:VEVENT
BEGIN:VEVENT
DTSTART:20250306T140000Z
DTEND:20250306T150000Z
SUMMARY:Event 2
UID:e2@example.com
END:VEVENT
END:VCALENDAR"#;

        let events = parse_ics(ics).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].title, "Event 1");
        assert_eq!(events[1].title, "Event 2");
    }

    #[test]
    fn changed_occurrences_go_with_their_series() {
        let moved = "BEGIN:VEVENT\r\nUID:s@example.com\r\nRECURRENCE-ID:20260310T090000Z\r\nDTSTART:20260310T110000Z\r\nDTEND:20260310T120000Z\r\nSUMMARY:Moved\r\nEND:VEVENT\r\n";
        let master = "BEGIN:VEVENT\r\nUID:s@example.com\r\nDTSTART:20260303T090000Z\r\nDTEND:20260303T100000Z\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:Series\r\nEND:VEVENT\r\n";
        // Before or after the master: the series alone.
        for text in [wrap(&format!("{moved}{master}")), wrap(&format!("{master}{moved}"))] {
            let events = parse_ics(&text).unwrap();
            assert_eq!(events.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Series"]);
        }
        // Invited to one occurrence only: that one is the event.
        let events = parse_ics(&wrap(moved)).unwrap();
        assert_eq!(events.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Moved"]);
    }

    fn wrap(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}END:VCALENDAR\r\n")
    }

    fn vevent(extra: &str) -> String {
        format!("BEGIN:VEVENT\r\nUID:e@example.com\r\nDTSTART:20260306T090000Z\r\nDTEND:20260306T100000Z\r\nSUMMARY:Event\r\n{extra}END:VEVENT\r\n")
    }

    #[test]
    fn links_other_than_http_are_dropped() {
        for (url, kept) in [
            ("javascript:alert(document.cookie)", None),
            ("data:text/html;base64,PHNjcmlwdD4=", None),
            ("https://meet.example.com/x", Some("https://meet.example.com/x")),
        ] {
            let events = parse_ics(&wrap(&vevent(&format!("URL:{url}\r\n")))).unwrap();
            assert_eq!(events[0].meeting_url.as_deref(), kept, "{url}");
        }
    }

    #[test]
    fn oversized_files_and_fields_are_capped() {
        assert!(parse_ics(&" ".repeat(MAX_ICS_BYTES + 1)).unwrap_err().contains("larger"));

        let many: String = (0..=MAX_EVENTS).map(|i| format!("BEGIN:VEVENT\r\nUID:{i}@example.com\r\nDTSTART:20260306T090000Z\r\nEND:VEVENT\r\n")).collect();
        assert!(parse_ics(&wrap(&many)).unwrap_err().contains("events"));

        let alarm = "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n";
        let alarms: String = (0..MAX_ALARMS / 3 + 1).map(|i| format!("BEGIN:VEVENT\r\nUID:{i}@example.com\r\nDTSTART:20260306T090000Z\r\n{alarm}{alarm}{alarm}END:VEVENT\r\n")).collect();
        assert!(parse_ics(&wrap(&alarms)).unwrap_err().contains("alarms"));

        let long = format!(
            "SUMMARY:{}\r\nDESCRIPTION:{}\r\nLOCATION:{}\r\nRRULE:FREQ=DAILY;BYHOUR={}\r\n",
            "t".repeat(5000),
            "å".repeat(40_000),
            "l".repeat(5000),
            "1,".repeat(600)
        );
        let e = &parse_ics(&wrap(&vevent(&long))).unwrap()[0];
        assert_eq!(e.title.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(e.location.chars().count(), MAX_TEXT_CHARS);
        assert!(e.description.len() <= MAX_DESCRIPTION_BYTES && e.description.len() > MAX_DESCRIPTION_BYTES - 2);
        assert_eq!(e.recurrence_rule, None, "an overlong rule is dropped");

        let long_uid = wrap(&format!("BEGIN:VEVENT\r\nUID:{}\r\nDTSTART:20260306T090000Z\r\nEND:VEVENT\r\n", "u".repeat(MAX_UID_LEN + 1)));
        assert!(parse_ics(&long_uid).unwrap().is_empty());
    }

    #[test]
    fn far_dates_are_skipped_and_ends_before_starts_fixed() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:18000101T090000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:b\r\nDTSTART:99990101T090000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20260306T090000Z\r\nDTEND:20260305T090000Z\r\nEND:VEVENT\r\n",
        );
        let events = parse_ics(&ics).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end_time, events[0].start_time);
    }

    #[test]
    fn the_first_usable_alarm_becomes_the_reminder() {
        let alarm = |action: &str, trigger: &str| format!("BEGIN:VALARM\r\nACTION:{action}\r\nTRIGGER{trigger}\r\nEND:VALARM\r\n");
        let reminder = |alarms: String| parse_ics(&wrap(&vevent(&alarms))).unwrap()[0].reminder_minutes;
        assert_eq!(reminder(alarm("DISPLAY", ":-PT15M")), Some(15));
        assert_eq!(reminder(alarm("AUDIO", ":-P1DT2H")), Some(26 * 60));
        assert_eq!(reminder(alarm("DISPLAY", ":PT0S")), Some(0));
        assert_eq!(reminder(alarm("EMAIL", ":-PT15M") + &*alarm("DISPLAY", ":-PT5M")), Some(5));
        assert_eq!(reminder(alarm("PROCEDURE", ":-PT15M")), None);
        assert_eq!(reminder(alarm("DISPLAY", ";VALUE=DATE-TIME:20260306T080000Z")), None);
        assert_eq!(reminder(alarm("DISPLAY", ";RELATED=END:-PT5M")), None);
        assert_eq!(reminder(alarm("DISPLAY", ":PT5M")), None, "after the start");
        assert_eq!(reminder(alarm("DISPLAY", ":-P5W")), None, "more than four weeks ahead");
        // Only the first five alarms are looked at.
        assert_eq!(reminder(alarm("EMAIL", ":-PT1M").repeat(5) + &*alarm("DISPLAY", ":-PT5M")), None);
    }

    #[test]
    fn tzid_is_kept_as_the_events_zone() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=Europe/Stockholm:20260306T090000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:y\r\nDTSTART;TZID=Customized Time Zone:20260306T090000\r\nEND:VEVENT\r\n");
        let events = parse_ics(&ics).unwrap();
        assert_eq!(events[0].start_time, "2026-03-06T09:00:00");
        assert_eq!(events[0].time_zone.as_deref(), Some("Europe/Stockholm"));
        assert_eq!(events[1].time_zone, None);
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration_seconds("-PT15M"), Some(-900));
        assert_eq!(parse_duration_seconds("P1W"), Some(7 * 86_400));
        assert_eq!(parse_duration_seconds("-P1DT1H1M1S"), Some(-(86_400 + 3_661)));
        for bad in ["", "P", "PT", "15M", "P1H", "PT1D", "P99999999999D", "-PT1X"] {
            assert_eq!(parse_duration_seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn test_parse_ical_datetime_utc() {
        assert_eq!(
            parse_ical_datetime("20250306T090000Z", &None),
            "2025-03-06T09:00:00Z"
        );
    }

    #[test]
    fn test_parse_ical_datetime_local() {
        assert_eq!(
            parse_ical_datetime("20250306T090000", &None),
            "2025-03-06T09:00:00"
        );
    }

    #[test]
    fn test_parse_ical_date_only() {
        assert_eq!(parse_ical_datetime("20250306", &None), "2025-03-06");
    }

    #[test]
    fn test_extract_email() {
        assert_eq!(
            extract_email_from_cal_address("mailto:user@example.com"),
            "user@example.com"
        );
        assert_eq!(
            extract_email_from_cal_address("MAILTO:user@example.com"),
            "user@example.com"
        );
        assert_eq!(
            extract_email_from_cal_address("user@example.com"),
            "user@example.com"
        );
    }
}
