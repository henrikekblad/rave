//! schema.org reservations ([`super::extract`]'s objects) as [`Booking`]s:
//! the kinds Rave reads, their times as written (wall clock and UTC offset)
//! and what a calendar entry or the reading pane shows. Field shapes follow
//! schema.org and what airlines, rail and hotel senders write in practice
//! (a flight number with its airline code in front, a date and time with a
//! space, an offset without a colon).

use chrono::{FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest text kept from a field (characters).
const MAX_FIELD: usize = 300;
/// Most bookings kept from one mail.
pub const MAX_BOOKINGS: usize = 20;
/// Most people named on a booking.
const MAX_PEOPLE: usize = 9;
/// Years a booking may be in.
const YEARS: std::ops::RangeInclusive<i32> = 2000..=2100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BookingKind {
    Flight,
    Train,
    Bus,
    Lodging,
    Restaurant,
    Event,
    RentalCar,
}

impl BookingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BookingKind::Flight => "flight",
            BookingKind::Train => "train",
            BookingKind::Bus => "bus",
            BookingKind::Lodging => "lodging",
            BookingKind::Restaurant => "restaurant",
            BookingKind::Event => "event",
            BookingKind::RentalCar => "rental_car",
        }
    }

    fn of(schema_type: &str) -> Option<BookingKind> {
        Some(match schema_type {
            "FlightReservation" => BookingKind::Flight,
            "TrainReservation" => BookingKind::Train,
            "BusReservation" => BookingKind::Bus,
            "LodgingReservation" => BookingKind::Lodging,
            "FoodEstablishmentReservation" => BookingKind::Restaurant,
            "EventReservation" => BookingKind::Event,
            "RentalCarReservation" => BookingKind::RentalCar,
            _ => return None,
        })
    }

    /// How long it lasts when the mail gives no end (minutes).
    fn default_minutes(self) -> i64 {
        match self {
            BookingKind::Restaurant | BookingKind::Event => 120,
            _ => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BookingStatus {
    Confirmed,
    Pending,
    Cancelled,
}

/// A place: an airport, station, stop, hotel, restaurant or venue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct BookingPlace {
    pub name: Option<String>,
    /// IATA airport code (ARN) or the like.
    pub code: Option<String>,
    /// One line: street, postal code and town, country.
    pub address: Option<String>,
}

impl BookingPlace {
    fn is_empty(&self) -> bool {
        self.name.is_none() && self.code.is_none() && self.address.is_none()
    }

    /// The code, else the name.
    pub fn short(&self) -> Option<&str> {
        self.code.as_deref().or(self.name.as_deref())
    }

    /// Name and address, as a calendar's location.
    pub fn location(&self) -> Option<String> {
        let parts: Vec<&str> = [self.name.as_deref(), self.address.as_deref()].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// A time as the mail writes it: the wall clock where it happens, and its
/// UTC offset when given (`None`: local time, zone unknown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub local: NaiveDateTime,
    pub offset: Option<FixedOffset>,
    /// A date without a time.
    pub date_only: bool,
}

impl When {
    /// Epoch seconds: exact with an offset, the wall clock as UTC without.
    pub fn epoch(&self) -> i64 {
        match self.offset {
            Some(o) => o.from_local_datetime(&self.local).single().map_or(self.local.and_utc().timestamp(), |t| t.timestamp()),
            None => self.local.and_utc().timestamp(),
        }
    }

    /// The wall clock as ISO 8601 (`2027-01-12T07:05`), or the date (`2027-01-12`).
    pub fn wall(&self) -> String {
        if self.date_only { self.local.format("%Y-%m-%d").to_string() } else { self.local.format("%Y-%m-%dT%H:%M").to_string() }
    }

    fn plus_minutes(&self, minutes: i64) -> When {
        When { local: self.local + chrono::Duration::minutes(minutes), ..*self }
    }
}

/// A booking found in a mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct Booking {
    pub kind: BookingKind,
    pub status: BookingStatus,
    /// The hotel, restaurant, event or car; for travel the carrier (airline,
    /// rail or bus company).
    pub name: Option<String>,
    /// Flight, train or bus number (`SK 1415`, `9001`).
    pub number: Option<String>,
    /// Where travel starts and ends; where a rental car is picked up and left.
    pub from: Option<BookingPlace>,
    pub to: Option<BookingPlace>,
    /// Where the stay, table or event is.
    pub place: Option<BookingPlace>,
    /// Start as the wall clock where it happens (`2027-01-12T07:05`), or a
    /// date (`2027-01-12`) when no time is given.
    pub start: String,
    /// UTC offset of `start` in minutes, when the mail gives one.
    pub start_offset: Option<i32>,
    pub end: Option<String>,
    pub end_offset: Option<i32>,
    /// Booking reference.
    pub reference: Option<String>,
    pub seat: Option<String>,
    /// Terminal, gate, platform or coach, as one short line.
    pub gate: Option<String>,
    /// Guests at a table, or the people the booking is for.
    pub party_size: Option<u32>,
    pub people: Vec<String>,
    /// The sender's page for the booking (http/https only).
    pub url: Option<String>,
}

impl Booking {
    pub fn start_when(&self) -> Option<When> {
        when_of(&self.start, self.start_offset)
    }

    pub fn end_when(&self) -> Option<When> {
        self.end.as_deref().and_then(|e| when_of(e, self.end_offset))
    }

    pub fn all_day(&self) -> bool {
        self.start.len() == 10
    }

    /// Start and end in epoch seconds (an end at least the start; a stay's
    /// last day counted whole).
    pub fn span(&self) -> Option<(i64, i64)> {
        let start = self.start_when()?;
        let end = match self.end_when() {
            Some(e) if e.date_only => e.epoch() + 86_400,
            Some(e) => e.epoch(),
            None if start.date_only => start.epoch() + 86_400,
            None => start.plus_minutes(self.kind.default_minutes()).epoch(),
        };
        Some((start.epoch(), end.max(start.epoch())))
    }

    /// A short English title (the web app writes its own, in the user's language).
    pub fn title(&self) -> String {
        let route = match (self.from.as_ref().and_then(BookingPlace::short), self.to.as_ref().and_then(BookingPlace::short)) {
            (Some(a), Some(b)) => format!(" {a} → {b}"),
            _ => String::new(),
        };
        let name = self.name.clone().unwrap_or_default();
        match self.kind {
            BookingKind::Flight => format!("Flight {}{route}", self.number.as_deref().unwrap_or(&name)).trim().to_string(),
            BookingKind::Train => format!("Train {}{route}", self.number.as_deref().unwrap_or(&name)).trim().to_string(),
            BookingKind::Bus => format!("Bus {}{route}", self.number.as_deref().unwrap_or(&name)).trim().to_string(),
            BookingKind::RentalCar => format!("Rental car {name}").trim().to_string(),
            BookingKind::Lodging | BookingKind::Restaurant | BookingKind::Event => if name.is_empty() { "Booking".to_string() } else { name },
        }
    }

    /// Where the calendar entry is: the departure, else the place.
    pub fn location(&self) -> Option<String> {
        match self.kind {
            BookingKind::Flight | BookingKind::Train | BookingKind::Bus | BookingKind::RentalCar => self.from.as_ref().and_then(BookingPlace::location),
            _ => self.place.as_ref().and_then(BookingPlace::location),
        }
    }

    /// What identifies the booking across mails (an update or cancellation
    /// is the same booking): its reference with the trip or place, else
    /// what it is and when.
    pub fn identity(&self) -> String {
        let place = |p: &Option<BookingPlace>| p.as_ref().and_then(|p| p.code.clone().or_else(|| p.name.clone())).unwrap_or_default().to_lowercase();
        let what = match self.kind {
            BookingKind::Flight | BookingKind::Train | BookingKind::Bus => {
                format!("{}|{}", self.number.as_deref().unwrap_or_default().replace(' ', "").to_lowercase(), place(&self.from))
            }
            BookingKind::RentalCar => place(&self.from),
            _ => self.name.as_deref().unwrap_or_default().to_lowercase(),
        };
        match self.reference.as_deref() {
            Some(r) => format!("{}|ref:{}|{what}", self.kind.as_str(), r.to_lowercase()),
            None => format!("{}|{what}|{}", self.kind.as_str(), self.start.get(..10).unwrap_or(&self.start)),
        }
    }
}

fn when_of(wall: &str, offset: Option<i32>) -> Option<When> {
    let w = parse_when(wall)?;
    Some(When { offset: offset.and_then(|m| FixedOffset::east_opt(m * 60)), ..w })
}

// ---------------------------------------------------------------------------
// Reading schema.org values
// ---------------------------------------------------------------------------

/// The schema.org type name of an object (`FlightReservation` of
/// `http://schema.org/FlightReservation`, `schema:...` or a list of types).
fn type_of(v: &Value) -> Option<&str> {
    let t = match v.get("@type")? {
        Value::Array(list) => list.iter().find_map(Value::as_str)?,
        Value::String(s) => s.as_str(),
        _ => return None,
    };
    let t = t.trim();
    Some(t.rsplit(['/', ':', '#']).next().unwrap_or(t))
}

/// A property: the first when there are several.
fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v.get(key)? {
        Value::Array(list) => list.first(),
        Value::Null => None,
        other => Some(other),
    }
}

