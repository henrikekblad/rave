//! Bookings found in mail: reading JSON-LD and microdata from sample mails
//! (generic senders in `fixtures/`), the times a calendar event gets, and
//! keeping them per message for the reading pane and "Happening soon".

use rusqlite::Connection;

use super::calendar::{Times, times};
use super::normalize::{BookingStatus, parse_when};
use super::*;

const FLIGHT: &str = include_str!("fixtures/flight_jsonld.html");
const HOTEL: &str = include_str!("fixtures/hotel_microdata.html");
const TRAIN: &str = include_str!("fixtures/train_graph.html");
const RESTAURANT: &str = include_str!("fixtures/restaurant_microdata.html");
const MIXED: &str = include_str!("fixtures/event_rental_bus.html");
const NEWSLETTER: &str = include_str!("fixtures/newsletter.html");

fn place(name: &str, code: Option<&str>) -> BookingPlace {
    BookingPlace { name: Some(name.to_string()), code: code.map(str::to_string), address: None }
}

#[test]
fn flights_for_two_people_are_one_booking_each_way() {
    let found = find(FLIGHT);
    assert_eq!(found.len(), 2, "{found:#?}");
    let out = &found[0];
    assert_eq!(out.kind, BookingKind::Flight);
    assert_eq!(out.status, BookingStatus::Confirmed);
    assert_eq!(out.number.as_deref(), Some("EX 1415"));
    assert_eq!(out.name.as_deref(), Some("Example Air"));
    assert_eq!(out.from, Some(place("Stockholm Arlanda", Some("ARN"))));
    assert_eq!(out.to, Some(place("Copenhagen Kastrup", Some("CPH"))));
    assert_eq!(out.start, "2027-01-12T07:05");
    assert_eq!(out.start_offset, Some(60));
    assert_eq!(out.end.as_deref(), Some("2027-01-12T08:15"));
    assert_eq!(out.reference.as_deref(), Some("XK4P2Q"));
    assert_eq!(out.seat.as_deref(), Some("12A"));
    assert_eq!(out.gate.as_deref(), Some("T5"));
    assert_eq!(out.people, vec!["Alice Example".to_string(), "Bob Example".to_string()]);
    assert_eq!(out.url.as_deref(), Some("https://air.example.com/manage/XK4P2Q"));
    assert_eq!(out.title(), "Flight EX 1415 ARN → CPH");

    // The airline's code put in front of a bare number; a space for the T, no offset.
    let back = &found[1];
    assert_eq!(back.number.as_deref(), Some("EX 1416"));
    assert_eq!(back.start, "2027-01-15T18:40");
    assert_eq!(back.start_offset, None);
    assert_ne!(store::item_key(out), store::item_key(back));
}

#[test]
fn a_flight_number_written_as_an_amount_and_a_code_that_is_not_iata() {
    // Some booking sites write the number as `1,871` and the airline's
    // ticketing number in iataCode: the number is read without the comma
    // and the code is not put in front.
    let html = r#"<html><body><div itemscope itemtype="http://schema.org/FlightReservation">
      <meta itemprop="reservationNumber" content="AB12CD"/>
      <div itemprop="underName" itemscope itemtype="http://schema.org/Person"><meta itemprop="name" content="Alice Example"/></div>
      <div itemprop="reservationFor" itemscope itemtype="http://schema.org/Flight">
        <meta itemprop="flightNumber" content="1,871"/>
        <div itemprop="airline" itemscope itemtype="http://schema.org/Airline"><meta itemprop="name" content="Example Air"/><meta itemprop="iataCode" content="030"/></div>
        <div itemprop="departureAirport" itemscope itemtype="http://schema.org/Airport"><meta itemprop="name" content="Copenhagen"/><meta itemprop="iataCode" content="CPH"/></div>
        <meta itemprop="departureTime" content="2027-01-02T10:15:00+01:00"/>
        <div itemprop="arrivalAirport" itemscope itemtype="http://schema.org/Airport"><meta itemprop="name" content="Barcelona"/><meta itemprop="iataCode" content="BCN"/></div>
        <meta itemprop="arrivalTime" content="2027-01-02T13:10:00+01:00"/>
      </div></div><p>schema.org</p></body></html>"#;
    let found = find(html);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].number.as_deref(), Some("1871"));
    assert_eq!(found[0].title(), "Flight 1871 CPH → BCN");
}

