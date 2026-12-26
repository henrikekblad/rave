//! The UIC's Flexible Content Barcode (FCB): a rail ticket's data in ASN.1,
//! unaligned PER, in the `U_FLEX` record of a UIC 918.3 ticket
//! (`crate::uic`). Read with the UIC's own ASN.1 modules
//! (`asn/uicRailTicketData_v*.asn`, from UnionInternationalCheminsdeFer/UIC-barcode
//! under the Apache License 2.0; see NOTICE), versions 1.3, 2 and 3, by
//! a small schema-driven reader ([`per`], [`schema`]) with limits of its own.
//!
//! What becomes a booking: each reservation (a train at a time, from one
//! station to another: the train's number with the service brand, the
//! departure and arrival on the clock where they happen with their UTC
//! offsets, coach, seat and class), and each open ticket valid on one day
//! (or that day and the next) from one station to another, as a booking for
//! that day. The issuer's booking reference (its PNR) and name, and the
//! travellers' names, go with each. Passes, vouchers, customer cards,
//! car carriage and the other kinds give none.
//!
//! The dates in FCB count from the day the ticket was issued (in UTC):
//! the departure is that day plus `departureDate`, its time the minutes of
//! the day in local time, and `UTC = local + offset × 15 min`.

pub mod per;
pub mod schema;

use std::sync::OnceLock;

use chrono::{Duration, NaiveDate};

use crate::merge;
use crate::{Booking, Kind, MAX_BOOKINGS, Place, clip};
use per::Value;
use schema::Schema;

/// An FCB version, as the `U_FLEX` record's version gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V1,
    V2,
    V3,
}

impl Version {
    /// `13` (version 1.3), `02` or `03`.
    pub fn of_record(v: &str) -> Option<Version> {
        match v.trim() {
            "13" => Some(Version::V1),
            "02" | "2" => Some(Version::V2),
            "03" | "3" => Some(Version::V3),
            _ => None,
        }
    }

    fn module(self) -> &'static str {
        match self {
            Version::V1 => include_str!("../../asn/uicRailTicketData_v1.3.5.asn"),
            Version::V2 => include_str!("../../asn/uicRailTicketData_v2.0.3.asn"),
            Version::V3 => include_str!("../../asn/uicRailTicketData_v3.0.7.asn"),
        }
    }

    /// The module read once (the tests check that each one reads).
    pub fn schema(self) -> Option<&'static Schema> {
        static ALL: [OnceLock<Option<Schema>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        ALL[self as usize].get_or_init(|| Schema::parse(self.module()).ok()).as_ref()
    }
}

/// The ticket's data (`UicRailTicketData`).
pub fn decode(version: Version, data: &[u8]) -> Result<Value<'static>, per::Error> {
    let schema = version.schema().ok_or(per::Error::Schema)?;
    per::Reader::new(schema, data).read("UicRailTicketData")
}

/// The bookings in a ticket's FCB data; none when it cannot be read.
pub fn bookings(version: Version, data: &[u8]) -> Vec<Booking> {
    decode(version, data).map(|t| from_ticket(&t)).unwrap_or_default()
}

