//! One booking from what several sources say of the same one: a
//! confirmation's schema.org data, the boarding pass's barcode, a Wallet
//! pass and a rule may all describe the same flight. They are the same
//! when they are of one kind, on one day, with one number (flight, train)
//! and, when both have one, one reference; or, without a number, one
//! reference. The first found keeps its fields; what it lacks comes from
//! the others (a time for a barcode's date, a seat, a gate, people).

use crate::{Booking, MAX_BOOKINGS, MAX_PEOPLE, Place, fill};

fn norm(s: &Option<String>) -> Option<String> {
    s.as_deref().map(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()).filter(|s| !s.is_empty())
}

/// Whether `a` and `b` are the same booking.
pub fn same(a: &Booking, b: &Booking) -> bool {
    if a.kind != b.kind || a.day() != b.day() {
        return false;
    }
    let (ra, rb) = (norm(&a.reference), norm(&b.reference));
    let refs_agree = match (&ra, &rb) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    };
    match (norm(&a.number), norm(&b.number)) {
        (Some(x), Some(y)) => x == y && refs_agree,
        // No number on one side: the reference decides, unless both give a
        // time and the times differ (the two ways of a return trip on one
        // day, under one reference, are two bookings), or both give the
        // places' codes and they differ (connecting flights on one day,
        // under one reference).
        _ => {
            ra.is_some()
                && ra == rb
                && !(a.start.len() > 10 && b.start.len() > 10 && a.start != b.start)
                && codes_agree(&a.from, &b.from)
                && codes_agree(&a.to, &b.to)
        }
    }
}

/// Whether two places' codes (ARN) are the same, or one has none.
fn codes_agree(a: &Option<Place>, b: &Option<Place>) -> bool {
    match (a.as_ref().and_then(|p| p.code.as_deref()), b.as_ref().and_then(|p| p.code.as_deref())) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        _ => true,
    }
}

/// `b`'s fields into `a` where `a` has none; `b`'s time when `a` has a date only.
pub fn combine(a: &mut Booking, b: &Booking) {
    if a.start.len() == 10 && b.start.len() > 10 {
        a.start.clone_from(&b.start);
        a.start_offset = b.start_offset;
        if a.end.is_none() {
            a.end.clone_from(&b.end);
            a.end_offset = b.end_offset;
        }
    }
    if a.end.is_none() && b.end.is_some() && a.start == b.start {
        a.end.clone_from(&b.end);
        a.end_offset = b.end_offset;
    }
    fill(&mut a.name, &b.name);
    fill(&mut a.number, &b.number);
    for (mine, theirs) in [(&mut a.from, &b.from), (&mut a.to, &b.to), (&mut a.place, &b.place)] {
        match (mine.as_mut(), theirs) {
            (Some(m), Some(t)) => m.fill(t),
            (None, Some(t)) => *mine = Some(t.clone()),
            _ => {}
        }
    }
    fill(&mut a.reference, &b.reference);
    fill(&mut a.seat, &b.seat);
    fill(&mut a.gate, &b.gate);
    fill(&mut a.party_size, &b.party_size);
    fill(&mut a.url, &b.url);
    for p in &b.people {
        if a.people.len() < MAX_PEOPLE && !a.people.iter().any(|q| q.eq_ignore_ascii_case(p)) {
            a.people.push(p.clone());
        }
    }
}