#[test]
fn deeply_nested_tags_neither_overflow_the_stack_nor_take_long() {
    // A mail nesting 400k tags inside an item (and as many stray end tags)
    // once overflowed the blocking thread's stack while its items were read.
    let mut html = String::from(r#"<html><body><p>schema.org</p><div itemscope itemtype="http://schema.org/FlightReservation">"#);
    html.push_str(&"<i>".repeat(400_000));
    html.push_str(r#"<span itemprop="reservationNumber">AB12CD</span>"#);
    html.push_str(&"</b>".repeat(100_000));
    html.push_str("</div></body></html>");
    let started = std::time::Instant::now();
    let objects = extract::schema_objects(&html);
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    assert_eq!(objects.len(), 1, "{objects:#?}");
    // Run on a thread with a small stack, like spawn_blocking's.
    let html2 = html.clone();
    std::thread::Builder::new().stack_size(512 * 1024).spawn(move || extract::schema_objects(&html2)).unwrap().join().unwrap();
}

#[test]
fn items_nested_under_many_names_stay_small() {
    // Twelve items, each nested in the one before under ten names: every
    // name once took a copy of everything below it (10^12 values from a few
    // hundred bytes).
    let mut html = String::from(r#"<html><body><p>schema.org</p><div itemscope itemtype="http://schema.org/FlightReservation">"#);
    for _ in 0..12 {
        html.push_str(r#"<div itemprop="a a a a a a a a a a" itemscope itemtype="http://schema.org/Thing"><span itemprop="b c d e">x</span>"#);
    }
    html.push_str(&"</div>".repeat(13));
    html.push_str("</body></html>");
    let run = move || {
        let started = std::time::Instant::now();
        let objects = extract::schema_objects(&html);
        (started.elapsed(), serde_json::to_string(&objects).unwrap().len(), objects.len())
    };
    // On a thread with a small stack, like spawn_blocking's.
    let (took, bytes, items) = std::thread::Builder::new().stack_size(512 * 1024).spawn(run).unwrap().join().unwrap();
    assert!(took < std::time::Duration::from_secs(2), "took {took:?}");
    assert_eq!(items, 1);
    assert!(bytes < 1 << 20, "{bytes} bytes of JSON");
}

#[test]
fn a_hotel_stay_in_microdata() {
    let found = find(HOTEL);
    assert_eq!(found.len(), 1, "{found:#?}");
    let h = &found[0];
    assert_eq!(h.kind, BookingKind::Lodging);
    assert_eq!(h.name.as_deref(), Some("Hotel Example Harbour"));
    let p = h.place.as_ref().unwrap();
    assert_eq!(p.address.as_deref(), Some("1 Harbour Street, 12345 Exampleville, SE"));
    assert_eq!(h.start, "2027-02-10T15:00");
    assert_eq!(h.end.as_deref(), Some("2027-02-12T11:00"));
    assert_eq!(h.reference.as_deref(), Some("H-778201"));
    assert_eq!(h.people, vec!["Alice Example".to_string()]);
    assert_eq!(h.url.as_deref(), Some("https://hotel.example.com/booking/H-778201"));
    assert_eq!(h.location().as_deref(), Some("Hotel Example Harbour, 1 Harbour Street, 12345 Exampleville, SE"));
}

#[test]
fn a_train_in_a_graph_with_its_seat_and_platform() {
    let found = find(TRAIN);
    assert_eq!(found.len(), 1, "the organisation next to it is no booking");
    let t = &found[0];
    assert_eq!(t.kind, BookingKind::Train);
    assert_eq!(t.name.as_deref(), Some("Example Rail"));
    assert_eq!(t.number.as_deref(), Some("421"));
    assert_eq!(t.seat.as_deref(), Some("Coach 4 61"));
    assert_eq!(t.gate.as_deref(), Some("7"));
    assert_eq!(t.people, vec!["Bob Example".to_string()]);
    assert_eq!((t.start.as_str(), t.start_offset), ("2027-03-01T09:12", None));
    assert_eq!(t.title(), "Train 421 Example Central → Sample Junction");
}

#[test]
fn a_restaurant_table_from_time_elements() {
    let found = find(RESTAURANT);
    assert_eq!(found.len(), 1);
    let r = &found[0];
    assert_eq!(r.kind, BookingKind::Restaurant);
    assert_eq!(r.name.as_deref(), Some("Bistro Example"));
    assert_eq!(r.party_size, Some(4));
    assert_eq!(r.place.as_ref().and_then(|p| p.address.as_deref()), Some("2 Market Square, Exampleville"));
    assert_eq!((r.start.as_str(), r.start_offset), ("2027-01-20T19:30", Some(60)));
    assert_eq!(r.end, None);
    // Two hours when the mail gives no end.
    let (s, e) = r.span().unwrap();
    assert_eq!(e - s, 2 * 3600);
}

#[test]
fn a_cancelled_ticket_a_rental_car_and_a_bus_from_sloppy_json() {
    let found = find(MIXED);
    let kinds: Vec<BookingKind> = found.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, vec![BookingKind::Event, BookingKind::RentalCar, BookingKind::Bus], "{found:#?}");

    let ev = &found[0];
    assert_eq!(ev.status, BookingStatus::Cancelled);
    assert_eq!(ev.name.as_deref(), Some("The Example Quartet in concert"));
    assert_eq!((ev.start.as_str(), ev.start_offset), ("2027-04-02T20:00", Some(120)));
    assert_eq!(ev.place.as_ref().and_then(|p| p.address.as_deref()), Some("3 Concert Road, Exampleville"));

    let car = &found[1];
    assert_eq!(car.name.as_deref(), Some("Example Cars · Compact (Example Model)"));
    assert_eq!(car.from.as_ref().and_then(|p| p.address.as_deref()), Some("Terminal 2, Example Airport"));
    assert_eq!((car.start.as_str(), car.start_offset), ("2027-05-10T10:00", Some(-240)));
    assert_eq!(car.end.as_deref(), Some("2027-05-14T09:00"));

    // Quotes as &quot;; an arrival before the departure is dropped.
    let bus = &found[2];
    assert_eq!(bus.number.as_deref(), Some("X12"));
    assert_eq!(bus.name.as_deref(), Some("Example Coaches"));
    assert_eq!((bus.start.as_str(), bus.start_offset), ("2027-06-01T08:00", Some(0)));
    assert_eq!(bus.end, None);
}

#[test]
fn mail_without_bookings_has_none() {
    assert!(find(NEWSLETTER).is_empty());
    assert!(find("<p>Your flight EX 1415 leaves at 07:05 tomorrow.</p>").is_empty(), "no guessing from text");
    assert!(find("").is_empty());
    // A reservation without any time is left out.
    assert!(find(r#"<script type="application/ld+json">{"@context":"http://schema.org","@type":"LodgingReservation","reservationFor":{"name":"Hotel Example"}}</script>"#).is_empty());
}

#[test]
fn links_other_than_web_ones_are_dropped() {
    let html = r#"<script type="application/ld+json">{"@context":"http://schema.org","@type":"FoodEstablishmentReservation",
        "url":"javascript:alert(1)","startTime":"2027-01-20T19:30:00Z","reservationFor":{"name":"Bistro Example"}}</script>"#;
    let found = find(html);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, None);
}

#[test]
fn dates_and_times_as_senders_write_them() {
    let w = parse_when("2027-01-12T07:05:00+01:00").unwrap();
    assert_eq!((w.wall(), w.offset.map(|o| o.local_minus_utc())), ("2027-01-12T07:05".to_string(), Some(3600)));
    assert_eq!(parse_when("2027-01-12T07:05:00.000Z").unwrap().offset.map(|o| o.local_minus_utc()), Some(0));
    assert_eq!(parse_when("2027-01-12 07:05").unwrap().wall(), "2027-01-12T07:05");
    assert_eq!(parse_when("2027-01-12T07:05-0530").unwrap().offset.map(|o| o.local_minus_utc()), Some(-(5 * 3600 + 30 * 60)));
    assert_eq!(parse_when("2027-01-12T07:05+02").unwrap().offset.map(|o| o.local_minus_utc()), Some(7200));
    let d = parse_when("2027-01-12").unwrap();
    assert!(d.date_only);
    assert_eq!(d.wall(), "2027-01-12");
    for bad in ["", "tomorrow", "1899-01-01T00:00", "2027-13-01", "2027-01-12T25:00", "2027-01-12T07:05+99:00"] {
        assert!(parse_when(bad).is_none(), "{bad}");
    }
}

#[test]
fn calendar_times_keep_each_end_in_its_zone() {
    let found = find(FLIGHT);
    assert_eq!(
        times(&found[0]),
        Some(Times { start: "2027-01-12T06:05:00Z".into(), end: "2027-01-12T07:15:00Z".into(), all_day: false, floating: false })
    );
    // No offset: local times, in the zone the web app names.
    assert_eq!(
        times(&found[1]),
        Some(Times { start: "2027-01-15T18:40:00".into(), end: "2027-01-15T19:50:00".into(), all_day: false, floating: true })
    );
    // A flight leaving at 23:30 UTC-5 and landing 13:00 UTC+1 the next day.
    let html = r#"<script type="application/ld+json">{"@context":"http://schema.org","@type":"FlightReservation","reservationFor":{"@type":"Flight",
        "flightNumber":"EX20","departureAirport":{"iataCode":"JFK"},"departureTime":"2027-01-12T23:30:00-05:00",
        "arrivalAirport":{"iataCode":"ARN"},"arrivalTime":"2027-01-13T13:00:00+01:00"}}</script>"#;
    let f = &find(html)[0];
    let t = times(f).unwrap();
    assert_eq!((t.start.as_str(), t.end.as_str()), ("2027-01-13T04:30:00Z", "2027-01-13T12:00:00Z"));

    // Only the departure has an offset: the arrival elsewhere keeps its wall
    // clock (floating), not the departure's zone.
    let only_departure = html.replace("2027-01-13T13:00:00+01:00", "2027-01-13T13:00:00");
    let t = times(&find(&only_departure)[0]).unwrap();
    assert_eq!(t, Times { start: "2027-01-13T04:30:00Z".into(), end: "2027-01-13T13:00:00".into(), all_day: false, floating: false });
    // Westbound, landing "before" it left by the clock: still the arrival.
    let west = html.replace("2027-01-12T23:30:00-05:00", "2027-01-13T10:00:00+01:00").replace("2027-01-13T13:00:00+01:00", "2027-01-13T08:30:00");
    assert_eq!(times(&find(&west)[0]).unwrap().end, "2027-01-13T08:30:00");
    // No places to tell them apart: the end is in the start's zone.
    let nowhere = only_departure.replace(r#""departureAirport":{"iataCode":"JFK"},"#, "").replace(r#""arrivalAirport":{"iataCode":"ARN"},"#, "");
    let t = times(&find(&nowhere)[0]).unwrap();
    assert_eq!((t.start.as_str(), t.end.as_str()), ("2027-01-13T04:30:00Z", "2027-01-13T18:00:00Z"));
}

#[test]
fn a_stay_by_dates_is_all_day_through_the_last_day() {
    let html = r#"<script type="application/ld+json">{"@context":"http://schema.org","@type":"LodgingReservation",
        "reservationFor":{"@type":"LodgingBusiness","name":"Example Inn"},"checkinDate":"2027-02-10","checkoutDate":"2027-02-12"}</script>"#;
    let h = &find(html)[0];
    assert!(h.all_day());
    // Stored as the calendar's form stores days: the end is on the last day.
    assert_eq!(times(h), Some(Times { start: "2027-02-10T00:00:00".into(), end: "2027-02-12T23:59:59".into(), all_day: true, floating: true }));
    let (shown_start, shown_end) = crate::calendar::store::shown_times("2027-02-10".into(), "2027-02-13".into(), true);
    assert_eq!((shown_start.as_str(), shown_end.as_str()), ("2027-02-10T00:00:00", "2027-02-12T23:59:59"), "as a synced all-day event of the same days");
    let (s, e) = h.span().unwrap();
    assert_eq!(e - s, 3 * 86_400);
}

#[test]
fn the_same_booking_mailed_again_has_the_same_key() {
    let first = &find(FLIGHT)[0];
    let moved = FLIGHT.replace("2027-01-12T07:05:00+01:00", "2027-01-12T09:05:00+01:00").replace("2027-01-12T08:15:00+01:00", "2027-01-12T10:15:00+01:00");
    let again = &find(&moved)[0];
    assert_ne!(first.start, again.start);
    assert_eq!(store::item_key(first), store::item_key(again), "a new time for the same flight is the same booking");
}

// ---------------------------------------------------------------------------
// Kept per message
// ---------------------------------------------------------------------------

fn conn() -> Connection {
    let c = crate::db::pool::open_test_db();
    for (name, flags) in [("INBOX", ""), ("Archive", ""), ("Junk", "\\Junk"), ("Trash", "\\Trash")] {
        c.execute("INSERT INTO folders (name, flags) VALUES (?1, ?2)", [name, flags]).unwrap();
    }
    c
}

fn message(c: &Connection, folder: &str, uid: u32, message_id: &str, date_epoch: i64) {
    c.execute(
        "INSERT INTO messages (folder, uid, subject, date, message_id, date_epoch) VALUES (?1, ?2, 'Your booking', '', ?3, ?4)",
        rusqlite::params![folder, uid, message_id, date_epoch],
    )
    .unwrap();
}

/// Epoch seconds of a UTC wall time.
fn at(s: &str) -> i64 {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap().and_utc().timestamp()
}

#[test]
fn a_message_is_read_once_and_its_bookings_kept() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    assert_eq!(scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap().found, 2);
    // Read again: what was kept (the HTML is not looked at).
    assert_eq!(scan(&c, "INBOX", 1, Some("<p>schema.org</p>"), None, false, &NO_CHECK).unwrap().found, 2);
    let kept = store::for_message(&c, "INBOX", 1).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].booking, find(FLIGHT)[0]);
    assert_eq!((kept[0].idx, kept[1].idx), (0, 1));
    assert_eq!(kept[0].event_id, None);

    // Moved: the bookings go with the Message-ID.
    c.execute("UPDATE messages SET folder = 'Archive', uid = 9 WHERE uid = 1", []).unwrap();
    assert_eq!(store::for_message(&c, "Archive", 9).unwrap().len(), 2);

    // Mail without schema.org data leaves no row behind.
    message(&c, "INBOX", 2, "<n@example.com>", 100);
    assert_eq!(scan(&c, "INBOX", 2, Some("<p>Hello Bob</p>"), None, false, &NO_CHECK).unwrap().found, 0);
    let scans: i64 = c.query_row("SELECT COUNT(*) FROM mail_booking_scans", [], |r| r.get(0)).unwrap();
    assert_eq!(scans, 1);
}

