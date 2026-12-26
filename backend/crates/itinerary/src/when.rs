//! Dates and times as the readers find them: ISO 8601 in passes, a day of
//! the year without the year in boarding passes, day, month (a number or a
//! name) and maybe a year in the text the rules read.

use chrono::{Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};

/// Years a booking may be in.
pub const YEARS: std::ops::RangeInclusive<i32> = 2000..=2100;

/// A time as found: the wall clock where it happens and its UTC offset when
/// given; or a date alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub local: NaiveDateTime,
    pub offset: Option<FixedOffset>,
    pub date_only: bool,
}

impl When {
    pub fn date(d: NaiveDate) -> When {
        When { local: d.and_time(NaiveTime::MIN), offset: None, date_only: true }
    }

    /// The wall clock as [`crate::Booking::start`] has it.
    pub fn wall(&self) -> String {
        if self.date_only { self.local.format("%Y-%m-%d").to_string() } else { self.local.format("%Y-%m-%dT%H:%M").to_string() }
    }

    /// The UTC offset in minutes.
    pub fn offset_minutes(&self) -> Option<i32> {
        self.offset.map(|o| o.local_minus_utc() / 60)
    }

    /// Seconds since the epoch: exact with an offset, the wall clock as UTC without.
    pub fn epoch(&self) -> i64 {
        match self.offset {
            Some(o) => self.local.and_utc().timestamp() - i64::from(o.local_minus_utc()),
            None => self.local.and_utc().timestamp(),
        }
    }
}

/// An ISO 8601 date or date and time (`2027-01-12`, `2027-01-12T07:05`,
/// `…:00Z`, `…+01:00`, `…+0100`, a space for the `T`, fractions of seconds).
pub fn parse_iso(s: &str) -> Option<When> {
    let s = s.trim();
    if s.len() < 10 || !s.is_char_boundary(10) {
        return None;
    }
    let date = NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").ok()?;
    if !YEARS.contains(&date.year()) {
        return None;
    }
    let rest = s[10..].trim_start_matches(['T', 't', ' ']);
    if rest.is_empty() {
        return Some(When::date(date));
    }
    let split = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(split);
    let clock = clock.trim();
    let clock = clock.split('.').next().unwrap_or(clock);
    let time = NaiveTime::parse_from_str(clock, "%H:%M:%S").or_else(|_| NaiveTime::parse_from_str(clock, "%H:%M")).ok()?;
    let offset = match zone.trim() {
        "" => None,
        "Z" | "z" => FixedOffset::east_opt(0),
        z => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let digits: String = z[1..].chars().filter(char::is_ascii_digit).collect();
            let (h, m) = match digits.len() {
                2 => (digits.parse::<i32>().ok()?, 0),
                4 => (digits[..2].parse::<i32>().ok()?, digits[2..].parse::<i32>().ok()?),
                _ => return None,
            };
            if h > 14 || m > 59 {
                return None;
            }
            FixedOffset::east_opt(sign * (h * 3600 + m * 60))
        }
    };
    Some(When { local: date.and_time(time), offset, date_only: false })
}

/// How many days before the mail's date a date without its year, read in
/// a confirmation's text, may be: a mail sent on the day, or dated in
/// another time zone, is still about this year's trip.
pub const DAYS_BEFORE_MAIL: i64 = 7;

/// How far after the mail's date a boarding pass's flight may be (days): a
/// boarding pass comes with check-in, days before the flight, not months.
pub const PASS_DAYS_AHEAD: i64 = 60;

/// The date of day `ordinal` (1–366) of a year, the year unknown (a
/// boarding pass without its date of issue): the one in the year around
/// `reference` (the mail's date) from [`PASS_DAYS_AHEAD`] days after it
/// back to 305 days before it. A pass is sent before the flight, but may be
/// forwarded or sent on long after it, so a date some weeks before the mail
/// is that past flight, not one next year. Day 366 only falls in a leap
/// year: when there is none in that span, nothing.
pub fn day_of_year_near(ordinal: u32, reference: NaiveDate) -> Option<NaiveDate> {
    if !(1..=366).contains(&ordinal) {
        return None;
    }
    // 365 days: a day of the year falls in it at most once.
    let latest = reference + Duration::days(PASS_DAYS_AHEAD);
    let earliest = latest - Duration::days(364);
    (earliest.year()..=latest.year())
        .filter_map(|y| NaiveDate::from_yo_opt(y, ordinal))
        .find(|d| (earliest..=latest).contains(d))
        .filter(|d| YEARS.contains(&d.year()))
}

/// The date of day `ordinal` in the year, given only the last digit of the
/// year (a boarding pass's date of issue): the latest such date not after
/// `reference` (it was issued before the mail was sent) and at most ten
/// years back.
pub fn day_of_decade_before(year_digit: u32, ordinal: u32, reference: NaiveDate) -> Option<NaiveDate> {
    if year_digit > 9 {
        return None;
    }
    let latest = reference + Duration::days(1);
    (latest.year() - 10..=latest.year())
        .rev()
        .filter(|y| y.rem_euclid(10) as u32 == year_digit)
        .filter_map(|y| NaiveDate::from_yo_opt(y, ordinal))
        .find(|d| *d <= latest)
}

