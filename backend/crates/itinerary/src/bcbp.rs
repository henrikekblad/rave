//! IATA Bar Coded Boarding Pass (BCBP, Resolution 792), the text in a
//! boarding pass's PDF417, Aztec or QR code, written from the public field
//! layout of the resolution's "M" format:
//!
//! ```text
//! M 1 EXAMPLE/ALICE MS    E ABC123  ARNLHRSK  0123 045Y012A0001 100 …
//! │ │ │                   │ │       │  │  │   │    │  ││   │    │ └ size of the conditional items (hex)
//! │ │ passenger (20)      │ PNR (7) │  to│   flight│  │seat │    passenger status
//! │ legs                  e-ticket  from  carrier(3)  │     check-in sequence (5)
//! format                                       day of year (3), compartment (1)
//! ```
//!
//! Each leg is 37 characters of mandatory items, then 2 hex digits giving
//! the size of its conditional items. The first leg's conditional items
//! start with the "unique" part (`>`, version, size, …, the date of issue
//! as the last digit of the year and a day of the year); the rest are
//! airline items, read only for their size. After the legs a security part
//! (`^`) may follow: its signature is not checked (it needs the airline's
//! key) and not needed for the fields.
//!
//! The flight's date is a day of the year without the year: it is taken
//! from the date of issue when the pass has it, else from the mail's date
//! (`crate::when`).

use chrono::NaiveDate;

use crate::when::{self, When};
use crate::{Booking, Kind, Place, clip};

/// Legs read at most (the format's field is one digit: 1–9; passes have 1–4).
const MAX_LEGS: usize = 9;
/// Longest BCBP text read (the format's largest passes are under 1 kB).
const MAX_LEN: usize = 4096;
/// Mandatory items of a leg (from the PNR to the size of the conditional items).
const LEG_LEN: usize = 37;

/// One flight on a boarding pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    /// The operating carrier's booking reference (PNR).
    pub pnr: String,
    pub from: String,
    pub to: String,
    /// The operating carrier's two- or three-letter code.
    pub carrier: String,
    /// The flight number without leading zeros (`123`, `9A`).
    pub flight: String,
    /// Day of the year of the flight (1–366).
    pub day: u32,
    pub compartment: Option<char>,
    /// The seat without leading zeros (`12A`); `None` for no seat yet
    /// (blank, `INF`, a standby).
    pub seat: Option<String>,
    pub sequence: Option<String>,
    /// The marketing carrier, when the conditional items name it and it is
    /// not the operating one.
    pub marketing_carrier: Option<String>,
}