fn clip(s: &str) -> Option<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then(|| s.chars().take(MAX_FIELD).collect())
}

/// A property as text: a string or number, or an object's `name` (`@value`).
fn text(v: &Value, key: &str) -> Option<String> {
    as_text(get(v, key)?)
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => clip(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Object(_) => get(v, "name").or_else(|| get(v, "@value")).and_then(as_text),
        _ => None,
    }
}

fn address(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => clip(s),
        Value::Object(_) => {
            let town = [text(v, "postalCode"), text(v, "addressLocality")].into_iter().flatten().collect::<Vec<_>>().join(" ");
            let parts: Vec<String> = [text(v, "streetAddress"), (!town.is_empty()).then_some(town), text(v, "addressRegion"), text(v, "addressCountry")]
                .into_iter()
                .flatten()
                .collect();
            (!parts.is_empty()).then(|| parts.join(", ")).and_then(|s| clip(&s))
        }
        _ => None,
    }
}

fn place(v: Option<&Value>) -> Option<BookingPlace> {
    let v = v?;
    let p = match v {
        Value::String(s) => BookingPlace { name: clip(s), ..Default::default() },
        Value::Object(_) => BookingPlace {
            name: text(v, "name"),
            code: text(v, "iataCode").filter(|c| c.len() <= 4),
            address: get(v, "address").and_then(address),
        },
        _ => return None,
    };
    (!p.is_empty()).then_some(p)
}