#[test]
fn junk_trash_and_mail_without_a_message_id_are_not_read() {
    let c = conn();
    message(&c, "Junk", 1, "<j@example.com>", 100);
    assert_eq!(scan(&c, "Junk", 1, Some(FLIGHT), None, true, &NO_CHECK).unwrap().found, 0);
    c.execute("INSERT INTO messages (folder, uid, subject, date) VALUES ('INBOX', 3, 's', '')", []).unwrap();
    assert_eq!(scan(&c, "INBOX", 3, Some(FLIGHT), None, false, &NO_CHECK).unwrap().found, 0);
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM mail_bookings", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn happening_soon_has_the_newest_mail_of_each_booking_and_leaves_out_dismissed_and_junk() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    // The airline moves the outbound flight two hours later.
    let moved = FLIGHT.replace("T07:05:00+01:00", "T09:05:00+01:00").replace("T08:15:00+01:00", "T10:15:00+01:00");
    message(&c, "INBOX", 2, "<f2@air.example.com>", 200);
    scan(&c, "INBOX", 2, Some(&moved), None, false, &NO_CHECK).unwrap();
    message(&c, "INBOX", 3, "<h@hotel.example.com>", 150);
    scan(&c, "INBOX", 3, Some(HOTEL), None, false, &NO_CHECK).unwrap();

    let soon = store::coming(&c, at("2027-01-10T00:00"), at("2027-01-20T00:00")).unwrap();
    let titles: Vec<(String, u32)> = soon.iter().map(|s| (s.found.booking.title(), s.uid)).collect();
    assert_eq!(titles, vec![("Flight EX 1415 ARN → CPH".to_string(), 2), ("Flight EX 1416 CPH → ARN".to_string(), 2)]);
    assert_eq!(soon[0].found.booking.start, "2027-01-12T09:05");
    assert_eq!(soon[0].subject, "Your booking");

    // Under way counts: the stay from 10 to 12 February, asked on the 11th.
    let stay = store::coming(&c, at("2027-02-11T12:00"), at("2027-02-12T00:00")).unwrap();
    assert_eq!(stay.len(), 1);
    assert_eq!(stay[0].found.booking.kind, BookingKind::Lodging);

    store::dismiss(&c, &soon[1].found.key, true).unwrap();
    let soon = store::coming(&c, at("2027-01-10T00:00"), at("2027-01-20T00:00")).unwrap();
    assert_eq!(soon.len(), 1);
    assert!(store::for_message(&c, "INBOX", 2).unwrap()[1].dismissed);

    // Both mails in the trash: nothing.
    c.execute("UPDATE messages SET folder = 'Trash' WHERE uid IN (1, 2)", []).unwrap();
    assert!(store::coming(&c, at("2027-01-10T00:00"), at("2027-01-20T00:00")).unwrap().is_empty());
}

