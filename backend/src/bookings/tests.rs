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
    assert_eq!(scan(&c, "INBOX", 1, Some(FLIGHT), false).unwrap(), 2);
    // Read again: what was kept (the HTML is not looked at).
    assert_eq!(scan(&c, "INBOX", 1, Some("<p>schema.org</p>"), false).unwrap(), 2);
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
    assert_eq!(scan(&c, "INBOX", 2, Some("<p>Hello Bob</p>"), false).unwrap(), 0);
    let scans: i64 = c.query_row("SELECT COUNT(*) FROM mail_booking_scans", [], |r| r.get(0)).unwrap();
    assert_eq!(scans, 1);
}

#[test]
fn junk_trash_and_mail_without_a_message_id_are_not_read() {
    let c = conn();
    message(&c, "Junk", 1, "<j@example.com>", 100);
    assert_eq!(scan(&c, "Junk", 1, Some(FLIGHT), true).unwrap(), 0);
    c.execute("INSERT INTO messages (folder, uid, subject, date) VALUES ('INBOX', 3, 's', '')", []).unwrap();
    assert_eq!(scan(&c, "INBOX", 3, Some(FLIGHT), false).unwrap(), 0);
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM mail_bookings", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn happening_soon_has_the_newest_mail_of_each_booking_and_leaves_out_dismissed_and_junk() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    scan(&c, "INBOX", 1, Some(FLIGHT), false).unwrap();
    // The airline moves the outbound flight two hours later.
    let moved = FLIGHT.replace("T07:05:00+01:00", "T09:05:00+01:00").replace("T08:15:00+01:00", "T10:15:00+01:00");
    message(&c, "INBOX", 2, "<f2@air.example.com>", 200);
    scan(&c, "INBOX", 2, Some(&moved), false).unwrap();
    message(&c, "INBOX", 3, "<h@hotel.example.com>", 150);
    scan(&c, "INBOX", 3, Some(HOTEL), false).unwrap();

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
    scan(&c, "INBOX", 1, Some(FLIGHT), false).unwrap();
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
    scan(&c, "INBOX", 2, Some(FLIGHT), false).unwrap();
    assert_eq!(store::one(&c, "INBOX", 2, 0).unwrap().unwrap().event_id.as_deref(), Some("ev-1"));

    c.execute("DELETE FROM calendar_events WHERE id = 'ev-1'", []).unwrap();
    assert_eq!(store::for_message(&c, "INBOX", 1).unwrap()[0].event_id, None, "deleted from the calendar: add makes a new one");
}

#[test]
fn a_newer_reader_reads_old_scans_again() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    store::save(&c, "<f1@air.example.com>", &[], VERSION - 1).unwrap();
    assert_eq!(scan(&c, "INBOX", 1, Some(FLIGHT), false).unwrap(), 2);
}

#[test]
fn a_booking_read_again_with_another_key_keeps_its_event() {
    let c = conn();
    message(&c, "INBOX", 1, "<f1@air.example.com>", 100);
    scan(&c, "INBOX", 1, Some(FLIGHT), false).unwrap();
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