/// A date or date and time as senders write them: RFC 3339, with a space
/// for the `T`, without seconds, with fractions, with an offset without a
/// colon (`+0100`) or none, or a date alone.
pub fn parse_when(s: &str) -> Option<When> {
    let s = s.trim();
    if s.len() < 10 || !s.is_char_boundary(10) {
        return None;
    }
    let date = NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").ok()?;
    if !YEARS.contains(&chrono::Datelike::year(&date)) {
        return None;
    }
    let rest = s[10..].trim_start_matches(['T', 't', ' ']);
    if rest.is_empty() {
        return Some(When { local: date.and_time(NaiveTime::MIN), offset: None, date_only: true });
    }
    // The clock, then an offset (Z, +01:00, +0100, -05).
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

fn when(v: &Value, keys: &[&str]) -> Option<When> {
    keys.iter().find_map(|k| match get(v, k)? {
        Value::String(s) => parse_when(s),
        // A microdata `<time>` nested as an item, or `{"@value": ...}`.
        other => get(other, "@value").and_then(Value::as_str).and_then(parse_when),
    })
}

fn status(v: &Value) -> BookingStatus {
    let s = text(v, "reservationStatus").unwrap_or_default().to_ascii_lowercase();
    if s.contains("cancel") {
        BookingStatus::Cancelled
    } else if s.contains("pending") || s.contains("hold") {
        BookingStatus::Pending
    } else {
        BookingStatus::Confirmed
    }
}

fn people(v: &Value) -> Vec<String> {
    let list: Vec<&Value> = match v.get("underName") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(other) => vec![other],
        None => Vec::new(),
    };
    let mut names: Vec<String> = Vec::new();
    for p in list {
        // A list of thousands (all the same name, say) is not read to its end.
        if names.len() >= MAX_PEOPLE {
            break;
        }
        let name = as_text(p).or_else(|| {
            let full = [text(p, "givenName"), text(p, "familyName")].into_iter().flatten().collect::<Vec<_>>().join(" ");
            clip(&full)
        });
        if let Some(n) = name.filter(|n| !names.contains(n)) {
            names.push(n);
        }
    }
    names
}