#[test]
fn the_link_to_the_event_lasts_while_the_event_does() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    let key = store::for_message(&c, "INBOX", 1).unwrap()[0].key.clone();
    c.execute(
        "INSERT INTO calendar_events (id, title, start_time, end_time) VALUES ('ev-1', 'Flight', '2027-01-12T06:05:00Z', '2027-01-12T07:15:00Z')",
        [],
    )
    .unwrap();
    store::link(&c, &key, Some("ev-1")).unwrap();
    let kept = store::for_message(&c, "INBOX", 1).unwrap();
    assert_eq!(kept[0].event_id.as_deref(), Some("ev-1"));
    assert_eq!(kept[1].event_id, None);

    // A later mail about the same flight finds the same event.
    message(&c, "INBOX", 2, "<f2@air.example.com>", 200);
    scan(&c, "INBOX", 2, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    assert_eq!(store::one(&c, "INBOX", 2, 0).unwrap().unwrap().event_id.as_deref(), Some("ev-1"));

    c.execute("DELETE FROM calendar_events WHERE id = 'ev-1'", []).unwrap();
    assert_eq!(store::for_message(&c, "INBOX", 1).unwrap()[0].event_id, None, "deleted from the calendar: add makes a new one");
}

#[test]
fn a_newer_reader_reads_old_scans_again() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    store::save(&c, "<f1@air.example.com>", &[], VERSION - 1).unwrap();
    assert_eq!(scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap().found, 2);
}

