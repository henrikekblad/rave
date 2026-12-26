use super::per::{Reader, Value, write};
use super::*;

fn int(i: i64) -> Value<'static> {
    Value::Int(i)
}

fn text(s: &str) -> Value<'static> {
    Value::Text(s.into())
}

fn en(n: &'static str) -> Value<'static> {
    Value::Enum(Some(n))
}

fn seq(f: Vec<(&'static str, Value<'static>)>) -> Value<'static> {
    Value::Seq(f)
}

fn doc(kind: &'static str, v: Value<'static>) -> Value<'static> {
    seq(vec![("ticket", Value::Choice(Some(kind), Box::new(v)))])
}

/// The ticket's data in `version`'s encoding.
pub fn encode(version: Version, ticket: &Value) -> Vec<u8> {
    let schema = version.schema().unwrap();
    let mut w = write::Bits::default();
    w.value(schema, &schema.0["UicRailTicketData"], ticket);
    w.bytes
}

/// A made-up rail company's ticket (FCB 1.3): Alice and Bob Example, a
/// reservation each way, an open ticket for the outbound day, an open ticket
/// for another day, and a ticket valid for a month (no journey).
pub fn sample() -> Value<'static> {
    let issuing = seq(vec![
        ("issuerNum", int(9999)),
        ("issuingYear", int(2027)),
        ("issuingDay", int(60)),
        ("issuingTime", int(600)),
        ("issuerName", text("Example Rail")),
        ("specimen", Value::Bool(false)),
        ("securePaperTicket", Value::Bool(false)),
        ("activated", Value::Bool(true)),
        ("issuerPNR", text("ABC123")),
    ]);
    let traveler = |first: &str, holder: bool| seq(vec![("firstName", text(first)), ("lastName", text("Example")), ("ticketHolder", Value::Bool(holder))]);
    let travelers = seq(vec![("traveler", Value::List(vec![traveler("Alice", true), traveler("Bob", false)]))]);
    let out = seq(vec![
        ("trainNum", int(421)),
        ("departureDate", int(11)),
        ("serviceBrandAbrUTF8", text("EX")),
        ("fromStationNum", int(1_234_567)),
        ("toStationNum", int(7_654_321)),
        ("fromStationNameUTF8", text("Example Central")),
        ("toStationNameUTF8", text("Sampleton")),
        ("departureTime", int(7 * 60 + 42)),
        ("departureUTCOffset", int(-4)),
        ("arrivalTime", int(10 * 60 + 58)),
        ("arrivalUTCOffset", int(-4)),
        ("classCode", en("first")),
        ("places", seq(vec![("coach", text("3")), ("placeNum", Value::List(vec![int(45), int(46)]))])),
    ]);
    let back = seq(vec![
        ("trainIA5", text("EX 422")),
        ("departureDate", int(14)),
        ("fromStationNameUTF8", text("Sampleton")),
        ("toStationNameUTF8", text("Example Central")),
        ("departureTime", int(22 * 60 + 10)),
        ("arrivalDate", int(1)),
        ("arrivalTime", int(65)),
    ]);
    let open = |from: &str, to: &str, day: i64, until: i64| {
        seq(vec![
            ("returnIncluded", Value::Bool(false)),
            ("fromStationIA5", text(from)),
            ("toStationIA5", text(to)),
            ("validFromDay", int(day)),
            ("validUntilDay", int(until)),
            ("classCode", en("first")),
        ])
    };
    seq(vec![
        ("issuingDetail", issuing),
        ("travelerDetail", travelers),
        (
            "transportDocument",
            Value::List(vec![
                doc("openTicket", open("1234567", "7654321", 11, 0)),
                doc("reservation", out),
                doc("reservation", back),
                doc("openTicket", open("1234567", "5555555", 20, 1)),
                doc("openTicket", open("1234567", "7654321", 0, 30)),
            ]),
        ),
    ])
}

#[test]
fn the_uic_modules_read() {
    for v in [Version::V1, Version::V2, Version::V3] {
        let s = v.schema().unwrap_or_else(|| panic!("{v:?}: {:?}", Schema::parse(v.module()).err()));
        for t in ["UicRailTicketData", "ReservationData", "OpenTicketData", "TravelerType"] {
            assert!(s.0.contains_key(t), "{v:?} {t}");
        }
    }
    assert_eq!((Version::of_record("13"), Version::of_record("03"), Version::of_record("01")), (Some(Version::V1), Some(Version::V3), None));
}

