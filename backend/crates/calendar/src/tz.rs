//! Time zones of iCalendar data (`TZID=`): an IANA name, one hidden in a
//! longer id (`/mozilla.org/20050126_1/Europe/Stockholm`), a Windows name
//! (Outlook: `W. Europe Standard Time`), or, for anything else, the zone
//! whose offsets match the object's own VTIMEZONE in the current year.
//! VTIMEZONE rules are evaluated only in their simple shape (one STANDARD
//! and at most one DAYLIGHT, yearly `BYMONTH` + `BYDAY`); the `rrule` crate
//! never runs on them.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use ical::parser::ical::component::{IcalTimeZone, IcalTimeZoneTransitionType};

/// Windows zone names (CLDR windowsZones, territory 001) for the zones
/// Outlook writes most; anything else goes through its VTIMEZONE.
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("UTC", "UTC"),
    ("Coordinated Universal Time", "UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("Romance Standard Time", "Europe/Paris"),
    ("FLE Standard Time", "Europe/Kiev"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Morocco Standard Time", "Africa/Casablanca"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("India Standard Time", "Asia/Kolkata"),
    ("Sri Lanka Standard Time", "Asia/Colombo"),
    ("Nepal Standard Time", "Asia/Kathmandu"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Central Standard Time", "America/Chicago"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("Eastern Standard Time", "America/New_York"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
    ("Azores Standard Time", "Atlantic/Azores"),
];

/// The zone a TZID names, without looking at a VTIMEZONE.
pub fn resolve_tzid(tzid: &str) -> Option<Tz> {
    let id = tzid.trim().trim_matches('"').trim();
    if id.is_empty() || id.len() > 200 {
        return None;
    }
    if let Ok(tz) = id.parse::<Tz>() {
        return Some(tz);
    }
    if let Some((_, iana)) = WINDOWS_ZONES.iter().find(|(w, _)| w.eq_ignore_ascii_case(id)) {
        return iana.parse().ok();
    }
    // An IANA name at the end of a longer id: the last three, then two segments.
    let parts: Vec<&str> = id.split('/').filter(|s| !s.is_empty()).collect();
    for n in [3, 2] {
        if parts.len() >= n
            && let Ok(tz) = parts[parts.len() - n..].join("/").parse::<Tz>()
        {
            return Some(tz);
        }
    }
    None
}

/// How a TZID was read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resolved {
    /// Named (IANA, Windows, or in a longer id).
    Named(Tz),
    /// Matched by the offsets of the object's VTIMEZONE.
    Matched(Tz),
    /// Nothing matched: read as UTC.
    Unknown,
}

impl Resolved {
    pub fn zone(self) -> Tz {
        match self {
            Resolved::Named(tz) | Resolved::Matched(tz) => tz,
            Resolved::Unknown => chrono_tz::UTC,
        }
    }
}

/// A TZID, with the VTIMEZONE of the same id when the name says nothing.
/// `prefer`: the zone to pick among equal matches (the user's).
pub fn resolve(tzid: &str, vtimezone: Option<&IcalTimeZone>, prefer: Option<Tz>) -> Resolved {
    if let Some(tz) = resolve_tzid(tzid) {
        return Resolved::Named(tz);
    }
    vtimezone.and_then(Rules::from_vtimezone).and_then(|r| r.matching_zone(prefer)).map_or(Resolved::Unknown, Resolved::Matched)
}

/// A VTIMEZONE in its simple shape: offsets in seconds east of UTC and, with
/// daylight saving, when it starts and ends.
#[derive(Debug, Clone, PartialEq)]
struct Rules {
    standard: i32,
    daylight: Option<Daylight>,
}

#[derive(Debug, Clone, PartialEq)]
struct Daylight {
    offset: i32,
    /// Starts (into daylight time) and ends (back to standard), when the
    /// rules say: (month, nth weekday, weekday, local time).
    start: Option<YearlyRule>,
    end: Option<YearlyRule>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct YearlyRule {
    month: u32,
    /// 1..=5 or -1 (last).
    nth: i32,
    weekday: chrono::Weekday,
    /// Seconds after local midnight.
    at: u32,
}

impl YearlyRule {
    fn parse(rrule: &str, dtstart: Option<&str>) -> Option<Self> {
        let mut month = None;
        let mut byday = None;
        for part in rrule.split(';') {
            let (k, v) = part.split_once('=')?;
            match k.to_ascii_uppercase().as_str() {
                "FREQ" if !v.eq_ignore_ascii_case("YEARLY") => return None,
                "BYMONTH" => month = v.parse::<u32>().ok().filter(|m| (1..=12).contains(m)),
                "BYDAY" => byday = Some(v.to_ascii_uppercase()),
                "FREQ" | "UNTIL" | "INTERVAL" | "WKST" => {}
                _ => return None,
            }
        }
        let byday = byday?;
        let (n, day) = byday.split_at(byday.len().checked_sub(2)?);
        let weekday = match day {
            "MO" => chrono::Weekday::Mon,
            "TU" => chrono::Weekday::Tue,
            "WE" => chrono::Weekday::Wed,
            "TH" => chrono::Weekday::Thu,
            "FR" => chrono::Weekday::Fri,
            "SA" => chrono::Weekday::Sat,
            "SU" => chrono::Weekday::Sun,
            _ => return None,
        };
        let nth: i32 = n.trim_start_matches('+').parse().ok().filter(|n: &i32| (1..=5).contains(n) || *n == -1)?;
        let at = dtstart
            .and_then(|d| NaiveDateTime::parse_from_str(d.trim(), "%Y%m%dT%H%M%S").ok())
            .map_or(7200, |d| d.time().num_seconds_from_midnight());
        Some(YearlyRule { month: month?, nth, weekday, at })
    }

    /// The local date-time it falls on in `year`.
    fn in_year(&self, year: i32) -> Option<NaiveDateTime> {
        let day = if self.nth > 0 {
            NaiveDate::from_weekday_of_month_opt(year, self.month, self.weekday, self.nth as u8)?
        } else {
            let (y, m) = if self.month == 12 { (year + 1, 1) } else { (year, self.month + 1) };
            let mut d = NaiveDate::from_ymd_opt(y, m, 1)?.pred_opt()?;
            while d.weekday() != self.weekday {
                d = d.pred_opt()?;
            }
            d
        };
        Some(day.and_hms_opt(0, 0, 0)? + chrono::Duration::seconds(i64::from(self.at)))
    }
}


/// `+0100`, `-0530`, `+013045` in seconds.
fn parse_offset(v: &str) -> Option<i32> {
    let v = v.trim();
    let (sign, digits) = match v.as_bytes().first()? {
        b'+' => (1, &v[1..]),
        b'-' => (-1, &v[1..]),
        _ => return None,
    };
    if !(digits.len() == 4 || digits.len() == 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h: i32 = digits[0..2].parse().ok()?;
    let m: i32 = digits[2..4].parse().ok()?;
    let s: i32 = digits.get(4..6).map_or(Some(0), |s| s.parse().ok())?;
    (h <= 23 && m <= 59 && s <= 59).then_some(sign * (h * 3600 + m * 60 + s))
}

impl Rules {
    fn from_vtimezone(v: &IcalTimeZone) -> Option<Self> {
        // The newest observance of each kind (by DTSTART); old ones are history.
        let newest = |daylight: bool| {
            v.transitions
                .iter()
                .filter(|t| matches!(t.transition, IcalTimeZoneTransitionType::DAYLIGHT) == daylight)
                .max_by_key(|t| prop(&t.properties, "DTSTART").unwrap_or_default().to_string())
        };
        let std = newest(false);
        let dst = newest(true);
        if v.transitions.len() > 50 {
            return None;
        }
        let std = std.or(dst)?;
        let standard = parse_offset(prop(&std.properties, "TZOFFSETTO")?)?;
        let daylight = match dst {
            Some(d) if !std::ptr::eq(d, std) => {
                let offset = parse_offset(prop(&d.properties, "TZOFFSETTO")?)?;
                // No rule on a newest DAYLIGHT: daylight saving was abolished.
                prop(&d.properties, "RRULE").map(|rule| Daylight {
                    offset,
                    start: YearlyRule::parse(rule, prop(&d.properties, "DTSTART")),
                    end: prop(&std.properties, "RRULE").and_then(|r| YearlyRule::parse(r, prop(&std.properties, "DTSTART"))),
                })
            }
            _ => None,
        };
        Some(Rules { standard, daylight })
    }

    /// The offset at a UTC instant, by these rules; `None` when the rules
    /// cannot say (no BYMONTH/BYDAY).
    fn offset_at(&self, at: NaiveDateTime) -> Option<i32> {
        let Some(d) = &self.daylight else { return Some(self.standard) };
        let (start, end) = (d.start?, d.end?);
        // Transition instants in UTC: local time minus the offset before it.
        let start_utc = start.in_year(at.year())? - chrono::Duration::seconds(i64::from(self.standard));
        let end_utc = end.in_year(at.year())? - chrono::Duration::seconds(i64::from(d.offset));
        let in_dst = if start_utc < end_utc { at >= start_utc && at < end_utc } else { at >= start_utc || at < end_utc };
        Some(if in_dst { d.offset } else { self.standard })
    }

    /// A zone with the same offsets as these rules over the current year
    /// (checked twice a month; with no known transition dates, in January
    /// and July only). `prefer` wins among equals.
    fn matching_zone(&self, prefer: Option<Tz>) -> Option<Tz> {
        let year = Utc::now().year();
        let samples: Vec<(NaiveDateTime, i32)> = {
            let mut s = Vec::new();
            let exact = self.offset_at(NaiveDate::from_ymd_opt(year, 1, 1)?.and_hms_opt(12, 0, 0)?).is_some();
            for month in 1..=12u32 {
                for day in [1u32, 15] {
                    let at = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(12, 0, 0)?;
                    match self.offset_at(at) {
                        Some(off) if exact => s.push((at, off)),
                        _ => {}
                    }
                }
            }
            if !exact {
                // Offsets only: standard in one half of the year, daylight in the other.
                let d = self.daylight.as_ref()?;
                let jan = NaiveDate::from_ymd_opt(year, 1, 15)?.and_hms_opt(12, 0, 0)?;
                let jul = NaiveDate::from_ymd_opt(year, 7, 15)?.and_hms_opt(12, 0, 0)?;
                let north = d.start.is_none_or(|r| r.month <= 6);
                if north {
                    s.extend([(jan, self.standard), (jul, d.offset)]);
                } else {
                    s.extend([(jan, d.offset), (jul, self.standard)]);
                }
            }
            s
        };
        let fits = |tz: &Tz| samples.iter().all(|(at, off)| tz.offset_from_utc_datetime(at).fix().local_minus_utc() == *off);
        if let Some(p) = prefer.filter(fits) {
            return Some(p);
        }
        // Region/City names before Etc/ and old aliases.
        let mut found: Option<Tz> = None;
        for tz in chrono_tz::TZ_VARIANTS.iter() {
            if fits(tz) {
                let name = tz.name();
                let good = name.contains('/') && !name.starts_with("Etc/") && name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                if good {
                    return Some(*tz);
                }
                found.get_or_insert(*tz);
            }
        }
        found
    }
}

fn prop<'a>(props: &'a [ical::property::Property], name: &str) -> Option<&'a str> {
    props.iter().find(|p| p.name.eq_ignore_ascii_case(name)).and_then(|p| p.value.as_deref())
}

/// A wall-clock time in `tz` as a UTC instant. A time skipped by the spring
/// change happens an hour later; an ambiguous one is the first.
pub fn to_utc(tz: Tz, wall: NaiveDateTime) -> Option<chrono::DateTime<Utc>> {
    tz.from_local_datetime(&wall)
        .earliest()
        .or_else(|| tz.from_local_datetime(&(wall + chrono::Duration::hours(1))).earliest())
        .map(|d| d.with_timezone(&Utc))
}

/// A Windows zone name for an IANA zone (what Microsoft Graph accepts for
/// writes): the table's own entry, else the table zone whose offset is the
/// same at every day of `year` (Europe/Stockholm → W. Europe Standard
/// Time). `None` when none matches.
pub fn windows_zone(tz: Tz, year: i32) -> Option<&'static str> {
    if let Some((w, _)) = WINDOWS_ZONES.iter().find(|(_, i)| *i == tz.name()) {
        return Some(w);
    }
    let offsets = |z: Tz| -> Vec<i32> {
        (0..365)
            .filter_map(|d| NaiveDate::from_yo_opt(year, d + 1))
            .map(|day| z.offset_from_utc_datetime(&day.and_hms_opt(12, 0, 0).unwrap_or_default()).fix().local_minus_utc())
            .collect()
    };
    let want = offsets(tz);
    WINDOWS_ZONES
        .iter()
        .filter(|(w, _)| *w != "Coordinated Universal Time")
        .find(|(_, iana)| iana.parse::<Tz>().is_ok_and(|z| offsets(z) == want))
        .map(|(w, _)| *w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_for_graph_writes() {
        assert_eq!(windows_zone(chrono_tz::Europe::Berlin, 2027), Some("W. Europe Standard Time"));
        assert_eq!(windows_zone(chrono_tz::Europe::Stockholm, 2027), Some("W. Europe Standard Time"));
        assert_eq!(windows_zone(chrono_tz::America::New_York, 2027), Some("Eastern Standard Time"));
        assert_eq!(windows_zone(chrono_tz::UTC, 2027), Some("UTC"));
        assert_eq!(windows_zone(chrono_tz::Asia::Kathmandu, 2027), Some("Nepal Standard Time"));
        assert_eq!(windows_zone(chrono_tz::Pacific::Chatham, 2027), None);
    }

    fn vtimezone(text: &str) -> IcalTimeZone {
        let wrapped = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{text}END:VCALENDAR\r\n");
        let cal = ical::IcalParser::new(std::io::BufReader::new(wrapped.as_bytes())).next().unwrap().unwrap();
        cal.timezones.into_iter().next().unwrap()
    }

    #[test]
    fn names_resolve() {
        assert_eq!(resolve_tzid("Europe/Stockholm"), Some(chrono_tz::Europe::Stockholm));
        assert_eq!(resolve_tzid("\"Europe/Stockholm\""), Some(chrono_tz::Europe::Stockholm));
        assert_eq!(resolve_tzid("/mozilla.org/20050126_1/Europe/Stockholm"), Some(chrono_tz::Europe::Stockholm));
        assert_eq!(resolve_tzid("/citadel.org/20190914_1/America/Argentina/Buenos_Aires"), Some(chrono_tz::America::Argentina::Buenos_Aires));
        assert_eq!(resolve_tzid("W. Europe Standard Time"), Some(chrono_tz::Europe::Berlin));
        assert_eq!(resolve_tzid("eastern standard time"), Some(chrono_tz::America::New_York));
        assert_eq!(resolve_tzid("(UTC+01:00) Amsterdam, Berlin, Bern, Rome, Stockholm, Vienna"), None);
        assert_eq!(resolve_tzid(""), None);
    }

    #[test]
    fn every_windows_zone_is_known() {
        for (w, iana) in WINDOWS_ZONES {
            assert!(iana.parse::<Tz>().is_ok(), "{w} → {iana}");
        }
    }

    const OUTLOOK_CET: &str = "BEGIN:VTIMEZONE\r\nTZID:(UTC+01:00) Amsterdam\\, Berlin\\, Bern\\, Rome\\, Stockholm\\, Vienna\r\n\
BEGIN:STANDARD\r\nDTSTART:16010101T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n";

    #[test]
    fn an_unknown_tzid_matches_by_its_vtimezone() {
        let v = vtimezone(OUTLOOK_CET);
        let r = resolve("(UTC+01:00) Amsterdam, Berlin, Bern, Rome, Stockholm, Vienna", Some(&v), None);
        let Resolved::Matched(tz) = r else { panic!("{r:?}") };
        // Any zone with the EU rules will do; the user's own is preferred.
        let at = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap().and_hms_opt(12, 0, 0).unwrap();
        assert_eq!(tz.offset_from_utc_datetime(&at).fix().local_minus_utc(), 7200);
        assert!(tz.name().contains('/') && !tz.name().starts_with("Etc/"), "{}", tz.name());
        assert_eq!(
            resolve("Custom", Some(&v), Some(chrono_tz::Europe::Stockholm)),
            Resolved::Matched(chrono_tz::Europe::Stockholm)
        );
        // New York's rules do not fit.
        assert_ne!(resolve("Custom", Some(&v), Some(chrono_tz::America::New_York)), Resolved::Matched(chrono_tz::America::New_York));
    }

    #[test]
    fn a_fixed_offset_and_nothing_at_all() {
        let v = vtimezone(
            "BEGIN:VTIMEZONE\r\nTZID:Custom+0530\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n",
        );
        let r = resolve("Custom+0530", Some(&v), None);
        let at = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(r.zone().offset_from_utc_datetime(&at).fix().local_minus_utc(), 19800);
        assert_eq!(resolve("Nowhere/Special", None, None), Resolved::Unknown);
        assert_eq!(Resolved::Unknown.zone(), chrono_tz::UTC);
    }

    #[test]
    fn wall_clock_to_utc_across_changes() {
        let sthlm = chrono_tz::Europe::Stockholm;
        let t = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
        assert_eq!(to_utc(sthlm, t("2026-01-10T09:00")).unwrap().to_rfc3339(), "2026-01-10T08:00:00+00:00");
        assert_eq!(to_utc(sthlm, t("2026-07-10T09:00")).unwrap().to_rfc3339(), "2026-07-10T07:00:00+00:00");
        // 02:30 on 29 March 2026 does not exist in Stockholm: 03:30 summer time.
        assert_eq!(to_utc(sthlm, t("2026-03-29T02:30")).unwrap().to_rfc3339(), "2026-03-29T01:30:00+00:00");
    }
}