// ---------------------------------------------------------------------------
// Without schema.org data (#272): rules, attachments
// ---------------------------------------------------------------------------

/// No sender authenticated (no `Authentication-Results` anyone trusts).
const NO_CHECK: SenderCheck = SenderCheck { raw_headers: "", login: "alice@example.com", admin_ids: &[] };

static TRUSTED: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec!["mx.example.com".to_string()]);
/// The receiving server (trusted) found DMARC passed for the rail and SJ
/// senders' domains, as it writes it.
static AUTHENTICATED: std::sync::LazyLock<SenderCheck<'static>> = std::sync::LazyLock::new(|| SenderCheck {
    raw_headers: "Authentication-Results: mx.example.com; dkim=pass header.d=rail.example.com; dkim=pass header.d=sj.se\r\n",
    login: "alice@example.com",
    admin_ids: &TRUSTED,
});

fn message_from(c: &Connection, uid: u32, message_id: &str, from: &str, subject: &str, date_epoch: i64) {
    c.execute(
        "INSERT INTO messages (folder, uid, subject, from_address, date, message_id, date_epoch) VALUES ('INBOX', ?1, ?2, ?3, '', ?4, ?5)",
        rusqlite::params![uid, subject, from, message_id, date_epoch],
    )
    .unwrap();
}

const RAIL_HTML: &str = "<p>Booking confirmation</p><p>Booking reference: ER4821</p><p>Your journey</p>\
<p>Outbound<br>Departs: 12 March 2027 07:42<br>Arrives: 10:58<br>From: Example Central<br>To: Sampleton<br>Train 421</p>\
<p>Passenger: Alice Example</p>";

#[test]
fn a_senders_rule_reads_mail_without_schema_org_data() {
    let c = conn();
    let rules = rave_itinerary::rules::examples();
    message_from(&c, 1, "<r1@rail.example.com>", "no-reply@rail.example.com", "Booking confirmation", at("2027-02-20T10:00"));
    let s = scan_with(&c, "INBOX", 1, Some(RAIL_HTML), None, rules, &AUTHENTICATED).unwrap();
    assert_eq!((s.found, s.read_now), (1, true));
    let kept = store::for_message(&c, "INBOX", 1).unwrap();
    let b = &kept[0].booking;
    assert_eq!((b.kind, b.start.as_str(), b.end.as_deref()), (BookingKind::Train, "2027-03-12T07:42", Some("2027-03-12T10:58")));
    assert_eq!((b.number.as_deref(), b.reference.as_deref()), (Some("421"), Some("ER4821")));
    assert_eq!(b.people, ["Alice Example"]);
    assert_eq!(b.title(), "Train 421 Example Central → Sampleton");
    // Read once.
    assert!(!scan_with(&c, "INBOX", 1, Some(RAIL_HTML), None, rules, &AUTHENTICATED).unwrap().read_now);
    // The same text from another sender: no rule, nothing kept.
    message_from(&c, 2, "<r2@example.net>", "someone@example.net", "Booking confirmation", at("2027-02-20T10:00"));
    assert_eq!(scan_with(&c, "INBOX", 2, Some(RAIL_HTML), None, rules, &AUTHENTICATED).unwrap().found, 0);
    assert!(store::for_message(&c, "INBOX", 2).unwrap().is_empty());
    // The rail sender's address, but nothing trusted vouches for it (anyone
    // can write a From): the rule does not read it.
    message_from(&c, 3, "<r3@rail.example.com>", "no-reply@rail.example.com", "Booking confirmation", at("2027-02-20T10:00"));
    let s = scan_with(&c, "INBOX", 3, Some(RAIL_HTML), None, rules, &NO_CHECK).unwrap();
    assert_eq!((s.found, s.sender.as_str()), (0, ""));
    // Authenticated: its sender goes on to the attachments' rules.
    message_from(&c, 4, "<r4@rail.example.com>", "no-reply@rail.example.com", "Booking confirmation", at("2027-02-20T10:00"));
    assert_eq!(scan_with(&c, "INBOX", 4, Some(RAIL_HTML), None, rules, &AUTHENTICATED).unwrap().sender, "no-reply@rail.example.com");
}