fn fixture(name: &str) -> Vec<u8> {
    let hex: String = std::fs::read_to_string(format!("{}/fixtures/uic/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap().split_whitespace().collect();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

/// The UIC's own test tickets (their encoder's output) read to the end.
#[test]
fn the_uic_test_tickets_read_to_the_end() {
    for (name, v) in [("fcb-v1-open.hex", Version::V1), ("fcb-v2-open.hex", Version::V2), ("fcb-v3-all.hex", Version::V3)] {
        let data = fixture(name);
        let mut r = Reader::new(v.schema().unwrap(), &data);
        let t = r.read("UicRailTicketData").unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(r.left() < 8, "{name}: {} bits left", r.left());
        let issuing = t.get("issuingDetail").unwrap();
        assert_eq!((issuing.int("issuingYear"), issuing.int("issuingDay"), issuing.text("issuerPNR")), (Some(2018), Some(1), Some("issuerTestPNR")), "{name}");
        let traveler = &t.get("travelerDetail").unwrap().list("traveler")[0];
        assert_eq!(traveler.text("firstName"), Some("John"), "{name}");
    }
    // Every kind of document, each read.
    let t = decode(Version::V3, &fixture("fcb-v3-all.hex")).unwrap();
    let kinds: Vec<&str> = t.list("transportDocument").iter().filter_map(|d| if let Some(Value::Choice(Some(k), _)) = d.get("ticket") { Some(*k) } else { None }).collect();
    assert_eq!(kinds, ["reservation", "carCarriageReservation", "openTicket", "pass", "voucher", "customerCard", "counterMark", "parkingGround", "fipTicket", "stationPassage", "extension", "delayConfirmation"]);
}

#[test]
fn the_uic_test_ticket_with_every_element_gives_its_reservation() {
    let got = bookings(Version::V3, &fixture("fcb-v3-all.hex"));
    // The open ticket is valid for a year: no journey; the car carriage is none.
    assert_eq!(got.len(), 1, "{got:#?}");
    let b = &got[0];
    assert_eq!((b.kind, b.number.as_deref()), (Kind::Train, Some("TGV 12345")));
    assert_eq!((b.start.as_str(), b.start_offset), ("2018-01-03T23:59", Some(900)));
    assert_eq!((b.end.as_deref(), b.end_offset), (Some("2018-01-23T00:00"), Some(-150)));
    assert_eq!((b.from.as_ref().unwrap().name.as_deref(), b.to.as_ref().unwrap().name.as_deref()), (Some("A-STATION"), Some("B-STATION")));
    assert_eq!((b.seat.as_deref(), b.gate.as_deref()), (Some("31-47"), Some("Coach 31A · 1st class")));
    assert_eq!((b.reference.as_deref(), b.name.as_deref()), (Some("issuerTestPNR"), Some("name")));
    assert_eq!(b.people, ["John Little Dow"]);
}

#[test]
fn a_ticket_with_two_reservations_and_open_tickets() {
    let data = encode(Version::V1, &sample());
    let got = bookings(Version::V1, &data);
    assert_eq!(got.len(), 3, "{got:#?}");
    let (out, back, other) = (&got[0], &got[1], &got[2]);
    assert_eq!((out.number.as_deref(), out.start.as_str(), out.start_offset), (Some("EX 421"), "2027-03-12T07:42", Some(60)));
    assert_eq!((out.end.as_deref(), out.end_offset), (Some("2027-03-12T10:58"), Some(60)));
    assert_eq!(out.from.as_ref().unwrap().name.as_deref(), Some("Example Central"));
    assert_eq!(out.to.as_ref().unwrap().name.as_deref(), Some("Sampleton"));
    assert_eq!((out.seat.as_deref(), out.gate.as_deref()), (Some("45, 46"), Some("Coach 3 · 1st class")));
    assert_eq!((out.reference.as_deref(), out.name.as_deref()), (Some("ABC123"), Some("Example Rail")));
    assert_eq!(out.people, ["Alice Example", "Bob Example"]);
    // The open ticket for the same day is the same journey: one booking,
    // the reservation's (its stations' codes filled in).
    assert_eq!(out.from.as_ref().unwrap().code.as_deref(), Some("1234567"));
    // Past midnight, the class not given (second), no seat.
    assert_eq!((back.number.as_deref(), back.start.as_str(), back.end.as_deref()), (Some("EX 422"), "2027-03-15T22:10", Some("2027-03-16T01:05")));
    assert_eq!((back.start_offset, back.seat.as_deref(), back.gate.as_deref()), (None, None, Some("2nd class")));
    // An open ticket for another day (and the next) is a booking for its day;
    // the one valid for a month is none.
    assert_eq!((other.start.as_str(), other.number.as_deref()), ("2027-03-21", None));
    assert_eq!((other.from.as_ref().unwrap().code.as_deref(), other.to.as_ref().unwrap().code.as_deref()), (Some("1234567"), Some("5555555")));
}

#[test]
fn damaged_tickets_give_nothing_and_never_panic() {
    let data = encode(Version::V1, &sample());
    for cut in 0..data.len() {
        assert!(decode(Version::V1, &data[..cut]).is_err(), "cut at {cut}");
        assert!(bookings(Version::V1, &data[..cut]).is_empty());
    }
    // Bytes of every kind, in every version: an error or a value, nothing else.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..2000 {
        let data: Vec<u8> = (0..(x % 300) as usize)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        for v in [Version::V1, Version::V2, Version::V3] {
            let _ = bookings(v, &data);
        }
        x = x.wrapping_add(1);
    }
    // A ticket issued on a day that does not exist, or with a time past the day.
    let mut t = sample();
    if let Value::Seq(f) = &mut t
        && let Value::Seq(i) = &mut f[0].1
    {
        i[2].1 = int(366);
    }
    assert!(bookings(Version::V1, &encode(Version::V1, &t)).is_empty(), "2027 has no 366th day");
}
