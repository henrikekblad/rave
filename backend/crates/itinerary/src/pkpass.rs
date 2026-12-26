//! Apple Wallet passes (`.pkpass`, `application/vnd.apple.pkpass`): a zip
//! with a `pass.json` (Apple's PassKit format), its pictures, translations
//! and a signature. Only `pass.json` is read, with limits (entries, its
//! size, the size it inflates to); the signature is not checked (it says
//! who made the pass, not whether the booking is real).
//!
//! What a pass gives, in order of trust:
//! - its barcode, when that is a BCBP boarding pass (`crate::bcbp`), with
//!   the departure time from the pass's semantic tags or `relevantDate`
//!   when they fall on the barcode's day;
//! - the semantic tags (`semantics`, iOS 15 and later): flight, train or
//!   bus with airports, stations, times, seats and the confirmation
//!   number, or an event with its venue and times;
//! - else, for a boarding pass, the two primary fields (origin and
//!   destination, by Apple's layout of boarding passes) and `relevantDate`;
//!   for an event ticket, its description and `relevantDate`.
//!
//! Coupons, store cards, generic passes and voided passes give nothing.

use std::io::Read;

use chrono::NaiveDate;
use serde_json::Value;

use crate::when::{self, When};
use crate::{Booking, Kind, Place, clip};

/// Largest `.pkpass` read (bytes; passes are tens of kB with their pictures).
pub const MAX_PASS_BYTES: usize = 8 << 20;
/// Largest `pass.json` read, inflated.
const MAX_JSON_BYTES: u64 = 1 << 20;
/// Most entries in the zip.
const MAX_ENTRIES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotAPass(String),
    TooLarge,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotAPass(why) => write!(f, "not a Wallet pass: {why}"),
            Error::TooLarge => f.write_str("the pass is over the size limit"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether an attachment is a Wallet pass, by its type or name.
pub fn is_pass(content_type: &str, filename: Option<&str>) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    ct == "application/vnd.apple.pkpass" || filename.is_some_and(|n| n.trim().to_ascii_lowercase().ends_with(".pkpass"))
}

/// The `pass.json` of a `.pkpass` file.
pub fn pass_json(data: &[u8]) -> Result<Value, Error> {
    if data.len() > MAX_PASS_BYTES {
        return Err(Error::TooLarge);
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| Error::NotAPass(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(Error::TooLarge);
    }
    let mut entry = zip.by_name("pass.json").map_err(|_| Error::NotAPass("no pass.json".into()))?;
    if entry.size() > MAX_JSON_BYTES {
        return Err(Error::TooLarge);
    }
    let mut json = Vec::new();
    (&mut entry).take(MAX_JSON_BYTES + 1).read_to_end(&mut json).map_err(|e| Error::NotAPass(e.to_string()))?;
    if json.len() as u64 > MAX_JSON_BYTES {
        return Err(Error::TooLarge);
    }
    // Some passes start with a byte order mark.
    let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&json);
    serde_json::from_slice(json).map_err(|e| Error::NotAPass(format!("pass.json: {e}")))
}