/// A made-up SJ confirmation as HTML, made plain as the server does.
const SJ_HTML: &str = include_str!("../../crates/itinerary/fixtures/sj-confirmation.html");

#[test]
fn the_built_in_sj_rule_reads_its_html_confirmation() {
    let c = conn();
    message_from(&c, 1, "<sj1@info.sj.se>", "no-reply@info.sj.se", "Bokningsbekräftelse ABC123XY", at("2027-02-20T10:00"));
    let s = scan_with(&c, "INBOX", 1, Some(SJ_HTML), Some("Gå till länken nedan för att se detta e-postmeddelande på en webbsida"), rave_itinerary::rules::builtin(), &AUTHENTICATED).unwrap();
    assert_eq!(s.found, 1);
    let b = &store::for_message(&c, "INBOX", 1).unwrap()[0].booking;
    assert_eq!((b.kind, b.start.as_str(), b.end.as_deref()), (BookingKind::Train, "2027-03-12T07:05", Some("2027-03-12T10:12")));
    assert_eq!((b.number.as_deref(), b.reference.as_deref()), (Some("421"), Some("ABC123XY")));
    assert_eq!(b.people, ["Alice Example"]);
    assert_eq!(b.title(), "Train 421 Stockholm Central → Göteborg Central");
    // Without the BOOKING_RULES_DIR, the readers use the built-in rules.
    assert!(super::rules().any_for("no-reply@info.sj.se"));
}

#[test]
fn a_boarding_pass_fills_in_the_confirmations_flight() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", at("2027-01-05T10:00"));
    scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    // The outbound flight's boarding pass (EX 1415 on 12 January, day 12).
    let mut pass = rave_itinerary::Booking::new(rave_itinerary::Kind::Flight, "2027-01-12".into());
    pass.number = Some("EX1415".into());
    pass.reference = find(FLIGHT)[0].reference.clone();
    pass.seat = Some("14C".into());
    pass.people = vec!["Carol Example".into()];
    pass.from = Some(rave_itinerary::Place::code("ARN"));
    let n = store::add(&c, "INBOX", 1, vec![pass], VERSION).unwrap().total;
    assert_eq!(n, 2, "one booking each way, as before");
    let kept = store::for_message(&c, "INBOX", 1).unwrap();
    // The confirmation's fields stay; what it lacks comes from the pass.
    assert_eq!(kept[0].booking.seat, find(FLIGHT)[0].seat);
    assert!(kept[0].booking.people.contains(&"Carol Example".to_string()), "{:?}", kept[0].booking.people);
    assert_eq!(kept[0].booking.start, find(FLIGHT)[0].start, "the confirmation's time kept");
    // A pass for a flight the mail does not have: a booking of its own, all day.
    let mut other = rave_itinerary::Booking::new(rave_itinerary::Kind::Flight, "2027-02-01".into());
    other.number = Some("XY 9".into());
    other.from = Some(rave_itinerary::Place::code("GOT"));
    other.to = Some(rave_itinerary::Place::code("AMS"));
    assert_eq!(store::add(&c, "INBOX", 1, vec![other], VERSION).unwrap().total, 3);
    let kept = store::for_message(&c, "INBOX", 1).unwrap();
    assert!(kept[2].booking.all_day());
    assert_eq!(kept[2].booking.title(), "Flight XY 9 GOT → AMS");
}

#[test]
fn which_attachments_are_read_for_bookings() {
    use itinerary::{Input, input_of};
    assert_eq!(input_of("application/vnd.apple.pkpass", Some("pass.pkpass"), 40_000, false), Some(Input::Pass));
    assert_eq!(input_of("application/octet-stream", Some("Boarding pass.pdf"), 90_000, false), Some(Input::Pdf));
    assert_eq!(input_of("image/png", Some("ticket.png"), 30_000, false), Some(Input::Picture));
    assert_eq!(input_of("image/png", Some("logo.png"), 30_000, true), None, "a picture in the HTML");
    assert_eq!(input_of("image/gif", Some("pixel.gif"), 40, false), None);
    assert_eq!(input_of("application/pdf", Some("huge.pdf"), 50 << 20, false), None);
    assert_eq!(input_of("text/plain", Some("notes.txt"), 100, false), None);
    let scanned = Scanned { found: 0, read_now: true, date_epoch: chrono::Utc::now().timestamp() - 86_400, ..Default::default() };
    let pdf = vec![("application/pdf".to_string(), Some("t.pdf".to_string()), 9000usize, false)];
    assert!(wants_attachments(&scanned, &pdf));
    assert!(!wants_attachments(&Scanned { read_now: false, ..scanned.clone() }, &pdf), "read before");
    assert!(!wants_attachments(&Scanned { date_epoch: 1_000, ..scanned.clone() }, &pdf), "old mail");
    assert!(!wants_attachments(&scanned, &[]));
}

#[test]
fn bookings_map_one_to_one() {
    for b in find(FLIGHT).into_iter().chain(find(HOTEL)).chain(find(MIXED)) {
        assert_eq!(itinerary::from_itinerary(itinerary::to_itinerary(b.clone())), b);
    }
}

/// A one-leg BCBP boarding pass (made-up data) for day `day` of the year.
fn bcbp(day: u32) -> String {
    format!("M1{:<20}E{:<7}{}{}{:<3}{:<5}{:03}Y{:>4}0001 100", "EXAMPLE/ALICE MS", "ABC123", "ARN", "LHR", "XY", "0123", day, "012A")
}