/// Flight number with the airline's code: `SK 1415` (also when the mail
/// writes `SK1415` or `1415` with the airline apart, or formats the number
/// as an amount, `1,415`, as some booking sites do).
fn flight_number(flight: &Value) -> Option<String> {
    let number: String = text(flight, "flightNumber")?.chars().filter(|c| !matches!(c, ' ' | ',' | '\u{a0}')).collect();
    let airline = get(flight, "airline");
    let code = airline.and_then(|a| text(a, "iataCode")).filter(|c| c.len() == 2);
    let digits_from = number.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    let (prefix, digits) = number.split_at(digits_from);
    let code = if prefix.len() == 2 { Some(prefix.to_uppercase()) } else { code.map(|c| c.to_uppercase()) };
    Some(match code {
        Some(c) if !digits.is_empty() => format!("{c} {digits}"),
        _ => number,
    })
}

fn seat(r: &Value) -> Option<String> {
    let ticket_seat = get(r, "reservedTicket").and_then(|t| get(t, "ticketedSeat"));
    let from_ticket = ticket_seat.and_then(|s| {
        let parts: Vec<String> = [text(s, "seatSection"), text(s, "seatRow"), text(s, "seatNumber")].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    });
    text(r, "airplaneSeat").or(from_ticket)
}

