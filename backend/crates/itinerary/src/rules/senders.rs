//! The built-in rules on their senders' sample mails: KDE Itinerary's CC0
//! test samples with the personal data replaced (`fixtures/README.md`),
//! HTML made plain as the server does (`rave_text::snippet::html_to_text`).

use chrono::NaiveDate;

use super::*;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// The bookings the built-in rules read in a mail's text (plain, or HTML
/// made plain as the server does).
fn read(from: &str, subject: &str, date: (i32, u32, u32), body: &str) -> Vec<Booking> {
    let m = Mail { from, subject, date: NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap() };
    let text = if body.trim_start().starts_with('<') { rave_text::snippet::html_to_text(body) } else { body.to_string() };
    builtin().bookings(&m, &Texts { body: &text, ..Default::default() })
}

/// Start, end, number, from and to (name, code) of each booking.
type Leg<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>, Option<&'a str>);

fn name(p: &Option<Place>) -> Option<&str> {
    p.as_ref().and_then(|p| p.name.as_deref())
}

fn code(p: &Option<Place>) -> Option<&str> {
    p.as_ref().and_then(|p| p.code.as_deref())
}

fn legs(got: &[Booking]) -> Vec<Leg<'_>> {
    got.iter().map(|b| (b.start.as_str(), b.end.as_deref(), b.number.as_deref(), name(&b.from), name(&b.to))).collect()
}

fn codes(got: &[Booking]) -> Vec<(Option<&str>, Option<&str>)> {
    got.iter().map(|b| (code(&b.from), code(&b.to))).collect()
}

/// Every booking has this kind, reference, name and these people.
fn all(got: &[Booking], kind: Kind, reference: &str, name: Option<&str>, people: &[&str]) {
    assert!(!got.is_empty());
    for b in got {
        assert_eq!((b.kind, b.status, b.reference.as_deref(), b.name.as_deref()), (kind, Status::Confirmed, Some(reference), name), "{b:#?}");
        assert_eq!(b.people, people, "{b:#?}");
    }
}

/// The same sender's other mail, a look-alike sender and a changed layout
/// give nothing.
fn nothing_from(from: &str, date: (i32, u32, u32), others: &[String]) {
    for text in others {
        assert!(read(from, "", date, text).is_empty(), "{from}: {text}");
    }
}

/// A newsletter from the sender: none of its bookings' layout.
const NEWSLETTER: &str = "Hello Alice Example,\n\nOur summer offers are here: fly from 49 EUR.\nBook now at example.com.\n\nUnsubscribe\n";

#[test]
fn eurowings() {
    let text = fixture("eurowings-confirmation.txt");
    let from = "Booking <booking@booking.eurowings.com>";
    let got = read(from, "", (2017, 4, 23), &text);
    assert_eq!(
        legs(&got),
        [
            ("2017-06-15T12:55", Some("2017-06-15T13:50"), Some("4U 8462"), Some("Berlin-Tegel"), Some("London Heathrow")),
            ("2017-06-18T19:10", Some("2017-06-18T22:00"), Some("4U 8465"), Some("London Heathrow"), Some("Berlin-Tegel")),
        ]
    );
    all(&got, Kind::Flight, "ABC123", Some("Eurowings"), &["Alice Example"]);
    assert!(read("booking@eurowings.example.com", "", (2017, 4, 23), &text).is_empty());
    nothing_from(from, (2017, 4, 23), &[NEWSLETTER.into(), text.replace("Individual reservation code", "Reservation"), text.replace("Departure:", "Dep.")]);
}

/// A table's cells on lines of their own: the same mail as HTML made plain
/// with each cell a paragraph, not the whole table on one line.
fn cells_on_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut spaces = 0;
    for c in s.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        if spaces >= 3 {
            out.push('\n');
        } else {
            out.extend(std::iter::repeat_n(' ', spaces));
        }
        spaces = 0;
        out.push(c);
    }
    out
}