#[tokio::test]
async fn a_wallet_pass_attachment_gives_its_flight() {
    use std::io::Write;
    let pass = serde_json::json!({
        "organizationName": "Example Air", "relevantDate": "2027-02-14T07:05+01:00",
        "barcodes": [{"format": "PKBarcodeFormatPDF417", "message": bcbp(45)}],
        "boardingPass": {"transitType": "PKTransitTypeAir"}
    });
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("pass.json", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(pass.to_string().as_bytes()).unwrap();
    let data = zip.finish().unwrap().into_inner();
    let attachment = crate::imap::types::ImapAttachment {
        filename: Some("BoardingPass.pkpass".into()),
        content_type: "application/vnd.apple.pkpass".into(),
        size: data.len(),
        data,
        content_id: None,
    };
    let inputs = itinerary::inputs(std::slice::from_ref(&attachment));
    assert_eq!(inputs.len(), 1);
    let found = itinerary::from_attachments("user-itin", &inputs, &itinerary::MailFacts { from: String::new(), subject: String::new(), date: chrono::NaiveDate::from_ymd_opt(2027, 2, 13).unwrap() }).await;
    let b = itinerary::from_itinerary(found.into_iter().next().unwrap());
    assert_eq!((b.kind, b.start.as_str(), b.start_offset), (BookingKind::Flight, "2027-02-14T07:05", Some(60)));
    assert_eq!((b.number.as_deref(), b.seat.as_deref(), b.reference.as_deref()), (Some("XY 123"), Some("12A"), Some("ABC123")));
    assert_eq!(b.title(), "Flight XY 123 ARN → LHR");
}

/// A Wallet pass for flight XY 123 on 14 February 2027, as an attachment.
fn wallet_pass() -> crate::imap::types::ImapAttachment {
    use std::io::Write;
    let pass = serde_json::json!({
        "organizationName": "Example Air", "relevantDate": "2027-02-14T07:05+01:00",
        "barcodes": [{"format": "PKBarcodeFormatPDF417", "message": bcbp(45)}],
        "boardingPass": {"transitType": "PKTransitTypeAir"}
    });
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("pass.json", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(pass.to_string().as_bytes()).unwrap();
    let data = zip.finish().unwrap().into_inner();
    crate::imap::types::ImapAttachment { filename: Some("BoardingPass.pkpass".into()), content_type: "application/vnd.apple.pkpass".into(), size: data.len(), data, content_id: None }
}

#[tokio::test]
async fn bookings_found_in_the_attachments_tell_the_open_rave() {
    use crate::realtime::events::{EventBus, MailEvent};
    let dir = tempfile::TempDir::new().unwrap();
    let user = crate::auth::user_data::hash_email("alice@example.com");
    crate::auth::user_data::provision_user_data(dir.path().to_str().unwrap(), &user).unwrap();
    let pools = crate::db::pool::DbPoolManager::new(dir.path().to_str().unwrap().to_string(), 2, std::time::Duration::from_secs(600), 100);
    let sent = at("2027-02-10T10:00");
    crate::db::pool::with_user_db(&pools, &user, move |c| {
        c.execute("INSERT INTO folders (name, flags) VALUES ('INBOX', '')", []).unwrap();
        message(c, "INBOX", 7, "<p1@air.example.com>", sent);
        Ok::<_, String>(())
    })
    .await
    .unwrap();
    let bus = EventBus::new();
    let mut alice = bus.subscribe(&user).await;
    let mut bob = bus.subscribe(&crate::auth::user_data::hash_email("bob@example.com")).await;
    let inputs = itinerary::inputs(&[wallet_pass()]);
    let sent_scan = Scanned { date_epoch: sent, read_now: true, ..Default::default() };

    assert_eq!(read_attachments(&pools, &bus, &user, "INBOX", 7, &inputs, &sent_scan).await.unwrap(), 1);
    match alice.try_recv() {
        Ok(MailEvent::BookingsFound { folder, uid, count }) => assert_eq!((folder.as_str(), uid, count), ("INBOX", 7, 1)),
        other => panic!("expected BookingsFound, got {other:?}"),
    }
    assert!(bob.try_recv().is_err(), "only the user whose message it is");

    // Read again (nothing new): nothing to tell.
    assert_eq!(read_attachments(&pools, &bus, &user, "INBOX", 7, &inputs, &sent_scan).await.unwrap(), 1);
    assert!(alice.try_recv().is_err(), "what the message has did not change");
    // Attachments without bookings: nothing either.
    assert_eq!(read_attachments(&pools, &bus, &user, "INBOX", 7, &[], &sent_scan).await.unwrap(), 1);
    assert!(alice.try_recv().is_err());
}

#[test]
fn adding_reports_whether_the_message_changed() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", at("2027-01-05T10:00"));
    scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    assert_eq!(store::add(&c, "INBOX", 1, vec![], VERSION).unwrap(), store::Added { total: 2, changed: false });
    // The confirmation's own flight again, nothing more to it.
    let same = itinerary::to_itinerary(find(FLIGHT)[0].clone());
    assert!(!store::add(&c, "INBOX", 1, vec![same], VERSION).unwrap().changed);
    let mut seat = rave_itinerary::Booking::new(rave_itinerary::Kind::Flight, "2027-01-12".into());
    seat.number = Some("EX1415".into());
    seat.reference = find(FLIGHT)[0].reference.clone();
    seat.people = vec!["Carol Example".into()];
    seat.from = Some(rave_itinerary::Place::code("ARN"));
    assert_eq!(store::add(&c, "INBOX", 1, vec![seat], VERSION).unwrap(), store::Added { total: 2, changed: true }, "filled in");
    assert_eq!(store::add(&c, "INBOX", 9, vec![], VERSION).unwrap(), store::Added::default(), "no such message");
}

#[test]
fn a_booking_read_again_with_another_key_keeps_its_event() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    scan(&c, "INBOX", 1, Some(FLIGHT), None, false, &NO_CHECK).unwrap();
    // As an older reader keyed it (the flight number read differently).
    c.execute("UPDATE mail_bookings SET item_key = 'old-key' WHERE idx = 0", []).unwrap();
    c.execute(
        "INSERT INTO calendar_events (id, title, start_time, end_time) VALUES ('ev-1', 'Flight', '2027-01-12T06:05:00Z', '2027-01-12T07:15:00Z')",
        [],
    )
    .unwrap();
    store::link(&c, "old-key", Some("ev-1")).unwrap();
    store::save(&c, "<f1@air.example.com>", &find(FLIGHT), VERSION).unwrap();
    let again = store::for_message(&c, "INBOX", 1).unwrap();
    assert_ne!(again[0].key, "old-key");
    assert_eq!(again[0].event_id.as_deref(), Some("ev-1"), "adding it again updates that event");
    assert_eq!(again[1].event_id, None, "the other flight is another booking");

    // Another booking in its place (another start) does not take the event.
    c.execute("UPDATE mail_bookings SET item_key = 'old-key-2', starts_at = starts_at + 3600 WHERE idx = 1", []).unwrap();
    store::link(&c, "old-key-2", Some("ev-1")).unwrap();
    store::save(&c, "<f1@air.example.com>", &find(FLIGHT), VERSION).unwrap();
    assert_eq!(store::for_message(&c, "INBOX", 1).unwrap()[1].event_id, None);
}

