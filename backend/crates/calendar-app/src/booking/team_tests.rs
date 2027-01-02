//! `booking::team` on its own: how free times merge for a collective and a
//! round-robin page, which host round robin picks, the invitations and
//! their consent (V030), and the hosts a booking went to (V182). The route
//! tests (`routes::tests::booking`) go through the router with two users.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rusqlite::Connection;

use super::*;
use crate::booking::slots::Ask;
use crate::booking::{Mode, Rules, Span};

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// Mondays 09:00–13:00 UTC, hourly slots of an hour.
fn rules() -> Rules {
    Rules {
        weekly: vec![Span { day: 0, start: "09:00".into(), end: "13:00".into() }],
        durations: vec![60],
        step: 60,
        min_notice: 0,
        horizon_days: 366,
        ..Rules::defaults(Mode::Free, "UTC")
    }
}

fn ask(r: &Rules) -> Ask<'_> {
    Ask { rules: r, mode: Mode::Free, duration: 60, from: utc("2027-03-01T00:00:00Z"), to: utc("2027-03-02T00:00:00Z"), now: utc("2027-01-01T00:00:00Z"), busy: &[], taken: &[] }
}

fn host(name: &str, busy: &[(&str, &str)]) -> HostBusy {
    HostBusy {
        host: Host { hash: name.into(), login: format!("{name}@example.com"), calendar_id: 1 },
        busy: busy.iter().map(|(a, b)| (utc(a), utc(b))).collect(),
    }
}

fn hours(slots: &[Slot]) -> Vec<String> {
    slots.iter().map(|s| s.start.format("%H").to_string()).collect()
}

#[test]
fn a_collective_page_offers_only_times_when_everyone_is_free() {
    let r = rules();
    let hosts = [host("alice", &[("2027-03-01T09:00:00Z", "2027-03-01T10:00:00Z")]), host("bob", &[("2027-03-01T10:30:00Z", "2027-03-01T11:00:00Z")])];
    assert_eq!(hours(&offered(Team::Collective, &ask(&r), &hosts)), ["11", "12"]);
    let (slot, who) = choose(Team::Collective, &ask(&r), &hosts, utc("2027-03-01T11:00:00Z"), &HashMap::new(), None).unwrap();
    assert_eq!(slot.start, utc("2027-03-01T11:00:00Z"));
    assert_eq!(who.iter().map(|h| h.hash.as_str()).collect::<Vec<_>>(), ["alice", "bob"], "every host is in the booking");
    assert!(choose(Team::Collective, &ask(&r), &hosts, utc("2027-03-01T10:00:00Z"), &HashMap::new(), None).is_none(), "bob is busy");
}

#[test]
fn a_round_robin_page_offers_times_when_anyone_is_free() {
    let r = rules();
    let hosts = [host("alice", &[("2027-03-01T09:00:00Z", "2027-03-01T10:00:00Z")]), host("bob", &[("2027-03-01T09:00:00Z", "2027-03-01T11:00:00Z")])];
    assert_eq!(hours(&offered(Team::RoundRobin, &ask(&r), &hosts)), ["10", "11", "12"], "09 nobody, 10 alice, 11 and 12 both");
    let pick = |at: &str, counts: &HashMap<String, (i64, i64)>, prefer: Option<&str>| {
        choose(Team::RoundRobin, &ask(&r), &hosts, utc(at), counts, prefer).map(|(_, h)| h.into_iter().map(|h| h.hash).collect::<Vec<_>>())
    };
    // Only the one who is free.
    assert_eq!(pick("2027-03-01T10:00:00Z", &HashMap::new(), Some("bob")), Some(vec!["alice".to_string()]));
    assert_eq!(pick("2027-03-01T09:00:00Z", &HashMap::new(), None), None);
    // The fewest bookings first; then the oldest last booking; then by login.
    let counts = HashMap::from([("alice".to_string(), (2, 50)), ("bob".to_string(), (1, 90))]);
    assert_eq!(pick("2027-03-01T11:00:00Z", &counts, None), Some(vec!["bob".to_string()]));
    let counts = HashMap::from([("alice".to_string(), (1, 90)), ("bob".to_string(), (1, 50))]);
    assert_eq!(pick("2027-03-01T11:00:00Z", &counts, None), Some(vec!["bob".to_string()]));
    assert_eq!(pick("2027-03-01T11:00:00Z", &HashMap::new(), None), Some(vec!["alice".to_string()]), "nobody has bookings: by login");
    // A new host (no bookings yet) comes before one who has some.
    let counts = HashMap::from([("alice".to_string(), (1, 10))]);
    assert_eq!(pick("2027-03-01T11:00:00Z", &counts, None), Some(vec!["bob".to_string()]));
    // A moved booking keeps its host while they are free.
    let counts = HashMap::from([("alice".to_string(), (5, 10))]);
    assert_eq!(pick("2027-03-01T11:00:00Z", &counts, Some("alice")), Some(vec!["alice".to_string()]));
}