/// The first day `ordinal` of a year on or after `from`.
pub fn day_of_year_from(ordinal: u32, from: NaiveDate) -> Option<NaiveDate> {
    (from.year()..=from.year() + 4).filter_map(|y| NaiveDate::from_yo_opt(y, ordinal)).find(|d| *d >= from)
}

/// Month names and their usual abbreviations in the languages of the
/// built-in rules (English, Swedish, German, French, Spanish, Italian,
/// Dutch, Danish/Norwegian), matched on a prefix of at least three letters.
const MONTHS: [&[&str]; 12] = [
    &["january", "januari", "januar", "janvier", "enero", "gennaio", "jan"],
    &["february", "februari", "februar", "février", "fevrier", "febrero", "febbraio", "feb", "fév", "fev"],
    &["march", "mars", "märz", "maerz", "marzo", "maart", "marts", "mar", "mär", "mrt"],
    &["april", "avril", "abril", "aprile", "apr", "avr", "abr"],
    &["may", "maj", "mai", "mayo", "maggio", "mei"],
    &["june", "juni", "juin", "junio", "giugno", "jun", "giu"],
    &["july", "juli", "juillet", "julio", "luglio", "jul", "juil", "lug"],
    &["august", "augusti", "août", "aout", "agosto", "augustus", "aug", "ago"],
    &["september", "septembre", "septiembre", "settembre", "sep", "sept", "set"],
    &["october", "oktober", "octobre", "octubre", "ottobre", "okt", "oct", "ott"],
    &["november", "novembre", "noviembre", "nov"],
    &["december", "dezember", "décembre", "decembre", "diciembre", "dicembre", "dec", "dez", "déc", "dic"],
];

/// A month as a number (`3`, `03`) or a name or abbreviation in one of the
/// languages above (`March`, `mars`, `Mär.`).
pub fn month(s: &str) -> Option<u32> {
    let s = s.trim().trim_end_matches('.').to_lowercase();
    if let Ok(n) = s.parse::<u32>() {
        return (1..=12).contains(&n).then_some(n);
    }
    if s.chars().count() < 3 {
        return None;
    }
    // Whole names first ("mars" is March, not a prefix of something else),
    // then abbreviations a name starts with.
    let exact = MONTHS.iter().position(|names| names.contains(&s.as_str()));
    let prefix = || MONTHS.iter().position(|names| names.iter().any(|n| n.chars().count() >= 3 && n.starts_with(s.as_str())));
    exact.or_else(prefix).map(|i| i as u32 + 1)
}

/// A date from its parts as text, the year inferred from `reference` when
/// missing (the first such day on or after `reference` less a week, as for
/// boarding passes); two-digit years are 20xx.
pub fn date_of(day: &str, month_text: &str, year: Option<&str>, reference: NaiveDate) -> Option<NaiveDate> {
    let day: u32 = day.trim().parse().ok()?;
    let m = month(month_text)?;
    match year.map(str::trim).filter(|y| !y.is_empty()) {
        Some(y) => {
            let y: i32 = y.parse().ok()?;
            let y = if y < 100 { 2000 + y } else { y };
            NaiveDate::from_ymd_opt(y, m, day).filter(|d| YEARS.contains(&d.year()))
        }
        None => {
            let earliest = reference - Duration::days(DAYS_BEFORE_MAIL);
            (earliest.year()..=earliest.year() + 1).filter_map(|y| NaiveDate::from_ymd_opt(y, m, day)).find(|d| *d >= earliest)
        }
    }
}