fn joined(parts: &[Option<String>]) -> Option<String> {
    let parts: Vec<&str> = parts.iter().flatten().map(String::as_str).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The booking a schema.org reservation describes, if it is one Rave reads
/// and says when it is.
pub fn booking(r: &Value) -> Option<Booking> {
    let kind = BookingKind::of(type_of(r)?)?;
    let what = get(r, "reservationFor").unwrap_or(&Value::Null);
    let provider = text(r, "provider").or_else(|| text(r, "broker"));
    let mut b = Booking {
        kind,
        status: status(r),
        name: None,
        number: None,
        from: None,
        to: None,
        place: None,
        start: String::new(),
        start_offset: None,
        end: None,
        end_offset: None,
        reference: text(r, "reservationNumber").or_else(|| text(r, "reservationId")),
        seat: seat(r),
        gate: None,
        party_size: get(r, "partySize").and_then(|p| p.as_u64().or_else(|| p.as_str().and_then(|s| s.trim().parse().ok()))).and_then(|n| u32::try_from(n).ok()).filter(|&n| (1..1000).contains(&n)),
        people: people(r),
        url: text(r, "url").or_else(|| get(r, "modifyReservationUrl").and_then(as_text)).and_then(|u| crate::calendar::safe_link(&u, false)),
    };
    let (start, end) = match kind {
        BookingKind::Flight => {
            b.name = get(what, "airline").and_then(as_text).or(provider);
            b.number = flight_number(what);
            b.from = place(get(what, "departureAirport"));
            b.to = place(get(what, "arrivalAirport"));
            b.gate = joined(&[text(what, "departureTerminal").map(|t| format!("T{}", t.trim_start_matches(['T', 't']))), text(what, "departureGate")]);
            (when(what, &["departureTime"]), when(what, &["arrivalTime"]))
        }
        BookingKind::Train => {
            b.name = text(what, "provider").or(provider).or_else(|| text(what, "trainName"));
            b.number = text(what, "trainNumber").or_else(|| text(what, "trainName"));
            b.from = place(get(what, "departureStation"));
            b.to = place(get(what, "arrivalStation"));
            b.gate = joined(&[text(what, "departurePlatform")]);
            (when(what, &["departureTime"]), when(what, &["arrivalTime"]))
        }
        BookingKind::Bus => {
            b.name = text(what, "provider").or(provider).or_else(|| text(what, "busName"));
            b.number = text(what, "busNumber").or_else(|| text(what, "busName"));
            b.from = place(get(what, "departureBusStop").or_else(|| get(what, "departureStation")));
            b.to = place(get(what, "arrivalBusStop").or_else(|| get(what, "arrivalStation")));
            (when(what, &["departureTime"]), when(what, &["arrivalTime"]))
        }
        BookingKind::Lodging => {
            b.name = text(what, "name");
            b.place = place(Some(what));
            (when(r, &["checkinTime", "checkinDate"]), when(r, &["checkoutTime", "checkoutDate"]))
        }
        BookingKind::Restaurant => {
            b.name = text(what, "name");
            b.place = place(Some(what));
            (when(r, &["startTime"]).or_else(|| when(what, &["startDate"])), when(r, &["endTime"]))
        }
        BookingKind::Event => {
            b.name = text(what, "name");
            b.place = place(get(what, "location"));
            (when(what, &["startDate"]).or_else(|| when(r, &["startTime"])), when(what, &["endDate"]).or_else(|| when(r, &["endTime"])))
        }
        BookingKind::RentalCar => {
            let company = get(what, "rentalCompany").and_then(as_text).or(provider);
            let car = text(what, "name").or_else(|| get(what, "brand").and_then(as_text));
            b.name = joined(&[company, car]);
            b.from = place(get(r, "pickupLocation"));
            b.to = place(get(r, "dropoffLocation"));
            (when(r, &["pickupTime"]), when(r, &["dropoffTime"]))
        }
    };
    let start = start?;
    b.start = start.wall();
    b.start_offset = start.offset.map(|o| o.local_minus_utc() / 60);
    if let Some(end) = end {
        // A stay with times keeps them; an end before the start is dropped
        // (an end without an offset after a start with one may be in a zone
        // up to 12 hours behind UTC: a westbound arrival by its own clock).
        let slack = if start.offset.is_some() && end.offset.is_none() { 12 * 3600 } else { 0 };
        let end_ok = end.epoch() + slack >= start.epoch() || end.date_only;
        if end_ok {
            // A date-only start with a timed end (a hotel's check-in day and
            // check-out time) is read as days.
            let end = if start.date_only { When { date_only: true, ..end } } else { end };
            b.end = Some(end.wall());
            b.end_offset = end.offset.map(|o| o.local_minus_utc() / 60);
        }
    }
    Some(b)
}

/// The bookings among `objects` (also reservations nested in an order or
/// a list), the same booking for several people taken once with all of them.
pub fn bookings(objects: &[Value]) -> Vec<Booking> {
    let mut found: Vec<Booking> = Vec::new();
    for o in objects {
        collect(o, 0, &mut found);
    }
    found
}

fn collect(v: &Value, depth: usize, found: &mut Vec<Booking>) {
    if depth > 6 || found.len() >= MAX_BOOKINGS {
        return;
    }
    match v {
        Value::Array(list) => list.iter().for_each(|x| collect(x, depth + 1, found)),
        Value::Object(map) => {
            if let Some(b) = booking(v) {
                let same = |o: &Booking| o.kind == b.kind && o.identity() == b.identity() && o.start == b.start;
                match found.iter_mut().find(|o| same(o)) {
                    Some(o) => {
                        for p in b.people {
                            if !o.people.contains(&p) && o.people.len() < MAX_PEOPLE {
                                o.people.push(p);
                            }
                        }
                    }
                    None => found.push(b),
                }
                return;
            }
            // An order or a trip holding reservations.
            for key in ["subReservation", "reservation", "itemListElement", "item", "acceptedOffer", "itemOffered", "@graph"] {
                if let Some(inner) = map.get(key) {
                    collect(inner, depth + 1, found);
                }
            }
        }
        _ => {}
    }
}