fn server() -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    crate::db::server::register_functions(&c).unwrap();
    crate::db::server::run_migrations_for_tests(&mut c);
    c
}

fn member(slug: &str, owner: &str, who: &str) -> Member {
    Member {
        page_slug: slug.into(),
        owner_hash: owner.into(),
        owner_login: format!("{owner}@example.com"),
        page_title: "Interview".into(),
        member_hash: who.into(),
        member_login: format!("{who}@example.com"),
        status: "invited".into(),
        calendar_id: None,
        busy_all: true,
        invited_at: 1,
        accepted_at: None,
    }
}

#[test]
fn a_host_counts_only_once_they_accept_and_until_they_leave() {
    let c = server();
    assert!(matches!(invite(&c, &member("page1", "alice", "bob")).unwrap(), Invited::New(_)));
    assert!(matches!(invite(&c, &member("page1", "alice", "bob")).unwrap(), Invited::Exists(_)));
    let m = &members_of_page(&c, "page1", "alice").unwrap()[0];
    assert!(!m.accepted(), "invited is not a host");
    // Only the invited user accepts their own row; nobody accepts for them.
    assert_eq!(accept(&c, "page1", "carol", 3, true, 5).unwrap(), None);
    assert_eq!(accept(&c, "page2", "bob", 3, true, 5).unwrap(), None);
    let m = accept(&c, "page1", "bob", 3, false, 5).unwrap().unwrap();
    assert!(m.accepted() && !m.busy_all && m.calendar_id == Some(3) && m.accepted_at == Some(5));
    // Another owner does not see or take the row through their own page.
    assert!(members_of_page(&c, "page1", "carol").unwrap().is_empty());
    assert!(!remove(&c, "page1", "carol", "bob@example.com").unwrap());
    // Changing the calendar keeps when they accepted.
    assert_eq!(accept(&c, "page1", "bob", 4, true, 9).unwrap().unwrap().accepted_at, Some(5));
    assert_eq!(teams_of_member(&c, "bob").unwrap().len(), 1);
    retitle(&c, "page1", "alice", "Panel").unwrap();
    assert_eq!(teams_of_member(&c, "bob").unwrap()[0].page_title, "Panel");
    // Leaving ends it; so does the owner removing them, by any spelling.
    assert!(leave(&c, "page1", "bob").unwrap());
    assert!(members_of_page(&c, "page1", "alice").unwrap().is_empty());
    invite(&c, &member("page1", "alice", "bob")).unwrap();
    assert!(remove(&c, "page1", "alice", " Bob@Example.com ").unwrap());
    assert!(teams_of_member(&c, "bob").unwrap().is_empty());
}

#[test]
fn teams_are_limited_and_follow_their_users() {
    let c = server();
    for i in 0..MAX_HOSTS {
        assert!(matches!(invite(&c, &member("page1", "alice", &format!("u{i}"))).unwrap(), Invited::New(_)));
    }
    assert!(matches!(invite(&c, &member("page1", "alice", "bob")).unwrap(), Invited::TooMany));
    for i in 0..MAX_TEAMS_PER_MEMBER {
        invite(&c, &member(&format!("p{i}"), "carol", "dave")).unwrap();
    }
    assert!(matches!(invite(&c, &member("other", "carol", "dave")).unwrap(), Invited::MemberLimit));
    // LOGIN_CASE moves the rows; deleting a user takes their pages' teams and their places.
    store::move_user(&c, "dave", "dave2").unwrap();
    assert_eq!(teams_of_member(&c, "dave2").unwrap().len() as i64, MAX_TEAMS_PER_MEMBER);
    store::forget_user(&c, "dave2").unwrap();
    assert!(teams_of_member(&c, "dave2").unwrap().is_empty());
    store::forget_user(&c, "alice").unwrap();
    assert!(members_of_page(&c, "page1", "alice").unwrap().is_empty());
    remove_page(&c, "p0", "carol").unwrap();
}

/// A page of the owner's default calendar and a booking on it.
fn owner_db() -> (Connection, store::Page) {
    let c = crate::db::pool::open_test_db();
    let f = store::PageFields {
        calendar_id: 1,
        mode: Mode::Free,
        title: "Interview".into(),
        description: String::new(),
        enabled: true,
        audience: crate::booking::Audience::Server,
        allowed: Vec::new(),
        rules: Rules { team: Team::RoundRobin, ..rules() },
    };
    let page = store::insert_page(&c, &crate::booking::token(16), &f, 1).unwrap();
    (c, page)
}