/// A clock time from hours and minutes (`7`, `05`), with `am`/`pm` when given.
pub fn time_of(hour: &str, minute: &str, ampm: Option<&str>) -> Option<NaiveTime> {
    let mut h: u32 = hour.trim().parse().ok()?;
    let m: u32 = minute.trim().parse().ok()?;
    match ampm.map(|s| s.trim().to_ascii_lowercase().replace('.', "")) {
        Some(p) if p == "pm" && (1..12).contains(&h) => h += 12,
        Some(p) if p == "am" && h == 12 => h = 0,
        Some(p) if (p == "am" || p == "pm") && !(1..=12).contains(&h) => return None,
        _ => {}
    }
    NaiveTime::from_hms_opt(h, m, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn iso_dates_and_times() {
        let w = parse_iso("2027-01-12T07:05:00+01:00").unwrap();
        assert_eq!((w.wall(), w.offset_minutes()), ("2027-01-12T07:05".into(), Some(60)));
        assert_eq!(parse_iso("2027-01-12 07:05Z").unwrap().offset_minutes(), Some(0));
        assert_eq!(parse_iso("2027-01-12T07:05-0500").unwrap().offset_minutes(), Some(-300));
        assert_eq!(parse_iso("2027-01-12").unwrap().wall(), "2027-01-12");
        assert_eq!(parse_iso("2027-01-12T07:05:09.123").unwrap().wall(), "2027-01-12T07:05");
        assert!(parse_iso("1899-01-12").is_none() && parse_iso("12/01/2027").is_none() && parse_iso("2027-01-12T25:00").is_none());
        assert!(parse_iso("2027-01-12T07:05+16:00").is_none());
        assert_eq!(parse_iso("2027-01-12T07:05+01:00").unwrap().epoch(), parse_iso("2027-01-12T06:05Z").unwrap().epoch());
    }

    #[test]
    fn a_day_of_the_year_takes_its_year_from_the_mail() {
        // Mailed in the same year, before the flight.
        assert_eq!(day_of_year_near(45, d(2027, 1, 20)), Some(d(2027, 2, 14)));
        // Mailed in late December for a flight in early January.
        assert_eq!(day_of_year_near(5, d(2026, 12, 28)), Some(d(2027, 1, 5)));
        // Mailed on 2 January for a flight on 30 December (forwarded late): last year.
        assert_eq!(day_of_year_near(364, d(2027, 1, 2)), Some(d(2026, 12, 30)));
        // Mailed a few days after the flight: still that flight.
        assert_eq!(day_of_year_near(10, d(2027, 1, 13)), Some(d(2027, 1, 10)));
        // Forwarded weeks or months after the flight: that flight, not next year's.
        assert_eq!(day_of_year_near(10, d(2027, 1, 30)), Some(d(2027, 1, 10)));
        assert_eq!(day_of_year_near(10, d(2027, 9, 30)), Some(d(2027, 1, 10)));
        // Up to 60 days ahead is this year's; more is taken for last year's.
        assert_eq!(day_of_year_near(70, d(2027, 1, 20)), Some(d(2027, 3, 11)));
        assert_eq!(day_of_year_near(100, d(2027, 1, 20)), Some(d(2026, 4, 10)));
        // Day 366 only in leap years.
        assert_eq!(day_of_year_near(366, d(2028, 12, 1)), Some(d(2028, 12, 31)));
        assert_eq!(day_of_year_near(366, d(2027, 6, 1)), None);
        assert_eq!(day_of_year_near(366, d(2029, 2, 1)), Some(d(2028, 12, 31)));
        assert_eq!(day_of_year_near(0, d(2027, 6, 1)), None);
        assert_eq!(day_of_year_near(367, d(2027, 6, 1)), None);
        // 1 March: day 60 in a common year, 61 in a leap year.
        assert_eq!(day_of_year_near(60, d(2028, 2, 1)), Some(d(2028, 2, 29)));
        assert_eq!(day_of_year_near(60, d(2027, 2, 1)), Some(d(2027, 3, 1)));
    }

    #[test]
    fn a_year_from_its_last_digit() {
        assert_eq!(day_of_decade_before(6, 360, d(2027, 1, 3)), Some(d(2026, 12, 26)));
        assert_eq!(day_of_decade_before(7, 2, d(2027, 1, 3)), Some(d(2027, 1, 2)));
        // A digit naming this year but a later day: ten years back.
        assert_eq!(day_of_decade_before(7, 300, d(2027, 1, 3)), Some(d(2017, 10, 27)));
        assert_eq!(day_of_decade_before(10, 1, d(2027, 1, 3)), None);
        assert_eq!(day_of_year_from(5, d(2026, 12, 20)), Some(d(2027, 1, 5)));
    }

    #[test]
    fn months_and_dates_in_several_languages() {
        for (s, m) in [("January", 1), ("mars", 3), ("März", 3), ("Mär.", 3), ("okt", 10), ("Dec", 12), ("décembre", 12), ("maj", 5), ("12", 12), ("07", 7)] {
            assert_eq!(month(s), Some(m), "{s}");
        }
        assert_eq!(month("13"), None);
        assert_eq!(month("ma"), None);
        assert_eq!(month("xyz"), None);
        assert_eq!(date_of("12", "jan", Some("2027"), d(2026, 12, 1)), Some(d(2027, 1, 12)));
        assert_eq!(date_of("12", "1", Some("27"), d(2026, 12, 1)), Some(d(2027, 1, 12)));
        assert_eq!(date_of("12", "jan", None, d(2026, 12, 20)), Some(d(2027, 1, 12)));
        assert_eq!(date_of("31", "feb", Some("2027"), d(2026, 12, 1)), None);
        assert_eq!(time_of("7", "05", None), NaiveTime::from_hms_opt(7, 5, 0));
        assert_eq!(time_of("7", "05", Some("PM")), NaiveTime::from_hms_opt(19, 5, 0));
        assert_eq!(time_of("12", "30", Some("a.m.")), NaiveTime::from_hms_opt(0, 30, 0));
        assert_eq!(time_of("13", "30", Some("pm")), None);
        assert_eq!(time_of("24", "00", None), None);
    }
}