#[test]
fn swiss() {
    let text = fixture("swiss-confirmation.txt");
    let from = "SWISS <noreply@swiss.com>";
    for text in [text.clone(), cells_on_lines(&text)] {
        let got = read(from, "", (2017, 8, 1), &text);
        assert_eq!(
            legs(&got),
            [
                ("2017-09-10T06:45", Some("2017-09-10T08:15"), Some("LX 963"), Some("Berlin"), Some("Zürich")),
                ("2017-09-15T20:50", Some("2017-09-15T22:15"), Some("LX 962"), Some("Zürich"), Some("Berlin")),
            ],
            "{text}"
        );
        assert_eq!(codes(&got), [(Some("TXL"), Some("ZRH")), (Some("ZRH"), Some("TXL"))]);
        all(&got, Kind::Flight, "ABC123", Some("SWISS"), &["Alice Example"]);
    }
    nothing_from(from, (2017, 8, 1), &[NEWSLETTER.into(), text.replace("Fluginformationen", "Ihre Flüge"), text.replace(") - ", ") nach ")]);
}

#[test]
fn brussels_airlines_html() {
    let html = fixture("brusselsairlines-confirmation.html");
    let from = "Brussels Airlines <no-reply@brusselsairlines.com>";
    let got = read(from, "Your reservation - A00000000", (2017, 1, 20), &html);
    assert_eq!(
        legs(&got),
        [
            ("2017-02-03T18:25", Some("2017-02-03T19:45"), Some("SN 2588"), Some("Berlin, Tegel Airport, DE"), Some("Brussels Airport, BE")),
            ("2017-02-05T20:40", Some("2017-02-05T22:00"), Some("SN 2591"), Some("Brussels Airport, BE"), Some("Berlin, Tegel Airport, DE")),
        ]
    );
    all(&got, Kind::Flight, "ABC123", Some("Brussels Airlines"), &["Alice Example"]);
    nothing_from(from, (2017, 1, 20), &[NEWSLETTER.into(), html.replace("Flight details", "Your flights"), html.replace("Booking reference:", "Reference")]);
}

#[test]
fn iberia() {
    let text = fixture("iberia-ticket.txt");
    let from = "IBERIA L A E <ibcom.webmaster1@iberia.com>";
    // The days have no year: the mail's.
    let got = read(from, "", (2017, 12, 29), &text);
    assert_eq!(
        legs(&got),
        [
            ("2018-07-20T12:25", Some("2018-07-20T15:35"), Some("IB3677"), Some("Berlin"), Some("Madrid")),
            ("2018-07-20T17:50", Some("2018-07-20T19:00"), Some("IB8588"), Some("Madrid"), Some("Almeria")),
            ("2018-07-28T07:15", Some("2018-07-28T08:25"), Some("IB8603"), Some("Almeria"), Some("Madrid")),
            ("2018-07-28T12:00", Some("2018-07-28T15:00"), Some("IB3186"), Some("Madrid"), Some("Berlin")),
        ]
    );
    assert_eq!(codes(&got)[1], (Some("MAD"), Some("LEI")));
    all(&got, Kind::Flight, "ABC123", Some("Iberia"), &["EXAMPLE, ALICE"]);
    nothing_from(from, (2017, 12, 29), &[NEWSLETTER.into(), text.replace("Booking code", "Code"), text.replace("Von /From", "From")]);
}

#[test]
fn amadeus() {
    let text = fixture("amadeus-itinerary.txt");
    let from = "\"Travel Document\"<itinerary@amadeus.com>";
    let got = read(from, "", (2016, 5, 27), &text);
    let (ber, ams, dtw, cdg) = ("BERLIN, DE (TEGEL)", "AMSTERDAM, NL (SCHIPHOL AIRPORT)", "DETROIT, MI (METROPOLITAN WAYNE CO)", "PARIS, FR (CHARLES DE GAULLE)");
    assert_eq!(
        legs(&got),
        [
            ("2016-06-07T12:10", Some("2016-06-07T13:30"), Some("DL 9520"), Some(ber), Some(ams)),
            ("2016-06-07T15:00", Some("2016-06-07T17:40"), Some("DL 139"), Some(ams), Some(dtw)),
            // Overnight: it lands the next day.
            ("2016-06-09T21:40", Some("2016-06-10T11:30"), Some("DL 8573"), Some(dtw), Some(cdg)),
            ("2016-06-10T13:00", Some("2016-06-10T14:40"), Some("DL 8680"), Some(cdg), Some(ber)),
        ]
    );
    all(&got, Kind::Flight, "ABC123", Some("DELTA AIR LINES"), &["EXAMPLE/ALICE"]);
    nothing_from(from, (2016, 5, 27), &[NEWSLETTER.into(), text.replace("BOOKING REF:", "REF:"), text.replace("DEPARTURE:", "DEP:")]);
}