fn book(c: &Connection, page: i64, id: &str, start: &str, created: i64) {
    let b = store::NewBooking {
        id,
        page_id: page,
        start: utc(start),
        end: utc(start) + chrono::Duration::hours(1),
        status: "confirmed",
        name: "Dana",
        email: "dana@example.com",
        booker: None,
        time_zone: None,
        note: "",
        secret_hash: "x",
        verify_hash: None,
        hold_until: None,
        answers: &[],
        guests: &[],
        consent: None,
        language: None,
    };
    store::insert_booking(c, &b, created).unwrap();
}

fn h(name: &str) -> Host {
    Host { hash: name.into(), login: format!("{name}@example.com"), calendar_id: 1 }
}

#[test]
fn bookings_hold_their_hosts_and_count_for_round_robin() {
    let (c, page) = owner_db();
    let id1 = crate::booking::new_booking_id();
    let id2 = crate::booking::new_booking_id();
    let id3 = crate::booking::new_booking_id();
    book(&c, page.id, &id1, "2027-03-01T09:00:00Z", 10);
    book(&c, page.id, &id2, "2027-03-01T10:00:00Z", 20);
    book(&c, page.id, &id3, "2027-03-01T11:00:00Z", 30);
    set_hosts(&c, &id1, &[h("alice")], 10).unwrap();
    set_hosts(&c, &id2, &[h("bob")], 20).unwrap();
    // id3: made before the page had a team (no rows): the owner's.
    let held = held_by_host(&c, page.id, utc("2027-03-01T00:00:00Z").timestamp(), utc("2027-03-02T00:00:00Z").timestamp(), 0).unwrap();
    let mut who: Vec<Option<String>> = held.into_iter().map(|(h, _)| h).collect();
    who.sort();
    assert_eq!(who, [None, Some("alice".to_string()), Some("bob".to_string())]);
    let n = counts(&c, page.id, 0, 0).unwrap();
    assert_eq!((n["alice"], n["bob"]), ((1, 10), (1, 20)));
    // Another host: the old row goes (its copy to remove), the new one has no copy yet.
    set_copy(&c, &id2, "bob", Some("ev-b")).unwrap();
    let removed = set_hosts(&c, &id2, &[h("carol")], 40).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!((removed[0].host_hash.as_str(), removed[0].event_id.as_deref()), ("bob", Some("ev-b")));
    assert_eq!(hosts_of(&c, &id2).unwrap().iter().map(|r| (r.host_hash.as_str(), r.event_id.is_none())).collect::<Vec<_>>(), [("carol", true)]);
    // A cancelled booking counts for nobody.
    store::set_status(&c, &id1, "cancelled", Some("booker"), 50).unwrap();
    assert!(!counts(&c, page.id, 0, 0).unwrap().contains_key("alice"));
    // Bookings before the window do not count.
    assert!(counts(&c, page.id, utc("2027-03-01T10:30:00Z").timestamp(), 0).unwrap().is_empty());
}

#[test]
fn the_owners_busy_times_leave_the_pages_bookings_to_their_hosts() {
    let (c, page) = owner_db();
    let visit = Visit { owner_hash: "alice".into(), owner_login: "alice@example.com".into(), page: page.clone() };
    let id = crate::booking::new_booking_id();
    book(&c, page.id, &id, "2027-03-01T09:00:00Z", 10);
    set_hosts(&c, &id, &[h("bob")], 10).unwrap();
    let bob = host("bob", &[]);
    let all = with_owner(&c, &visit, &[bob], utc("2027-03-01T00:00:00Z"), utc("2027-03-02T00:00:00Z"), 0).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].host.hash, "alice");
    assert!(all[0].busy.is_empty(), "the booking went to bob, not the owner");
    assert_eq!(all[1].busy, [(utc("2027-03-01T09:00:00Z"), utc("2027-03-01T10:00:00Z"))]);
    let r = page.rules.clone();
    assert_eq!(hours(&offered(Team::RoundRobin, &ask(&r), &all)), ["09", "10", "11", "12"], "alice is free at 09");
    assert_eq!(hours(&offered(Team::Collective, &ask(&r), &all)), ["10", "11", "12"]);
    // A host who left is not among those read: their bookings block nobody.
    let alone = with_owner(&c, &visit, &[], utc("2027-03-01T00:00:00Z"), utc("2027-03-02T00:00:00Z"), 0).unwrap();
    assert_eq!(hours(&offered(Team::Collective, &ask(&r), &alone)), ["09", "10", "11", "12"]);
}
