//! Limits of the public side, in memory, on top of the per-address governor
//! the routes have (`routes::booking`):
//!
//! - **per client and page** ([`take`]): one address (an IPv6 address by its
//!   /64, a signed-in user by their data directory) cannot use up a page's
//!   budget for everyone else;
//! - **per page** (the same call): many addresses together cannot hammer one
//!   page's slot computation or its booking form. Only views and new
//!   bookings have a page-wide budget; the mailed links (confirm, manage,
//!   cancel, move) carry a token and are limited per client only, so a
//!   flood of bookings never locks a booker out of their own booking;
//! - **holds** ([`hold`]): what one client address has going at once, such
//!   as its bookings with the link waiting for their confirmation (per page)
//!   and the confirmation mails it made Rave send (in all).
//!
//! What must survive a restart (bookings an hour, unconfirmed ones per page,
//! address and domain) is counted in the owner's database instead
//! (`flow::book`).

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A kind of request, with its budgets a minute: per client, and per page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A page's slot list, or a share link's events.
    View,
    /// A share link's feed.
    Feed,
    /// A new booking.
    Book,
    /// A mailed link: confirm, manage, cancel or move.
    Link,
}

impl Kind {
    fn per_client(self) -> usize {
        match self {
            Kind::View | Kind::Feed => CLIENT_VIEWS_PER_MINUTE,
            Kind::Book | Kind::Link => CLIENT_WRITES_PER_MINUTE,
        }
    }

    fn per_page(self) -> Option<usize> {
        match self {
            Kind::View | Kind::Feed => Some(VIEWS_PER_MINUTE),
            Kind::Book => Some(BOOKINGS_PER_MINUTE),
            Kind::Link => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::View => "view",
            Kind::Feed => "feed",
            Kind::Book => "book",
            Kind::Link => "link",
        }
    }
}

/// Views (slot lists, a share link's events or feed) of one page a minute, all clients.
pub const VIEWS_PER_MINUTE: usize = 600;
/// ... and by one client.
pub const CLIENT_VIEWS_PER_MINUTE: usize = 60;
/// New bookings of one page a minute, all clients.
pub const BOOKINGS_PER_MINUTE: usize = 20;
/// Bookings, and requests of the mailed links, of one page a minute by one client.
pub const CLIENT_WRITES_PER_MINUTE: usize = 10;
/// Bookings with the link one client address has waiting for their
/// confirmation on one page (each counts for its hold).
pub const CLIENT_UNCONFIRMED_PER_PAGE: usize = 3;
/// Confirmation mails one client address makes Rave send an hour, all pages.
pub const CLIENT_CONFIRMATION_MAILS_PER_HOUR: usize = 10;

const WINDOW: Duration = Duration::from_secs(60);

/// The key a client is limited by: its IP address (IPv6 by its /64).
pub fn client_of_ip(ip: IpAddr) -> String {
    rave_core::client_ip::rate_limit_key(ip).to_string()
}

/// The key a signed-in user is limited by (not their address: people behind
/// one router are each limited on their own).
pub fn client_of_user(user_hash: &str) -> String {
    format!("u:{user_hash}")
}

#[derive(Default)]
struct Windows {
    seen: HashMap<String, VecDeque<Instant>>,
    /// The last sweep of a full map ([`due_sweep`]).
    swept: Option<Instant>,
}

/// Keys kept before the windows and holds are swept of those that ran out.
const SWEEP_ABOVE: usize = 50_000;

/// Whether a map of `len` keys is swept now: when it is past
/// [`SWEEP_ABOVE`] and was not swept in the last second (a map kept full by
/// a flood is not swept on every request).
fn due_sweep(len: usize, swept: &mut Option<Instant>, now: Instant) -> bool {
    if len <= SWEEP_ABOVE || swept.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
        return false;
    }
    *swept = Some(now);
    true
}

fn windows() -> &'static Mutex<Windows> {
    static W: OnceLock<Mutex<Windows>> = OnceLock::new();
    W.get_or_init(Mutex::default)
}

/// Count one request in the window `key`: false when `max` were made in the
/// last minute (the request is not counted then).
fn take_key(w: &mut Windows, key: String, max: usize, now: Instant) -> bool {
    let q = w.seen.entry(key).or_default();
    while q.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
        q.pop_front();
    }
    if q.len() >= max {
        return false;
    }
    q.push_back(now);
    true
}

/// Count one request of `kind` for `page` by `client`: false when the
/// client's budget on the page, or the page's own, is used up for this
/// minute. A client over its budget does not use up the page's.
pub fn take(page: &str, client: &str, kind: Kind) -> bool {
    let now = Instant::now();
    let mut w = windows().lock().unwrap_or_else(|e| e.into_inner());
    if due_sweep(w.seen.len(), &mut w.swept, now) {
        w.seen.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) < WINDOW));
    }
    if !take_key(&mut w, format!("{page}\n{client}\n{}", kind.name()), kind.per_client(), now) {
        return false;
    }
    match kind.per_page() {
        Some(max) => take_key(&mut w, format!("{page}\n\n{}", kind.name()), max, now),
        None => true,
    }
}

/// Something a client has going until a time ([`hold`]).
#[derive(Debug)]
pub struct Held {
    key: String,
    id: u64,
}