/// A one-page PDF with `lines` as its text (Helvetica, a line each).
fn text_pdf(lines: &[String]) -> Vec<u8> {
    use lopdf::{Object, dictionary};
    let mut content = String::from("BT /F1 11 Tf 14 TL 50 750 Td ");
    for l in lines {
        content.push_str(&format!("({l}) Tj T* "));
    }
    content.push_str("ET");
    let font = (900, 0);
    let res = dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font) } };
    let extra = vec![(font, Object::Dictionary(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" }))];
    crate::search::builtin::tests::pdf_page(content.into_bytes(), &[], Some(res), extra)
}

/// A made-up coach company's e-ticket (the example rule `example-coach`) as a PDF attachment.
fn coach_ticket_pdf(ticket: &str, day: u32) -> crate::imap::types::ImapAttachment {
    let lines = [
        "EXAMPLE COACH E-TICKET".to_string(),
        format!("Ticket no. {ticket}"),
        "Passenger Carol Example".into(),
        "Line X12".into(),
        "From Example Town Bus Station".into(),
        "To Sampleton Airport".into(),
        format!("Date 2027-06-{day:02} Departure 08:00 Arrival 10:30"),
    ];
    let data = text_pdf(&lines);
    crate::imap::types::ImapAttachment { filename: Some(format!("{ticket}.pdf")), content_type: "application/pdf".into(), size: data.len(), data, content_id: None }
}

#[tokio::test]
async fn the_text_of_a_pdf_attachment_reaches_the_senders_rules() {
    let reader = crate::search::extract::tests::builtin_reading_pdfs();
    let rules = rave_itinerary::rules::examples();
    let coach = "tickets@coach.example.com";
    let inputs = itinerary::inputs(&[coach_ticket_pdf("EC-55001", 1)]);
    assert_eq!(inputs.len(), 1);
    let texts = itinerary::pdf_texts(&inputs, coach, rules, Some(&reader)).await;
    assert_eq!(texts.len(), 1);
    // As `from_attachments` hands them to the rules.
    let date = chrono::NaiveDate::from_ymd_opt(2027, 5, 20).unwrap();
    let sources = rave_itinerary::Sources {
        mail: rave_itinerary::Mail { from: coach, subject: "Your e-ticket", date },
        body: "",
        schema: Vec::new(),
        passes: &[],
        codes: &[],
        pdf_texts: &texts,
    };
    let found = rave_itinerary::bookings(&sources, rules);
    assert_eq!(found.len(), 1, "{found:#?} from {texts:?}");
    let b = itinerary::from_itinerary(found.into_iter().next().unwrap());
    assert_eq!((b.kind, b.start.as_str(), b.end.as_deref()), (BookingKind::Bus, "2027-06-01T08:00", Some("2027-06-01T10:30")));
    assert_eq!((b.number.as_deref(), b.reference.as_deref(), b.name.as_deref()), (Some("X12"), Some("EC-55001"), Some("Example Coach")));
    assert_eq!(b.people, ["Carol Example"]);

    // A sender that is not authenticated (`scan` leaves `from` empty) or
    // has no rule for PDFs: the PDF's text is not read. No reader: no text.
    assert!(itinerary::pdf_texts(&inputs, "", rules, Some(&reader)).await.is_empty());
    assert!(itinerary::pdf_texts(&inputs, "no-reply@rail.example.com", rules, Some(&reader)).await.is_empty());
    assert!(itinerary::pdf_texts(&inputs, coach, rules, None).await.is_empty());

    // At most three PDFs a mail are read.
    let four: Vec<_> = (1..=4).map(|d| coach_ticket_pdf(&format!("EC-5500{d}"), d)).collect();
    let texts = itinerary::pdf_texts(&itinerary::inputs(&four), coach, rules, Some(&reader)).await;
    assert_eq!(texts.len(), 3);
    assert!(texts[2].contains("EC-55003"), "{texts:?}");
}
