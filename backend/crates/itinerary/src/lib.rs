//! Bookings from mail that carries no schema.org data (#272), next to the
//! server's schema.org reader (`crate::bookings`, #264): exact data from
//! barcodes and passes first, then small declarative rules per sender.
//! Nothing is guessed from free text, nothing leaves the server, no AI.
//!
//! - [`bcbp`]: IATA boarding passes (Bar Coded Boarding Pass, Resolution
//!   792) from the text of their PDF417, Aztec or QR code. The date of the
//!   flight is a day of the year without the year: it is taken from the
//!   mail's date ([`when::day_of_year_near`]).
//! - [`uic`]: rail tickets in the UIC 918.3 container (the records, the
//!   ticket's issuer, key and issue time, the RCT2 or plain layout). Signed
//!   formats that cannot be read without the issuer's keys are skipped.
//! - [`fcb`]: the ticket's data in the UIC's Flexible Content Barcode (ASN.1
//!   unaligned PER, read with the UIC's own modules): its reservations and
//!   one-day tickets as bookings.
//! - [`pkpass`]: Apple Wallet passes, a zip with a `pass.json`; its barcode
//!   (often a BCBP) and its semantic tags.
//! - [`rules`]: per-sender extractors in TOML (`rules/*.toml`), matched on
//!   the From domain and markers in the subject or text, with patterns for
//!   the fields. A rule that does not match yields nothing.
//! - [`codes`]: what a decoded barcode is, and its bookings.
//! - [`merge`]: one booking from what several sources say of the same one
//!   (same reference and flight).
//!
//! [`bookings`] is the one entry point: a mail's text, the bookings its
//! schema.org data gave, its Wallet passes, the contents of its barcodes and
//! the text of its PDFs in, every booking out, merged. The schema.org reader
//! still lives in the server (`crate::bookings::{extract, normalize}`) and
//! hands its bookings in ([`Sources::schema`]); it is meant to move here,
//! after which [`Sources`] takes the HTML itself.
//!
//! The pixels of a barcode (pictures, PDF pages) are decoded elsewhere, in
//! the OCR worker process under its limits (`rave_decode::ocr::barcode`):
//! this crate only reads text, bytes and small zip files, with limits of
//! its own. [`Booking`] has the shape and field names of the server's
//! `bookings::Booking`, which maps it 1:1.

pub mod bcbp;
pub mod codes;
pub mod fcb;
pub mod merge;
pub mod pkpass;
pub mod rules;
pub mod uic;
pub mod when;

use serde::{Deserialize, Serialize};

/// Longest text kept from a field (characters).
pub const MAX_FIELD: usize = 300;
/// Most bookings read from one mail.
pub const MAX_BOOKINGS: usize = 20;
/// Most people named on a booking.
pub const MAX_PEOPLE: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Flight,
    Train,
    Bus,
    Lodging,
    Restaurant,
    Event,
    RentalCar,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Flight => "flight",
            Kind::Train => "train",
            Kind::Bus => "bus",
            Kind::Lodging => "lodging",
            Kind::Restaurant => "restaurant",
            Kind::Event => "event",
            Kind::RentalCar => "rental_car",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "flight" => Kind::Flight,
            "train" => Kind::Train,
            "bus" => Kind::Bus,
            "lodging" => Kind::Lodging,
            "restaurant" => Kind::Restaurant,
            "event" => Kind::Event,
            "rental_car" => Kind::RentalCar,
            _ => return None,
        })
    }

    /// Travel from one place to another (`from` and `to`), not a stay or
    /// an event at one place.
    pub fn is_travel(self) -> bool {
        matches!(self, Kind::Flight | Kind::Train | Kind::Bus | Kind::RentalCar)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Confirmed,
    Pending,
    Cancelled,
}

/// A place: an airport, station, stop, hotel, restaurant or venue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: Option<String>,
    /// IATA airport code (ARN) or the like.
    pub code: Option<String>,
    /// One line: street, postal code and town, country.
    pub address: Option<String>,
}

impl Place {
    pub fn code(code: &str) -> Place {
        Place { code: clip(code), ..Default::default() }
    }

    pub fn named(name: &str) -> Place {
        Place { name: clip(name), ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.code.is_none() && self.address.is_none()
    }

    /// The code, else the name.
    pub fn short(&self) -> Option<&str> {
        self.code.as_deref().or(self.name.as_deref())
    }

    /// The fields this one lacks, from `other`.
    fn fill(&mut self, other: &Place) {
        fill(&mut self.name, &other.name);
        fill(&mut self.code, &other.code);
        fill(&mut self.address, &other.address);
    }
}

/// A booking, as the server's `bookings::Booking` has it (same fields, same
/// meaning; see there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Booking {
    pub kind: Kind,
    pub status: Status,
    /// The hotel, restaurant, event or car; for travel the carrier.
    pub name: Option<String>,
    /// Flight, train or bus number (`SK 1415`, `9001`).
    pub number: Option<String>,
    pub from: Option<Place>,
    pub to: Option<Place>,
    pub place: Option<Place>,
    /// Start as the wall clock where it happens (`2027-01-12T07:05`), or a
    /// date (`2027-01-12`) when no time is known (a boarding pass's barcode
    /// has the day only).
    pub start: String,
    /// UTC offset of `start` in minutes, when known.
    pub start_offset: Option<i32>,
    pub end: Option<String>,
    pub end_offset: Option<i32>,
    pub reference: Option<String>,
    pub seat: Option<String>,
    /// Terminal, gate, platform or coach, as one short line.
    pub gate: Option<String>,
    pub party_size: Option<u32>,
    pub people: Vec<String>,
    /// The sender's page for the booking (http/https only).
    pub url: Option<String>,
}