/// Adds `more` to `list`: each into the booking it is the same as, else as
/// a new one (up to [`MAX_BOOKINGS`]).
pub fn add_all(list: &mut Vec<Booking>, more: Vec<Booking>) {
    for b in more {
        if let Some(a) = list.iter_mut().find(|a| same(a, &b)) {
            combine(a, &b);
        } else if list.len() < MAX_BOOKINGS {
            list.push(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn flight(start: &str, number: &str, reference: Option<&str>) -> Booking {
        let mut b = Booking::new(Kind::Flight, start.into());
        b.number = Some(number.into());
        b.reference = reference.map(String::from);
        b
    }

    #[test]
    fn a_confirmation_and_its_boarding_pass_are_one_booking() {
        let mut confirmation = flight("2027-02-14T07:05", "XY 123", Some("ABC123"));
        confirmation.start_offset = Some(60);
        confirmation.from = Some(Place { name: Some("Example North".into()), code: Some("ARN".into()), address: None });
        confirmation.people = vec!["Alice Example".into()];
        let mut pass = flight("2027-02-14", "XY123", Some("abc123"));
        pass.seat = Some("12A".into());
        pass.from = Some(Place::code("ARN"));
        pass.people = vec!["ALICE EXAMPLE".into(), "Bob Example".into()];
        let mut list = vec![confirmation];
        add_all(&mut list, vec![pass.clone()]);
        assert_eq!(list.len(), 1);
        let b = &list[0];
        assert_eq!((b.start.as_str(), b.start_offset, b.seat.as_deref()), ("2027-02-14T07:05", Some(60), Some("12A")));
        assert_eq!(b.people, ["Alice Example", "Bob Example"]);
        // The barcode first, the confirmation after: its time is taken.
        let mut list = vec![pass];
        add_all(&mut list, vec![flight("2027-02-14T07:05", "XY 123", None)]);
        assert_eq!(list[0].start, "2027-02-14T07:05");
    }

    #[test]
    fn different_bookings_stay_apart() {
        let mut list = vec![flight("2027-02-14", "XY 123", Some("ABC123"))];
        add_all(
            &mut list,
            vec![
                flight("2027-02-15", "XY 123", Some("ABC123")),
                flight("2027-02-14", "XY 124", Some("ABC123")),
                flight("2027-02-14", "XY 123", Some("ZZZ999")),
                Booking { kind: Kind::Train, ..flight("2027-02-14", "XY 123", Some("ABC123")) },
            ],
        );
        assert_eq!(list.len(), 5);
        // Without numbers, the reference decides.
        let event = |r: Option<&str>| Booking { reference: r.map(String::from), ..Booking::new(Kind::Event, "2027-06-10T19:30".into()) };
        assert!(same(&event(Some("T1")), &event(Some("t1"))));
        assert!(!same(&event(None), &event(None)));
        assert!(!same(&event(Some("T1")), &event(Some("T2"))));
        // One reference, no numbers, the same day: other times are other
        // bookings (both ways of a bus ticket); a date alone still takes the time.
        let bus = |start: &str| Booking { reference: Some("T1".into()), ..Booking::new(Kind::Bus, start.into()) };
        assert!(!same(&bus("2027-06-10T09:30"), &bus("2027-06-10T22:40")));
        assert!(same(&bus("2027-06-10T09:30"), &bus("2027-06-10T09:30")));
        assert!(same(&bus("2027-06-10"), &bus("2027-06-10T22:40")));
    }

    #[test]
    fn connecting_legs_under_one_reference_stay_apart() {
        // A rule's leg without a number (a date only) and the next leg's, the
        // same reference and day: other airports, other flights.
        let leg = |start: &str, from: &str, to: &str| Booking {
            reference: Some("ABC123".into()),
            from: Some(Place::code(from)),
            to: Some(Place::code(to)),
            ..Booking::new(Kind::Flight, start.into())
        };
        let mut list = vec![leg("2027-02-14", "ARN", "CPH")];
        add_all(&mut list, vec![leg("2027-02-14T10:40", "CPH", "LHR")]);
        assert_eq!(list.len(), 2, "{list:#?}");
        assert_eq!(list[0].start, "2027-02-14", "the first leg did not take the second's time");
        // The same leg again (or without its codes) is still one booking.
        add_all(&mut list, vec![leg("2027-02-14T07:05", "arn", "CPH"), Booking { from: None, to: None, ..leg("2027-02-14T10:40", "", "") }]);
        assert_eq!(list.len(), 2, "{list:#?}");
        assert_eq!(list[0].start, "2027-02-14T07:05");
    }
}