#[derive(Default)]
struct Holds {
    held: HashMap<String, Vec<(u64, Instant)>>,
    swept: Option<Instant>,
}

fn holds() -> &'static Mutex<Holds> {
    static H: OnceLock<Mutex<Holds>> = OnceLock::new();
    H.get_or_init(Mutex::default)
}

/// Note one more thing under `key` for `ttl`: `None` when `max` are going
/// already (nothing is noted then).
pub fn hold(key: &str, max: usize, ttl: Duration) -> Option<Held> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let now = Instant::now();
    let mut h = holds().lock().unwrap_or_else(|e| e.into_inner());
    if due_sweep(h.held.len(), &mut h.swept, now) {
        h.held.retain(|_, v| v.iter().any(|(_, until)| *until > now));
    }
    let v = h.held.entry(key.to_string()).or_default();
    v.retain(|(_, until)| *until > now);
    if v.len() >= max {
        return None;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    v.push((id, now + ttl));
    Some(Held { key: key.to_string(), id })
}

/// Take back a [`hold`] (what it was for did not happen).
pub fn release(held: Held) {
    let mut h = holds().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = h.held.get_mut(&held.key) {
        v.retain(|(id, _)| *id != held.id);
    }
}

/// Holds kept until a booking is confirmed ([`tie`]).
fn tied() -> &'static Mutex<HashMap<String, (Held, Instant)>> {
    static T: OnceLock<Mutex<HashMap<String, (Held, Instant)>>> = OnceLock::new();
    T.get_or_init(Mutex::default)
}

/// Keep `held` (taken for `ttl`) with the booking `id`, so that confirming
/// it gives the place back ([`release_tied`]) rather than at the end of
/// `ttl`.
pub fn tie(id: &str, held: Held, ttl: Duration) {
    let now = Instant::now();
    let mut t = tied().lock().unwrap_or_else(|e| e.into_inner());
    if t.len() > SWEEP_ABOVE {
        t.retain(|_, (_, until)| *until > now);
    }
    t.insert(id.to_string(), (held, now + ttl));
}

/// The booking `id` was confirmed: the hold tied to it goes.
pub fn release_tied(id: &str) {
    let held = tied().lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    if let Some((held, _)) = held {
        release(held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_client_cannot_use_up_a_page() {
        let page = "page-a-limits-test";
        for _ in 0..CLIENT_WRITES_PER_MINUTE {
            assert!(take(page, "192.0.2.1", Kind::Book));
        }
        assert!(!take(page, "192.0.2.1", Kind::Book), "the client's budget");
        // Others still book, and the first one's refused requests did not
        // count against the page.
        for _ in 0..(BOOKINGS_PER_MINUTE - CLIENT_WRITES_PER_MINUTE) / 2 {
            assert!(take(page, "192.0.2.2", Kind::Book));
            assert!(take(page, "192.0.2.3", Kind::Book));
        }
        assert!(!take(page, "192.0.2.4", Kind::Book), "the page's budget");
        // The mailed links have no page-wide budget: a flood of bookings
        // never locks a booker out of their own booking.
        assert!(take(page, "192.0.2.4", Kind::Link));
        assert!(take("page-b-limits-test", "192.0.2.1", Kind::Book));
    }

    #[test]
    fn holds_count_until_they_run_out_or_are_released() {
        let key = "hold-limits-test";
        let a = hold(key, 2, Duration::from_secs(60)).unwrap();
        let _b = hold(key, 2, Duration::from_secs(60)).unwrap();
        assert!(hold(key, 2, Duration::from_secs(60)).is_none());
        release(a);
        assert!(hold(key, 2, Duration::from_secs(60)).is_some());
        let short = "hold-limits-test-short";
        assert!(hold(short, 1, Duration::from_millis(1)).is_some());
        std::thread::sleep(Duration::from_millis(5));
        assert!(hold(short, 1, Duration::from_millis(1)).is_some(), "ran out");
    }

    #[test]
    fn a_confirmed_booking_gives_its_hold_back() {
        let key = "tied-limits-test";
        let ttl = Duration::from_secs(60);
        tie("booking-1", hold(key, 1, ttl).unwrap(), ttl);
        assert!(hold(key, 1, ttl).is_none(), "held while unconfirmed");
        release_tied("booking-other");
        assert!(hold(key, 1, ttl).is_none());
        release_tied("booking-1");
        let again = hold(key, 1, ttl);
        assert!(again.is_some(), "given back on confirming");
        release_tied("booking-1");
    }

    #[test]
    fn full_maps_are_swept_once_a_second() {
        let now = Instant::now();
        let mut swept = None;
        assert!(!due_sweep(SWEEP_ABOVE, &mut swept, now));
        assert!(due_sweep(SWEEP_ABOVE + 1, &mut swept, now));
        assert!(!due_sweep(SWEEP_ABOVE + 1, &mut swept, now + Duration::from_millis(500)));
        assert!(due_sweep(SWEEP_ABOVE + 1, &mut swept, now + Duration::from_secs(1)));
    }

    #[test]
    fn clients_by_address_and_by_user() {
        let v6a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let v6b: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
        assert_eq!(client_of_ip(v6a), client_of_ip(v6b), "one /64");
        assert_ne!(client_of_user("aa"), client_of_ip("192.0.2.1".parse().unwrap()));
    }
}