/// A decoded boarding pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardingPass {
    /// The name as printed: `SURNAME/GIVEN NAMES TITLE`.
    pub passenger: String,
    pub eticket: bool,
    pub legs: Vec<Leg>,
    /// Version of the conditional items (`>`), when present.
    pub version: Option<char>,
    /// The date of issue: last digit of the year and day of the year.
    pub issued: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotBcbp,
    Damaged(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotBcbp => f.write_str("not a BCBP boarding pass"),
            Error::Damaged(what) => write!(f, "damaged BCBP: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether `text` looks like a BCBP boarding pass (format `M`, a leg count,
/// long enough for the first leg).
pub fn looks_like(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() >= 23 + LEG_LEN && b[0] == b'M' && (b'1'..=b'9').contains(&b[1]) && text.is_ascii()
}

fn hex2(s: &str) -> Option<usize> {
    (s.len() == 2).then(|| usize::from_str_radix(s, 16).ok()).flatten()
}

fn field(s: &str) -> String {
    s.trim().to_string()
}

/// `0123 ` → `123`; `0012A` → `12A`; all zeros or blank → `None`.
fn strip_zeros(s: &str) -> Option<String> {
    let t = s.trim();
    let t = t.trim_start_matches('0');
    (!t.is_empty()).then(|| t.to_string())
}

/// Parses a BCBP text.
pub fn parse(text: &str) -> Result<BoardingPass, Error> {
    // Scanners and some PDFs add a line end; the format has none.
    let text = text.trim_end_matches(['\r', '\n', '\0']);
    if !looks_like(text) {
        return Err(Error::NotBcbp);
    }
    if text.len() > MAX_LEN {
        return Err(Error::Damaged("too long"));
    }
    let legs_n = usize::from(text.as_bytes()[1] - b'0').min(MAX_LEGS);
    let passenger = field(&text[2..22]);
    let eticket = &text[22..23] == "E";
    let mut legs = Vec::with_capacity(legs_n);
    let mut version = None;
    let mut issued = None;
    let mut pos = 23;
    for i in 0..legs_n {
        let m = text.get(pos..pos + LEG_LEN).ok_or(Error::Damaged("leg cut short"))?;
        let day = m[21..24].trim().parse::<u32>().map_err(|_| Error::Damaged("date of flight"))?;
        if !(1..=366).contains(&day) {
            return Err(Error::Damaged("date of flight"));
        }
        let from = field(&m[7..10]);
        let to = field(&m[10..13]);
        let carrier = field(&m[13..16]);
        let flight = strip_zeros(&m[16..21]).ok_or(Error::Damaged("flight number"))?;
        let airport = |a: &str| a.len() == 3 && a.bytes().all(|c| c.is_ascii_alphabetic());
        if !airport(&from) || !airport(&to) || !(2..=3).contains(&carrier.len()) || !carrier.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::Damaged("airports or carrier"));
        }
        if !flight.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::Damaged("flight number"));
        }
        let seat = strip_zeros(&m[25..29]).filter(|s| s.bytes().next().is_some_and(|c| c.is_ascii_digit()));
        let mut leg = Leg {
            pnr: field(&m[0..7]),
            from: from.to_ascii_uppercase(),
            to: to.to_ascii_uppercase(),
            carrier: carrier.to_ascii_uppercase(),
            flight,
            day,
            compartment: m[24..25].chars().next().filter(char::is_ascii_alphabetic),
            seat,
            sequence: strip_zeros(&m[29..34]),
            marketing_carrier: None,
        };
        let size = hex2(&m[35..37]).ok_or(Error::Damaged("size of conditional items"))?;
        pos += LEG_LEN;
        let cond = text.get(pos..pos + size).ok_or(Error::Damaged("conditional items cut short"))?;
        pos += size;
        // The conditional items: the first leg's begin with the unique part.
        let mut c = cond;
        if i == 0 && c.starts_with('>') && c.len() >= 4 {
            version = c[1..2].chars().next();
            let unique = hex2(&c[2..4]).unwrap_or(0);
            let u = c.get(4..4 + unique).unwrap_or(&c[4..]);
            // passenger description (1), source of check-in (1), source of
            // issuance (1), date of issue (4: year digit and day of year).
            if let Some(d) = u.get(3..7)
                && let (Some(y), Ok(day)) = (d[..1].parse::<u32>().ok(), d[1..].parse::<u32>())
                && (1..=366).contains(&day)
            {
                issued = Some((y, day));
            }
            c = c.get(4 + unique..).unwrap_or("");
        }
        // The repeated part: size (2), airline numeric code (3), document
        // number (10), selectee (1), international documentation (1),
        // marketing carrier (3), …
        if c.len() >= 2
            && let Some(rep) = hex2(&c[..2])
            && let Some(r) = c.get(2..2 + rep)
            && let Some(mc) = r.get(15..18)
        {
            let mc = mc.trim().to_ascii_uppercase();
            if (2..=3).contains(&mc.len()) && mc.bytes().all(|b| b.is_ascii_alphanumeric()) && mc != leg.carrier {
                leg.marketing_carrier = Some(mc);
            }
        }
        legs.push(leg);
    }
    Ok(BoardingPass { passenger, eticket, legs, version, issued })
}