/// The bookings in a `.pkpass` file.
pub fn bookings(data: &[u8], mail_date: NaiveDate) -> Result<Vec<Booking>, Error> {
    Ok(from_pass(&pass_json(data)?, mail_date))
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn text(v: &Value, key: &str) -> Option<String> {
    match v.get(key)? {
        Value::String(x) => clip(x),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn date(v: &Value, key: &str) -> Option<When> {
    s(v, key).and_then(when::parse_iso)
}

/// The barcode messages of a pass (`barcodes`, else the older `barcode`).
pub fn barcode_messages(pass: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let list = pass.get("barcodes").and_then(Value::as_array).cloned().unwrap_or_default();
    for b in list.iter().chain(pass.get("barcode")) {
        if let Some(m) = s(b, "message")
            && !out.iter().any(|o| o == m)
        {
            out.push(m.to_string());
        }
    }
    out
}

/// The style of a pass and its fields (`boardingPass`, `eventTicket`, …).
fn style(pass: &Value) -> Option<(&'static str, &Value)> {
    ["boardingPass", "eventTicket", "coupon", "storeCard", "generic"].into_iter().find_map(|k| pass.get(k).filter(|v| v.is_object()).map(|v| (k, v)))
}

fn kind_of_transit(t: Option<&str>) -> Option<Kind> {
    match t? {
        "PKTransitTypeAir" => Some(Kind::Flight),
        "PKTransitTypeTrain" => Some(Kind::Train),
        "PKTransitTypeBus" => Some(Kind::Bus),
        // Boats and generic transit: no kind Rave shows.
        _ => None,
    }
}

/// A semantic tag's person (`{givenName, familyName}`) as one name.
fn person(v: &Value) -> Option<String> {
    let parts: Vec<&str> = ["givenName", "middleName", "familyName"].iter().filter_map(|k| s(v, k)).collect();
    clip(&parts.join(" ")).or_else(|| text(v, "nickname"))
}

/// The seats of the semantic tags as one line (`12A, 12B`).
fn seats(sem: &Value) -> Option<String> {
    let list = sem.get("seats")?.as_array()?;
    let seats: Vec<String> = list
        .iter()
        .filter_map(|seat| {
            text(seat, "seatIdentifier").or_else(|| {
                let parts: Vec<String> = ["seatSection", "seatRow", "seatNumber"].iter().filter_map(|k| text(seat, k)).collect();
                clip(&parts.join(" "))
            })
        })
        .take(9)
        .collect();
    clip(&seats.join(", "))
}

fn set_start(b: &mut Booking, w: When) {
    b.start = w.wall();
    b.start_offset = w.offset_minutes();
}

fn set_end(b: &mut Booking, w: When) {
    b.end = Some(w.wall());
    b.end_offset = w.offset_minutes();
}

/// The semantic tags' fields of a trip or event, on `b`.
fn apply_semantics(b: &mut Booking, sem: &Value) {
    let place = |name: &str, code: &str| {
        let p = Place { name: text(sem, name), code: text(sem, code).filter(|c| c.len() <= 4), address: None };
        (!p.is_empty()).then_some(p)
    };
    match b.kind {
        Kind::Flight => {
            if b.number.is_none() {
                b.number = match (s(sem, "airlineCode"), text(sem, "flightNumber")) {
                    (Some(a), Some(n)) => Some(format!("{a} {n}")),
                    _ => text(sem, "flightCode"),
                };
            }
            b.from = b.from.take().or_else(|| place("departureAirportName", "departureAirportCode"));
            b.to = b.to.take().or_else(|| place("destinationAirportName", "destinationAirportCode"));
            if let Some(from) = b.from.as_mut() {
                from.name = from.name.take().or_else(|| text(sem, "departureAirportName"));
            }
            if let Some(to) = b.to.as_mut() {
                to.name = to.name.take().or_else(|| text(sem, "destinationAirportName"));
            }
            let gate: Vec<String> = [text(sem, "departureTerminal").map(|t| format!("T{}", t.trim_start_matches(['T', 't']))), text(sem, "departureGate")]
                .into_iter()
                .flatten()
                .collect();
            b.gate = b.gate.take().or_else(|| clip(&gate.join(" · ")));
        }
        Kind::Train | Kind::Bus => {
            b.name = b.name.take().or_else(|| text(sem, "transitProvider"));
            b.number = b.number.take().or_else(|| text(sem, "vehicleNumber")).or_else(|| text(sem, "vehicleName"));
            b.from = b.from.take().or_else(|| place("departureStationName", "departureStationCode"));
            b.to = b.to.take().or_else(|| place("destinationStationName", "destinationStationCode"));
            b.gate = b.gate.take().or_else(|| text(sem, "departurePlatform"));
        }
        _ => {
            b.name = b.name.take().or_else(|| text(sem, "eventName"));
            if b.place.is_none() {
                b.place = text(sem, "venueName").map(|n| Place::named(&n));
            }
        }
    }
    b.reference = b.reference.take().or_else(|| text(sem, "confirmationNumber"));
    b.seat = b.seat.take().or_else(|| seats(sem));
    if let Some(p) = sem.get("passengerName").and_then(person) {
        b.add_person(&p);
    }
}

/// The start and end the semantic tags give (current before original).
fn semantic_times(sem: &Value, kind: Kind) -> (Option<When>, Option<When>) {
    if kind == Kind::Event {
        (date(sem, "eventStartDate"), date(sem, "eventEndDate"))
    } else {
        (
            date(sem, "currentDepartureDate").or_else(|| date(sem, "originalDepartureDate")),
            date(sem, "currentArrivalDate").or_else(|| date(sem, "originalArrivalDate")),
        )
    }
}

/// The bookings a pass describes.
pub fn from_pass(pass: &Value, mail_date: NaiveDate) -> Vec<Booking> {
    if pass.get("voided").and_then(Value::as_bool) == Some(true) {
        return Vec::new();
    }
    let Some((style, fields)) = style(pass) else { return Vec::new() };
    let kind = match style {
        "boardingPass" => match kind_of_transit(s(fields, "transitType")) {
            Some(k) => k,
            None => return Vec::new(),
        },
        "eventTicket" => Kind::Event,
        _ => return Vec::new(),
    };
    let empty = Value::Null;
    let sem = pass.get("semantics").filter(|v| v.is_object()).unwrap_or(&empty);
    let relevant = date(pass, "relevantDate");
    let (sem_start, sem_end) = semantic_times(sem, kind);
    let organization = text(pass, "organizationName");

    // A BCBP barcode: the exact flight, its time from the pass.
    if kind == Kind::Flight
        && let Some(bp) = barcode_messages(pass).iter().find_map(|m| crate::bcbp::parse(m).ok())
    {
        let mut out = bp.bookings(mail_date);
        let one = out.len() == 1;
        for b in &mut out {
            let time = sem_start.or(relevant).filter(|w| !w.date_only && w.local.date().format("%Y-%m-%d").to_string() == b.start);
            if let Some(w) = time {
                set_start(b, w);
                if one && let Some(e) = sem_end.filter(|e| e.epoch() >= w.epoch()) {
                    set_end(b, e);
                }
            }
            b.name = organization.clone();
            if one {
                apply_semantics(b, sem);
            }
        }
        return out;
    }

    let Some(start) = sem_start.or(relevant) else { return Vec::new() };
    let mut b = Booking::new(kind, String::new());
    set_start(&mut b, start);
    if let Some(e) = sem_end.filter(|e| e.epoch() >= start.epoch()) {
        set_end(&mut b, e);
    }
    apply_semantics(&mut b, sem);
    if kind.is_travel() {
        b.name = b.name.take().or(organization);
        // Apple's boarding pass layout: the two primary fields are where
        // the trip starts and ends (the value a code or a town, the label
        // often the town).
        if (b.from.is_none() || b.to.is_none())
            && let Some(primary) = fields.get("primaryFields").and_then(Value::as_array)
            && primary.len() == 2
        {
            let place = |f: &Value| {
                let value = text(f, "value")?;
                let label = text(f, "label");
                Some(if value.len() <= 4 && value.bytes().all(|c| c.is_ascii_uppercase()) {
                    Place { code: Some(value), name: label, address: None }
                } else {
                    Place::named(&value)
                })
            };
            b.from = b.from.take().or_else(|| place(&primary[0]));
            b.to = b.to.take().or_else(|| place(&primary[1]));
        }
        if b.from.is_none() || b.to.is_none() {
            return Vec::new();
        }
    } else {
        b.name = b.name.take().or_else(|| text(pass, "description")).or(organization);
        if b.name.is_none() {
            return Vec::new();
        }
    }
    vec![b]
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// A `.pkpass` of `pass` (and a picture, as passes have).
    pub fn pkpass(pass: &Value) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("icon.png", opts).unwrap();
            zip.write_all(b"\x89PNG not really").unwrap();
            zip.start_file("pass.json", opts).unwrap();
            zip.write_all(serde_json::to_string(pass).unwrap().as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn a_boarding_pass_with_a_bcbp_barcode() {
        let pass = serde_json::json!({
            "formatVersion": 1, "organizationName": "Example Air", "description": "Boarding pass",
            "relevantDate": "2027-02-14T07:05+01:00",
            "barcodes": [{"format": "PKBarcodeFormatAztec", "message": crate::bcbp::tests::one_leg(), "messageEncoding": "iso-8859-1"}],
            "boardingPass": {"transitType": "PKTransitTypeAir", "primaryFields": [{"key": "from", "value": "ARN"}, {"key": "to", "value": "LHR"}]},
            "semantics": {"departureGate": "F12", "departureTerminal": "5", "departureAirportName": "Example North", "currentArrivalDate": "2027-02-14T09:00+00:00"}
        });
        let got = bookings(&pkpass(&pass), d(2027, 2, 13)).unwrap();
        assert_eq!(got.len(), 1);
        let b = &got[0];
        assert_eq!((b.start.as_str(), b.start_offset), ("2027-02-14T07:05", Some(60)));
        assert_eq!((b.end.as_deref(), b.end_offset), (Some("2027-02-14T09:00"), Some(0)));
        assert_eq!(b.number.as_deref(), Some("XY 123"));
        assert_eq!(b.name.as_deref(), Some("Example Air"));
        assert_eq!(b.from.as_ref().unwrap().name.as_deref(), Some("Example North"));
        assert_eq!((b.gate.as_deref(), b.seat.as_deref(), b.reference.as_deref()), (Some("T5 · F12"), Some("12A"), Some("ABC123")));
        assert_eq!(b.people, ["Alice Example"]);
    }

    #[test]
    fn a_train_from_semantic_tags() {
        let pass = serde_json::json!({
            "organizationName": "Example Rail",
            "boardingPass": {"transitType": "PKTransitTypeTrain"},
            "barcode": {"format": "PKBarcodeFormatQR", "message": "TICKET-0001"},
            "semantics": {
                "transitProvider": "Example Rail", "vehicleNumber": "421",
                "departureStationName": "Example Central", "destinationStationName": "Sampleton",
                "originalDepartureDate": "2027-03-01T08:15:00+01:00", "originalArrivalDate": "2027-03-01T11:02:00+01:00",
                "departurePlatform": "4", "confirmationNumber": "EXR123",
                "seats": [{"seatSection": "Coach 3", "seatNumber": "45"}],
                "passengerName": {"givenName": "Bob", "familyName": "Example"}
            }
        });
        let b = &bookings(&pkpass(&pass), d(2027, 2, 1)).unwrap()[0];
        assert_eq!(b.kind, Kind::Train);
        assert_eq!((b.start.as_str(), b.end.as_deref()), ("2027-03-01T08:15", Some("2027-03-01T11:02")));
        assert_eq!((b.name.as_deref(), b.number.as_deref()), (Some("Example Rail"), Some("421")));
        assert_eq!(b.from.as_ref().unwrap().name.as_deref(), Some("Example Central"));
        assert_eq!(b.to.as_ref().unwrap().name.as_deref(), Some("Sampleton"));
        assert_eq!((b.gate.as_deref(), b.seat.as_deref(), b.reference.as_deref()), (Some("4"), Some("Coach 3 45"), Some("EXR123")));
        assert_eq!(b.people, ["Bob Example"]);
    }

    #[test]
    fn older_passes_and_events() {
        // No semantic tags: the primary fields and relevantDate.
        let pass = serde_json::json!({
            "organizationName": "Example Coach",
            "relevantDate": "2027-05-02T10:00+02:00",
            "boardingPass": {"transitType": "PKTransitTypeBus",
                "primaryFields": [{"key": "o", "label": "Example Town", "value": "EXT"}, {"key": "d", "value": "Sampleton Airport"}]}
        });
        let b = &bookings(&pkpass(&pass), d(2027, 4, 1)).unwrap()[0];
        assert_eq!(b.kind, Kind::Bus);
        assert_eq!(b.from, Some(Place { code: Some("EXT".into()), name: Some("Example Town".into()), address: None }));
        assert_eq!(b.to, Some(Place::named("Sampleton Airport")));
        assert_eq!(b.name.as_deref(), Some("Example Coach"));
        // An event ticket.
        let pass = serde_json::json!({
            "organizationName": "Example Tickets", "description": "Example Band live",
            "eventTicket": {},
            "semantics": {"eventName": "Example Band", "venueName": "Example Arena", "eventStartDate": "2027-06-10T19:30+02:00", "eventEndDate": "2027-06-10T23:00+02:00"}
        });
        let b = &bookings(&pkpass(&pass), d(2027, 4, 1)).unwrap()[0];
        assert_eq!((b.kind, b.name.as_deref()), (Kind::Event, Some("Example Band")));
        assert_eq!(b.place.as_ref().unwrap().name.as_deref(), Some("Example Arena"));
        assert_eq!(b.end.as_deref(), Some("2027-06-10T23:00"));
    }

    #[test]
    fn what_gives_nothing() {
        let d0 = d(2027, 1, 1);
        // A store card, a voided pass, a boat, a pass without a time.
        for pass in [
            serde_json::json!({"storeCard": {}, "relevantDate": "2027-05-02T10:00Z", "description": "Loyalty"}),
            serde_json::json!({"voided": true, "eventTicket": {}, "relevantDate": "2027-05-02T10:00Z", "description": "Show"}),
            serde_json::json!({"boardingPass": {"transitType": "PKTransitTypeBoat"}, "relevantDate": "2027-05-02T10:00Z"}),
            serde_json::json!({"eventTicket": {}, "description": "Show"}),
            serde_json::json!({"boardingPass": {"transitType": "PKTransitTypeTrain"}, "relevantDate": "2027-05-02T10:00Z"}),
        ] {
            assert!(bookings(&pkpass(&pass), d0).unwrap().is_empty(), "{pass}");
        }
        assert!(matches!(bookings(b"PK\x03\x04 broken", d0), Err(Error::NotAPass(_))));
        assert!(matches!(bookings(&vec![0u8; MAX_PASS_BYTES + 1], d0), Err(Error::TooLarge)));
        assert!(is_pass("application/vnd.apple.pkpass; charset=binary", None));
        assert!(is_pass("application/octet-stream", Some("Boarding.PKPASS")));
        assert!(!is_pass("application/zip", Some("a.zip")));
    }

    #[test]
    fn a_huge_pass_json_is_refused() {
        // Inflates to over the limit from a few kB.
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("pass.json", opts).unwrap();
            zip.write_all(&vec![b' '; (MAX_JSON_BYTES + 10) as usize]).unwrap();
            zip.finish().unwrap();
        }
        let data = out.into_inner();
        assert!(data.len() < 100_000);
        assert_eq!(pass_json(&data), Err(Error::TooLarge));
    }
}