/// The bookings of a ticket read ([`decode`]).
pub fn from_ticket(t: &Value) -> Vec<Booking> {
    let Some(issuing) = t.get("issuingDetail") else { return Vec::new() };
    let Some(issued) = issuing.int("issuingYear").zip(issuing.int("issuingDay")).and_then(|(y, d)| NaiveDate::from_yo_opt(i32::try_from(y).ok()?, u32::try_from(d).ok()?)) else {
        return Vec::new();
    };
    let common = Common {
        issued,
        name: issuing.text("issuerName").and_then(clip),
        reference: issuing.text("issuerPNR").and_then(clip),
        people: t.get("travelerDetail").map(|d| d.list("traveler").iter().filter_map(person).collect()).unwrap_or_default(),
    };
    let tickets: Vec<(&str, &Value)> = t
        .list("transportDocument")
        .iter()
        .filter_map(|d| match d.get("ticket")? {
            Value::Choice(Some(kind), v) => Some((*kind, v.as_ref())),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    // Reservations first: an open ticket for the same journey adds to one.
    for (kind, v) in tickets.iter().filter(|(k, _)| *k == "reservation").chain(tickets.iter().filter(|(k, _)| *k == "openTicket")) {
        if out.len() >= MAX_BOOKINGS {
            break;
        }
        let b = match *kind {
            "reservation" => reservation(&common, v),
            _ => open_ticket(&common, v),
        };
        if let Some(b) = b {
            merge::add_all(&mut out, vec![b]);
        }
    }
    out
}

/// What every booking of a ticket shares.
struct Common {
    issued: NaiveDate,
    name: Option<String>,
    reference: Option<String>,
    people: Vec<String>,
}

impl Common {
    fn fill(&self, b: &mut Booking, doc: &Value) {
        b.name.clone_from(&self.name);
        b.reference = self.reference.clone().or_else(|| doc.text("referenceIA5").and_then(clip)).or_else(|| doc.int("referenceNum").map(|n| n.to_string()));
        for p in &self.people {
            b.add_person(p);
        }
    }
}

/// A traveller's name (first, middle and last).
fn person(t: &Value) -> Option<String> {
    let parts: Vec<&str> = ["firstName", "secondName", "lastName"].iter().filter_map(|n| t.text(n)).collect();
    clip(&parts.join(" "))
}

/// `from` or `to` of a reservation or ticket: its name, else its code.
fn station(doc: &Value, side: &str) -> Option<Place> {
    if let Some(name) = doc.text(&format!("{side}StationNameUTF8")).and_then(clip) {
        return Some(Place { name: Some(name), ..Default::default() });
    }
    let code = doc.text(&format!("{side}StationIA5")).map(str::to_string).or_else(|| doc.int(&format!("{side}StationNum")).map(|n| n.to_string()))?;
    clip(&code).map(|c| Place { code: Some(c), ..Default::default() })
}

fn day(from: NaiveDate, days: i64) -> Option<NaiveDate> {
    from.checked_add_signed(Duration::try_days(days)?)
}

/// A day and the minutes into it (`2027-03-01T08:15`); the day alone without them.
fn at(d: NaiveDate, minutes: Option<i64>) -> Option<String> {
    match minutes {
        Some(m) if (0..=1440).contains(&m) => Some((d.and_hms_opt(0, 0, 0)? + Duration::minutes(m)).format("%Y-%m-%dT%H:%M").to_string()),
        Some(_) => None,
        None => Some(d.format("%Y-%m-%d").to_string()),
    }
}

/// The UTC offset (minutes east) of a time with FCB's offset (quarter hours, UTC = local + offset).
fn offset(doc: &Value, name: &str) -> Option<i32> {
    doc.int(name).and_then(|q| i32::try_from(-q * 15).ok())
}

/// The class, as a short line.
fn class(doc: &Value) -> Option<&'static str> {
    let code = match doc.get("classCode") {
        // The DEFAULT.
        None => "second",
        Some(Value::Enum(Some(c))) => c,
        _ => return None,
    };
    Some(match code {
        "first" | "premiumFirst" | "standardFirst" => "1st class",
        "second" | "premiumSecond" | "standardSecond" => "2nd class",
        "tourist" => "Tourist class",
        "comfort" => "Comfort class",
        "premium" => "Premium class",
        "business" => "Business class",
        _ => return None,
    })
}

/// The coach and class, as a line (`Coach 12 · 1st class`).
fn gate(coach: Option<&str>, class: Option<&str>) -> Option<String> {
    let parts: Vec<String> = [coach.and_then(clip).map(|c| format!("Coach {c}")), class.map(str::to_string)].into_iter().flatten().collect();
    clip(&parts.join(" · "))
}

/// A reservation's seats: its places, else what describes them.
fn seat(places: &Value) -> Option<String> {
    if let Some(s) = places.text("placeString").and_then(clip) {
        return Some(s);
    }
    let nums: Vec<String> = places.list("placeNum").iter().filter_map(|v| if let Value::Int(n) = v { Some(n.to_string()) } else { None }).collect();
    let ia5: Vec<String> = places.list("placeIA5").iter().filter_map(|v| if let Value::Text(t) = v { Some(t.clone()) } else { None }).collect();
    [nums, ia5].into_iter().find(|l| !l.is_empty()).and_then(|l| clip(&l.join(", "))).or_else(|| places.text("placeDescription").and_then(clip))
}

fn reservation(c: &Common, r: &Value) -> Option<Booking> {
    let date = day(c.issued, r.int("departureDate").unwrap_or(0))?;
    let mut b = Booking::new(Kind::Train, at(date, r.int("departureTime"))?);
    b.start_offset = offset(r, "departureUTCOffset");
    if let Some(t) = r.int("arrivalTime") {
        b.end = at(day(date, r.int("arrivalDate").unwrap_or(0))?, Some(t));
        b.end_offset = offset(r, "arrivalUTCOffset");
    }
    let train = r.text("trainIA5").and_then(clip).or_else(|| r.int("trainNum").map(|n| n.to_string()));
    b.number = match (r.text("serviceBrandAbrUTF8").and_then(clip), train) {
        (Some(brand), Some(t)) if !t.to_lowercase().starts_with(&brand.to_lowercase()) => clip(&format!("{brand} {t}")),
        (_, t) => t,
    };
    b.from = station(r, "from");
    b.to = station(r, "to");
    let places = r.get("places");
    b.seat = places.and_then(seat);
    b.gate = gate(places.and_then(|p| p.text("coach")), class(r));
    c.fill(&mut b, r);
    (b.from.is_some() && b.to.is_some()).then_some(b)
}

fn open_ticket(c: &Common, o: &Value) -> Option<Booking> {
    // Valid for longer than a day and the next: not one journey.
    if !(0..=1).contains(&o.int("validUntilDay").unwrap_or(0)) {
        return None;
    }
    let date = day(c.issued, o.int("validFromDay").unwrap_or(0))?;
    let mut b = Booking::new(Kind::Train, at(date, None)?);
    b.from = station(o, "from");
    b.to = station(o, "to");
    b.gate = gate(None, class(o));
    c.fill(&mut b, o);
    (b.from.is_some() && b.to.is_some()).then_some(b)
}

#[cfg(test)]
pub mod tests;