/// `EXAMPLE/ALICE MARIE MS` as `Alice Marie Example` (titles dropped);
/// a name without a `/` as it is, in title case.
pub fn display_name(raw: &str) -> String {
    const TITLES: [&str; 9] = ["MR", "MRS", "MS", "MISS", "MSTR", "DR", "PROF", "CHD", "INF"];
    let title_case = |w: &str| {
        w.split('-')
            .map(|p| {
                let mut c = p.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect::<String>(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join("-")
    };
    let words = |s: &str| s.split_whitespace().filter(|w| !TITLES.contains(&w.to_ascii_uppercase().as_str())).map(title_case).collect::<Vec<_>>();
    let name = match raw.split_once('/') {
        Some((surname, given)) => {
            let mut all = words(given);
            all.extend(words(surname));
            all
        }
        None => words(raw),
    };
    name.join(" ")
}

impl BoardingPass {
    /// The date of each leg's flight: from the date of issue when given
    /// (the first such day on or after it), else from `mail_date`.
    pub fn leg_dates(&self, mail_date: NaiveDate) -> Vec<Option<NaiveDate>> {
        let issued = self.issued.and_then(|(y, d)| when::day_of_decade_before(y, d, mail_date));
        self.legs
            .iter()
            .map(|l| match issued {
                Some(from) => when::day_of_year_from(l.day, from),
                None => when::day_of_year_near(l.day, mail_date),
            })
            .collect()
    }

    /// The pass as bookings, one per leg: a date without a time (the
    /// barcode has none), the flight, airports, seat, reference and passenger.
    pub fn bookings(&self, mail_date: NaiveDate) -> Vec<Booking> {
        let person = display_name(&self.passenger);
        self.legs
            .iter()
            .zip(self.leg_dates(mail_date))
            .filter_map(|(l, date)| {
                let mut b = Booking::new(Kind::Flight, When::date(date?).wall());
                b.number = Some(format!("{} {}", l.carrier, l.flight));
                b.from = Some(Place::code(&l.from));
                b.to = Some(Place::code(&l.to));
                b.reference = clip(&l.pnr);
                b.seat = l.seat.clone();
                b.add_person(&person);
                Some(b)
            })
            .collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A one-leg pass as an airline's check-in writes it (made-up data):
    /// version 6 conditional items with the date of issue (7044: 2027, day
    /// 44) and the repeated part with a marketing carrier.
    pub fn one_leg() -> String {
        let repeated = format!("{}{}{}{}{}{}{}{}", "123", "4567890123", "00", "XXZ", "XY ", "1234567890      ", "0", "20KN");
        let cond = format!(">6{:02X}{}{:02X}{}XYZ", 11, "1WW7044BXY ", repeated.len(), repeated);
        pass(&[("ABC123", "ARN", "LHR", "XY", "0123", "045", "012A")], "EXAMPLE/ALICE MS", &cond)
    }

    /// A pass with the size fields made to fit `conditional`.
    pub fn pass(legs: &[(&str, &str, &str, &str, &str, &str, &str)], name: &str, first_conditional: &str) -> String {
        let mut s = format!("M{}{:<20}E", legs.len(), name);
        for (i, (pnr, from, to, carrier, flight, day, seat)) in legs.iter().enumerate() {
            let cond = if i == 0 { first_conditional } else { "" };
            s.push_str(&format!("{pnr:<7}{from}{to}{carrier:<3}{flight:<5}{day}Y{seat:>4}0001 1{:02X}{cond}", cond.len()));
        }
        s
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn a_one_leg_pass() {
        let p = parse(&one_leg()).unwrap();
        assert_eq!(p.passenger, "EXAMPLE/ALICE MS");
        assert!(p.eticket);
        assert_eq!(p.version, Some('6'));
        assert_eq!(p.issued, Some((7, 44)));
        let l = &p.legs[0];
        assert_eq!((l.pnr.as_str(), l.from.as_str(), l.to.as_str(), l.carrier.as_str(), l.flight.as_str()), ("ABC123", "ARN", "LHR", "XY", "123"));
        assert_eq!((l.day, l.compartment, l.seat.as_deref(), l.sequence.as_deref()), (45, Some('Y'), Some("12A"), Some("1")));
        assert_eq!(l.marketing_carrier.as_deref(), Some("XXZ"));
        // Issued day 44 of 2027: the flight on day 45 is 14 February 2027,
        // whatever the mail's date says.
        assert_eq!(p.leg_dates(d(2027, 2, 20)), [Some(d(2027, 2, 14))]);
        let b = &p.bookings(d(2027, 2, 13))[0];
        assert_eq!(b.kind, Kind::Flight);
        assert_eq!(b.start, "2027-02-14");
        assert_eq!(b.number.as_deref(), Some("XY 123"));
        assert_eq!(b.from.as_ref().unwrap().code.as_deref(), Some("ARN"));
        assert_eq!(b.to.as_ref().unwrap().code.as_deref(), Some("LHR"));
        assert_eq!((b.seat.as_deref(), b.reference.as_deref()), (Some("12A"), Some("ABC123")));
        assert_eq!(b.people, ["Alice Example"]);
    }

    #[test]
    fn without_a_date_of_issue_the_year_is_the_mails() {
        // Day 5 mailed on 30 December: next year's 5 January.
        let text = pass(&[("XYZ987", "CPH", "OSL", "ZZ", "0042", "005", "003C")], "EXAMPLE/BOB MR", "");
        let p = parse(&text).unwrap();
        assert_eq!((p.version, p.issued), (None, None));
        let b = &p.bookings(d(2026, 12, 30))[0];
        assert_eq!(b.start, "2027-01-05");
        assert_eq!((b.number.as_deref(), b.seat.as_deref()), (Some("ZZ 42"), Some("3C")));
        assert_eq!(b.people, ["Bob Example"]);
    }

    #[test]
    fn two_legs_and_odd_fields() {
        let text = pass(
            &[("ABC123", "GOT", "AMS", "XY", "0101", "120", "021F"), ("ABC123", "AMS", "LIS", "XY", "1234A", "121", "")],
            "EXAMPLE/CAROL ANN DR",
            ">500",
        );
        let p = parse(&text).unwrap();
        assert_eq!(p.legs.len(), 2);
        assert_eq!(p.legs[1].flight, "1234A");
        assert_eq!(p.legs[1].seat, None, "no seat yet");
        let bookings = p.bookings(d(2027, 4, 20));
        assert_eq!(bookings.iter().map(|b| b.start.as_str()).collect::<Vec<_>>(), ["2027-04-30", "2027-05-01"]);
        assert_eq!(bookings[0].people, ["Carol Ann Example"]);
        // A security part after the legs is fine (type 1, 0x64 = 100
        // characters of a made-up signature).
        let signature = "EXAMPLESIGNATURE0123456789".repeat(4);
        assert!(parse(&format!("{text}^164{}", &signature[..100])).is_ok());
    }

    #[test]
    fn names() {
        assert_eq!(display_name("EXAMPLE/ALICE MS"), "Alice Example");
        assert_eq!(display_name("EXAMPLE-SMITH/BOB JOHN MR"), "Bob John Example-Smith");
        assert_eq!(display_name("EXAMPLE"), "Example");
        assert_eq!(display_name("EXAMPLE/MSTR"), "Example");
    }

    #[test]
    fn not_a_pass_or_damaged() {
        assert_eq!(parse("https://example.com/ticket"), Err(Error::NotBcbp));
        assert_eq!(parse("M1EXAMPLE/ALICE"), Err(Error::NotBcbp));
        let one = one_leg();
        assert!(parse(&one.replace("045Y", "400Y")).is_err(), "day 400");
        assert!(parse(&one.replace("ARNLHR", "AR1LHR")).is_err(), "airport");
        assert!(parse(&one[..one.len() - 5]).is_err(), "conditional items cut short");
        assert!(parse(&one.replacen("M1", "M2", 1)).is_err(), "a second leg missing");
        assert!(parse(&format!("{one}{}", "x".repeat(5000))).is_err(), "too long");
        // A line end from the scanner is dropped.
        assert!(parse(&format!("{one}\r\n")).is_ok());
    }
}