#[test]
fn fcm_travel_in_english_and_swedish() {
    let from = "Travellink Corporate <customerservice@fcmtravel.se>";
    let got = read(from, "", (2017, 10, 1), &fixture("fcmtravel-confirmation.txt"));
    assert_eq!(
        legs(&got),
        [
            ("2017-11-05T08:55", Some("2017-11-05T11:35"), Some("BT212"), Some("Berlin"), Some("Riga")),
            ("2017-11-10T07:35", Some("2017-11-10T08:20"), Some("BT211"), Some("Riga"), Some("Berlin")),
        ]
    );
    assert_eq!(codes(&got), [(Some("TXL"), Some("RIX")), (Some("RIX"), Some("TXL"))]);
    all(&got, Kind::Flight, "ABC123", Some("Air Baltic"), &["Alice Example"]);

    // Changes on the way, two airlines, two travellers, an arrival on the next day.
    let got = read(from, "", (2016, 9, 1), &fixture("fcmtravel-connections.txt"));
    assert_eq!(
        legs(&got),
        [
            ("2016-10-17T10:50", Some("2016-10-17T12:00"), Some("AB6439"), Some("Berlin"), Some("Duesseldorf")),
            ("2016-10-17T13:20", Some("2016-10-17T15:55"), Some("AB7392"), Some("Duesseldorf"), Some("San Francisco")),
            ("2016-10-22T08:00", Some("2016-10-22T14:00"), Some("AA086"), Some("Portland"), Some("Chicago")),
            ("2016-10-22T15:25", Some("2016-10-23T07:00"), Some("AB7421"), Some("Chicago"), Some("Berlin")),
        ]
    );
    assert_eq!(got.iter().map(|b| b.name.as_deref().unwrap()).collect::<Vec<_>>(), ["Air Berlin", "Air Berlin", "American Airlines", "Air Berlin"]);
    for b in &got {
        assert_eq!((b.reference.as_deref(), b.people.as_slice()), (Some("ABC123"), ["Alice Example".to_string(), "Bob Example".to_string()].as_slice()));
    }

    // In Swedish: one date for departure and arrival.
    let got = read(from, "", (2009, 4, 20), &fixture("fcmtravel-bekraftelse.txt"));
    assert_eq!(
        legs(&got),
        [
            ("2009-07-03T07:35", Some("2009-07-03T10:35"), Some("IB3549"), Some("Berlin"), Some("Madrid")),
            ("2009-07-03T12:15", Some("2009-07-03T14:00"), Some("IB804"), Some("Madrid"), Some("Las Palmas")),
            ("2009-07-11T11:10", Some("2009-07-11T14:45"), Some("IB807"), Some("Las Palmas"), Some("Madrid")),
            ("2009-07-11T15:50", Some("2009-07-11T18:40"), Some("IB3548"), Some("Madrid"), Some("Berlin")),
        ]
    );
    all(&got, Kind::Flight, "ABC123", Some("Iberia"), &["Alice Example"]);
    assert!(builtin().any_for("x@travellink.se") && builtin().any_for("x@fcmtravel.com"));

    let text = fixture("fcmtravel-confirmation.txt");
    nothing_from(from, (2017, 10, 1), &[NEWSLETTER.into(), text.replace("Travellink", "Example Travel"), text.replace("Departure:", "Departs:")]);
}