impl Booking {
    /// An empty booking of `kind` starting at `start`.
    pub fn new(kind: Kind, start: String) -> Booking {
        Booking {
            kind,
            status: Status::Confirmed,
            name: None,
            number: None,
            from: None,
            to: None,
            place: None,
            start,
            start_offset: None,
            end: None,
            end_offset: None,
            reference: None,
            seat: None,
            gate: None,
            party_size: None,
            people: Vec::new(),
            url: None,
        }
    }

    /// The day it starts (`2027-01-12`).
    pub fn day(&self) -> &str {
        self.start.get(..10).unwrap_or(&self.start)
    }

    /// Adds a person, once, up to [`MAX_PEOPLE`].
    pub fn add_person(&mut self, name: &str) {
        if let Some(n) = clip(name)
            && !self.people.iter().any(|p| p.eq_ignore_ascii_case(&n))
            && self.people.len() < MAX_PEOPLE
        {
            self.people.push(n);
        }
    }
}

/// A field's text: whitespace made single spaces, at most [`MAX_FIELD`]
/// characters, `None` when empty.
pub fn clip(s: &str) -> Option<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then(|| s.chars().take(MAX_FIELD).collect())
}

/// An http(s) link, else nothing.
pub fn web_link(s: &str) -> Option<String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    ((lower.starts_with("https://") || lower.starts_with("http://")) && s.len() <= 2000 && !s.chars().any(char::is_whitespace)).then(|| s.to_string())
}

fn fill<T: Clone>(slot: &mut Option<T>, other: &Option<T>) {
    if slot.is_none() {
        slot.clone_from(other);
    }
}

/// What the readers need of the mail around a barcode, pass or text.
#[derive(Debug, Clone)]
pub struct Mail<'a> {
    /// The sender's address (`From`), as `name@domain` or with a display
    /// name. The rules for a sender believe it: the caller passes it only
    /// when the sender's domain is authenticated (the server: DMARC or an
    /// aligned DKIM signature, from a receiving server it trusts), else "".
    pub from: &'a str,
    pub subject: &'a str,
    /// The day the mail was sent: the year of a boarding pass's date.
    pub date: chrono::NaiveDate,
}

/// Everything a mail offers the readers (see [`bookings`]).
#[derive(Debug, Clone)]
pub struct Sources<'a> {
    pub mail: Mail<'a>,
    /// The mail's text: its HTML made plain, else its plain text part.
    pub body: &'a str,
    /// What the schema.org reader found in the HTML (first: the sender's
    /// own data wins where sources disagree).
    pub schema: Vec<Booking>,
    /// The mail's Wallet passes (`.pkpass` files).
    pub passes: &'a [Vec<u8>],
    /// The contents of the barcodes found in its PDFs and pictures.
    pub codes: &'a [Vec<u8>],
    /// The text layers of its PDF attachments (for rules with `source = "pdf"`).
    pub pdf_texts: &'a [String],
}

/// Every booking in a mail, from every source, the same booking once
/// ([`merge`]: same kind, day and number, and reference when both have
/// one): schema.org first, then Wallet passes, barcodes, and the sender's
/// rules over the text, the PDFs' text and the rail tickets' layouts.
pub fn bookings(s: &Sources, rules: &rules::Rules) -> Vec<Booking> {
    let mut out = Vec::new();
    merge::add_all(&mut out, s.schema.clone());
    for p in s.passes {
        if let Ok(found) = pkpass::bookings(p, s.mail.date) {
            merge::add_all(&mut out, found);
        }
    }
    merge::add_all(&mut out, codes::bookings(s.codes, s.mail.date));
    if rules.any_for(s.mail.from) {
        let tickets = codes::ticket_texts(s.codes);
        let texts = rules::Texts { body: s.body, pdfs: s.pdf_texts, tickets: &tickets };
        merge::add_all(&mut out, rules.bookings(&s.mail, &texts));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_in_one_list_merged() {
        let date = chrono::NaiveDate::from_ymd_opt(2027, 2, 13).unwrap();
        let mail = Mail { from: "bookings@air.example.com", subject: "Your flight is booked", date };
        // The confirmation's schema.org flight, the same flight's boarding pass, and a rule's flight.
        let mut schema = Booking::new(Kind::Flight, "2027-02-14T07:05".into());
        schema.number = Some("XY 123".into());
        schema.reference = Some("ABC123".into());
        let codes = vec![bcbp::tests::one_leg().into_bytes()];
        let body = std::fs::read_to_string(format!("{}/fixtures/air-confirmation.txt", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let s = Sources { mail, body: &body, schema: vec![schema], passes: &[], codes: &codes, pdf_texts: &[] };
        let got = bookings(&s, rules::examples());
        assert_eq!(got.len(), 2, "{got:#?}");
        assert_eq!((got[0].start.as_str(), got[0].seat.as_deref()), ("2027-02-14T07:05", Some("12A")), "the pass filled in the seat");
        assert_eq!(got[1].number.as_deref(), Some("XY 1234"));
        // No rules for the sender: the text is not read.
        let s = Sources { mail: Mail { from: "x@example.net", ..s.mail.clone() }, ..s };
        assert_eq!(bookings(&s, rules::examples()).len(), 1);
    }
}