#[test]
fn a_and_o_hostels() {
    let text = fixture("aohostels-confirmation.txt");
    let from = "A&O Service Center <webservice@aohostels.com>";
    let got = read(from, "", (2018, 7, 1), &text);
    assert_eq!(got.len(), 1, "{got:#?}");
    let b = &got[0];
    assert_eq!((b.kind, b.start.as_str(), b.end.as_deref()), (Kind::Lodging, "2018-08-10", Some("2018-08-18")));
    assert_eq!((b.reference.as_deref(), b.name.as_deref(), b.party_size), (Some("AOI-XX-0000001"), Some("a&o Wien Hauptbahnhof"), Some(1)));
    let place = b.place.as_ref().unwrap();
    assert_eq!((place.name.as_deref(), place.address.as_deref()), (Some("a&o Wien Hauptbahnhof"), Some("Sonnwendgasse 11 1100 Wien")));
    // The guest's names are in two fields: not read.
    assert!(b.people.is_empty());
    nothing_from(from, (2018, 7, 1), &[NEWSLETTER.into(), text.replace("Your booked house", "Your hostel"), text.replace("Arrival", "Check-in")]);
}

#[test]
fn regiojet_buses_and_trains() {
    let from = "info@regiojet.cz";
    // In English, overnight.
    let got = read(from, "", (2015, 7, 20), &fixture("regiojet-bus-en.txt"));
    assert_eq!(legs(&got), [("2015-07-31T22:10", Some("2015-08-01T00:30"), None, Some("Wien, Schwechat Airport Bbf."), Some("Brno, AN u hotelu Grand"))]);
    all(&got, Kind::Bus, "1000000001", Some("RegioJet"), &["Alice Example"]);
    assert_eq!(got[0].url.as_deref(), Some("https://jizdenky.studentagency.cz/OnlineTicket?pam1=2000000002&pam2=1000000001"));

    // In Czech, from Student Agency's address.
    let got = read("express@studentagency.cz", "", (2012, 6, 20), &fixture("regiojet-bus-cs.txt"));
    assert_eq!(legs(&got), [("2012-06-29T03:20", Some("2012-06-29T05:35"), None, Some("Brno, AN u hotelu Grand"), Some("Wien, SchwechatAirport Bbf."))]);
    all(&got, Kind::Bus, "1000000003", Some("RegioJet"), &[]);

    // There and back on one day, one ticket number: two bookings.
    let got = read(from, "", (2012, 8, 1), &fixture("regiojet-bus-cs-return.txt"));
    assert_eq!(
        legs(&got),
        [
            ("2012-08-11T09:30", Some("2012-08-11T11:20"), None, Some("Brno, AN u hotelu Grand"), Some("Wien, Lassallestr./Praterstern")),
            ("2012-08-11T22:40", Some("2012-08-12T00:30"), None, Some("Wien, Lassallestr./Praterstern"), Some("Brno, AN u hotelu Grand")),
        ]
    );
    all(&got, Kind::Bus, "1000000005", Some("RegioJet"), &[]);

    // A train: the train rule, with its number; the bus rule reads nothing.
    let train = fixture("regiojet-train-cs.txt");
    let got = read(from, "", (2017, 6, 25), &train);
    assert_eq!(legs(&got), [("2017-07-02T11:56", Some("2017-07-02T14:12"), Some("RJ 1010"), Some("Olomouc, hl.n."), Some("Praha, hl.n."))]);
    all(&got, Kind::Train, "1000000007", Some("RegioJet"), &[]);

    let bus = fixture("regiojet-bus-en.txt");
    nothing_from(from, (2015, 7, 20), &[NEWSLETTER.into(), bus.replace("OnlineTicket", "MyTickets"), bus.replace(" → ", " - "), train.replace(" (RJ, RJ 1010)", "")]);
}

#[test]
fn the_cc0_fixtures_say_where_they_come_from() {
    let dir = format!("{}/fixtures", env!("CARGO_MANIFEST_DIR"));
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if let Some(of) = name.strip_suffix(".license") {
            let text = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            assert!(text.contains("SPDX-License-Identifier: CC0-1.0") && text.contains("SPDX-FileCopyrightText:"), "{name}");
            assert!(text.contains("autotests/") && std::path::Path::new(&format!("{dir}/{of}")).is_file(), "{name}");
            n += 1;
        }
    }
    assert!(n >= 13, "{n}");
}
