//! Booking pages and calendar share links (#263).
//!
//! A **booking page** belongs to one of the user's own calendars and lets
//! others book time in it:
//!
//! - **Free times** (`free`, a person's calendar): the weekly hours, the
//!   durations offered, buffers before and after, minimum notice and how far
//!   ahead; the owner's busy times in the calendars they choose (their own,
//!   Google, CalDAV, Microsoft and subscribed ones) block slots
//!   ([`busy`]). One booking per time.
//! - **Fixed slots** (`slots`, a resource such as the sauna or the laundry
//!   room): a grid of slots per weekday, each taken by up to `capacity`
//!   bookings; limits per booker (per week, per month, open bookings) and
//!   optional approval by the owner.
//!
//! The form asks for a name, an address and a message, and what the owner
//! adds ([`questions`], #330): questions of the page's own (one of them may
//! be the page's service, with a length per option), guests invited with
//! the booker, and a policy to accept.
//!
//! Who books ([`Audience`]): anyone with the link (name and address, then a
//! confirmation link by mail before the booking counts, so nobody fills a
//! calendar with addresses that are not theirs; or, on a page that books at
//! once (`Rules::book_at_once`), no mail step), users signed in to
//! this server (no mail step), both, or only listed users.
//!
//! **Where things live**: the page, its bookings and the share links are in
//! the owner's database (V168), next to the events a booking becomes, so a
//! booking is checked and written in one write transaction with the
//! calendar it fills ([`flow::book`]: two people taking the last place of a
//! slot at once, one gets it). The server database only maps a page's slug
//! or a link's token to its owner (`booking_links`) and a signed-in booker's
//! bookings to their owners (`booking_index`, server V028).
//!
//! **Security**: the public routes have no session; their addresses are
//! random (16 bytes for a page, 24 for a link) and every unusable one
//! answers the same 404. They are limited per client address
//! (`routes::booking`) and per page ([`limits`]); a page's bookings are
//! limited per hour and its unconfirmed ones in all, per address too. POSTs
//! carry the CSRF header. A visitor never sees the owner's events, only
//! free slots; a share link shows what its level allows ([`links`]).
//! Times are instants (UTC) in the API; the page's zone says what its hours
//! mean, the booker's own zone is shown to them. Off in the demo, and the
//! public side is off with `CALENDAR_PUBLIC_PAGES=false`.
//!
//! **Mail** goes out from the calendar's organizer identity through the
//! outbox, as invitations do (`calendar::scheduling::deliver`): the booking
//! as an iTIP invitation, cancellations and moves as its CANCEL and updated
//! REQUEST. While Rave keeps no mail login of the owner (they have not used
//! Rave lately), these wait for their next sign-in.

pub mod busy;
pub mod flow;
pub mod limits;
pub mod links;
pub mod mail;
pub mod questions;
pub mod slots;
pub mod store;
pub mod sweep;
pub mod team;

#[cfg(test)]
mod slots_tests;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::NaiveTime;
use chrono_tz::Tz;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Pages one user may have.
pub const MAX_PAGES: i64 = 50;
/// Share links per calendar.
pub const MAX_LINKS_PER_CALENDAR: i64 = 10;
/// How long an unconfirmed booking holds its slot (seconds) when its
/// confirmation mail can go at once.
pub const HOLD_SECS: i64 = 30 * 60;
/// ... and when it waits for the owner's next sign-in (no kept login). Kept
/// short, so held places cannot keep a page full; a confirmation that comes
/// later still books the time if it is free then (`flow::verify`).
pub const HOLD_WAITING_SECS: i64 = 2 * 3600;
/// Unconfirmed bookings a page holds at once, per address (`+tags` and dots
/// not counted, [`address_key`]) and per site of the address
/// ([`domain_key`]: big free-mail providers not counted).
pub const MAX_UNVERIFIED_PER_PAGE: usize = 20;
pub const MAX_UNVERIFIED_PER_EMAIL: usize = 2;
pub const MAX_UNVERIFIED_PER_DOMAIN: usize = 5;
/// Bookings made on one page in an hour that counted (confirmed, pending,
/// or since cancelled or declined; not those never confirmed).
pub const MAX_BOOKINGS_PER_HOUR: i64 = 60;
/// Guests (#330) of the bookings made on one page in an hour, those waiting
/// for their booker's confirmation included: with the per-client mail budget
/// this keeps a page from being used to invite many strangers.
pub const MAX_GUESTS_PER_HOUR: i64 = 60;
/// The longest a page looks ahead, and a request's longest span (days).
pub const MAX_HORIZON_DAYS: u32 = 366;
pub const MAX_RANGE_DAYS: i64 = 62;

/// An address as the per-address limits count it: lower case, without a
/// `+tag` and without dots in the part before the `@` (`a.lice+x@` is
/// `alice@`), `googlemail.com` as `gmail.com`. One mailbox has many
/// spellings; counting them as one only ever counts more.
pub fn address_key(email: &str) -> (String, String) {
    let email = email.trim().to_lowercase();
    let (local, domain) = email.rsplit_once('@').unwrap_or((email.as_str(), ""));
    let local = local.split('+').next().unwrap_or(local).replace('.', "");
    let domain = domain.trim_end_matches('.');
    let domain = if domain == "googlemail.com" { "gmail.com" } else { domain };
    (format!("{local}@{domain}"), domain.to_string())
}

/// Error codes of the booking routes (the app translates them).
pub mod codes {
    /// Unknown, disabled, or its owner unavailable: the one 404.
    pub const NOT_FOUND: &str = "BOOKING_NOT_FOUND";
    /// The time is no longer free (taken, or outside the page's times).
    pub const SLOT_TAKEN: &str = "BOOKING_SLOT_TAKEN";
    /// A per-booker limit (per week, per month, open bookings).
    pub const LIMIT: &str = "BOOKING_LIMIT";
    /// Too many bookings or unconfirmed ones on the page or for the address.
    pub const BUSY: &str = "BOOKING_BUSY";
    /// The page needs a signed-in user of this server (or a listed one).
    pub const SIGN_IN: &str = "BOOKING_SIGN_IN";
    pub const NOT_ALLOWED: &str = "BOOKING_NOT_ALLOWED";
    /// Wrong or expired confirmation or manage token.
    pub const BAD_TOKEN: &str = "BOOKING_BAD_TOKEN";
    /// The page's settings do not validate (detail: which).
    pub const INVALID: &str = "BOOKING_INVALID";
    /// Too many pages or links.
    pub const TOO_MANY: &str = "BOOKING_TOO_MANY";
    /// The booking can no longer be changed (cancelled, past).
    pub const CLOSED: &str = "BOOKING_CLOSED";
    /// Accounts on another mail server cannot have booking pages.
    pub const CUSTOM_SERVER: &str = "BOOKING_CUSTOM_SERVER";
    /// Public pages are off on this server (`CALENDAR_PUBLIC_PAGES`).
    pub const PUBLIC_OFF: &str = "BOOKING_PUBLIC_OFF";
    /// No user of this server to invite as a host by that login (or one
    /// that cannot host: answered alike, so no one learns who is here).
    pub const HOST_NOT_FOUND: &str = "BOOKING_HOST_NOT_FOUND";
    /// Too many logins that could not be invited in a short while.
    pub const HOST_LOOKUP_LIMIT: &str = "BOOKING_HOST_LOOKUP_LIMIT";
}

/// The two kinds of page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Free,
    Slots,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Free => "free",
            Mode::Slots => "slots",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "free" => Some(Mode::Free),
            "slots" => Some(Mode::Slots),
            _ => None,
        }
    }
}

/// Who may book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// Anyone with the link (confirming their address by mail).
    Public,
    /// Signed-in users of this server.
    Server,
    Both,
    /// Only the listed users of this server, signed in.
    Listed,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Audience::Public => "public",
            Audience::Server => "server",
            Audience::Both => "both",
            Audience::Listed => "listed",
        }
    }

    pub fn parse(s: &str) -> Option<Audience> {
        match s {
            "public" => Some(Audience::Public),
            "server" => Some(Audience::Server),
            "both" => Some(Audience::Both),
            "listed" => Some(Audience::Listed),
            _ => None,
        }
    }

    /// Someone with the link may book without signing in.
    pub fn anonymous(self) -> bool {
        matches!(self, Audience::Public | Audience::Both)
    }

    /// Whether the signed-in `login` may book.
    pub fn admits(self, login: &str, allowed: &[String]) -> bool {
        match self {
            Audience::Public => false,
            Audience::Server | Audience::Both => true,
            Audience::Listed => allowed.iter().any(|a| a.eq_ignore_ascii_case(login.trim())),
        }
    }
}

/// Who hosts a free-times page (#331, [`team`]): the owner alone, or the
/// owner and the users of this server who accepted the owner's invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Team {
    /// The owner alone.
    #[default]
    None,
    /// Everyone: a time is offered when every host is free, and the
    /// booking is in every host's calendar (an interview panel).
    Collective,
    /// One at a time: a time is offered when any host is free, and the
    /// booking goes to one of those, the one with the fewest bookings.
    RoundRobin,
}

/// One stretch of a weekday: opening hours (free times) or one slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// 0 = Monday … 6 = Sunday.
    pub day: u8,
    /// `HH:MM`, on the page's clock.
    pub start: String,
    /// `HH:MM`; `24:00` is the end of the day.
    pub end: String,
}

impl Span {
    /// Minutes from midnight of the start and end.
    pub fn minutes(&self) -> Option<(u32, u32)> {
        Some((hhmm(&self.start)?, hhmm(&self.end)?))
    }
}

/// `HH:MM` as minutes from midnight (`24:00` = 1440).
pub fn hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if m >= 60 || h > 24 || (h == 24 && m != 0) {
        return None;
    }
    Some(h * 60 + m)
}

/// Minutes from midnight as a time of day (1440 is not one).
pub fn time_of(minutes: u32) -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(minutes / 60, minutes % 60, 0)
}

fn default_durations() -> Vec<u32> {
    vec![30]
}
fn default_step() -> u32 {
    30
}
fn default_horizon() -> u32 {
    60
}
fn default_capacity() -> u32 {
    1
}
fn default_notice() -> u32 {
    60
}

/// A page's rules (`booking_pages.rules`, JSON). Fields a mode does not use
/// are kept but ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// IANA zone the weekly times are on (the owner's).
    pub time_zone: String,
    /// Opening hours (free times) or the slots (fixed slots).
    #[serde(default)]
    pub weekly: Vec<Span>,
    /// Free times: the lengths offered (minutes).
    #[serde(default = "default_durations")]
    pub durations: Vec<u32>,
    /// Free times: how often a slot may start (minutes).
    #[serde(default = "default_step")]
    pub step: u32,
    /// Free times: kept free before and after each booking and busy time (minutes).
    #[serde(default)]
    pub buffer_before: u32,
    #[serde(default)]
    pub buffer_after: u32,
    /// The earliest a slot may start, from now (minutes).
    #[serde(default = "default_notice")]
    pub min_notice: u32,
    /// How far ahead slots are offered (days).
    #[serde(default = "default_horizon")]
    pub horizon_days: u32,
    /// Calendars whose busy times block slots, as the calendar's quick list
    /// names them (`rave:<id>`, `cal:<id>`, `google:<account>:<calendar>`).
    /// Free times: the page's own calendar always counts.
    #[serde(default)]
    pub busy_calendars: Vec<String>,
    /// Fixed slots: bookings one slot takes.
    #[serde(default = "default_capacity")]
    pub capacity: u32,
    /// Per booker: bookings starting in one week (Monday to Sunday), one
    /// calendar month, and open ones (not yet over). `None`: no limit.
    #[serde(default)]
    pub max_per_week: Option<u32>,
    #[serde(default)]
    pub max_per_month: Option<u32>,
    #[serde(default)]
    pub max_open: Option<u32>,
    /// The owner approves each booking before it counts as confirmed.
    #[serde(default)]
    pub approval: bool,
    /// Someone with the link books at once, without confirming their
    /// address by mail first: the owner's choice, as other booking
    /// services book at once. Anyone can then book in another's name, and
    /// the invitation goes to that address; the limits count such bookings
    /// as they count unconfirmed ones (`flow::book`). Off: confirm by mail,
    /// as pages saved before this was a choice do.
    #[serde(default)]
    pub book_at_once: bool,
    /// Free times: who hosts the page ([`Team`]).
    #[serde(default)]
    pub team: Team,
    /// The page's own questions (#330, [`questions`]), in their order.
    #[serde(default)]
    pub questions: Vec<questions::Question>,
    /// Guests a booker may add (0: none).
    #[serde(default)]
    pub max_guests: u32,
    /// A policy the booker must accept to book.
    #[serde(default)]
    pub consent: Option<questions::Consent>,
}

impl Rules {
    /// Rules a new page starts from, on `zone`: weekdays 09–17 (free
    /// times) or three slots a day (fixed slots).
    pub fn defaults(mode: Mode, zone: &str) -> Rules {
        let weekly = match mode {
            Mode::Free => (0..5).map(|day| Span { day, start: "09:00".into(), end: "17:00".into() }).collect(),
            Mode::Slots => (0..7)
                .flat_map(|day| [("07:00", "10:00"), ("10:00", "13:00"), ("13:00", "16:00")].map(|(s, e)| Span { day, start: s.into(), end: e.into() }))
                .collect(),
        };
        Rules {
            time_zone: zone.to_string(),
            weekly,
            durations: default_durations(),
            step: default_step(),
            buffer_before: 0,
            buffer_after: 0,
            min_notice: default_notice(),
            horizon_days: default_horizon(),
            busy_calendars: Vec::new(),
            capacity: default_capacity(),
            max_per_week: None,
            max_per_month: None,
            max_open: None,
            approval: false,
            book_at_once: false,
            team: Team::None,
            questions: Vec::new(),
            max_guests: 0,
            consent: None,
        }
    }

    /// The lengths a free-times page offers (minutes): its service's, when
    /// one of its questions is the service, else its own.
    pub fn offered(&self) -> Vec<u32> {
        match questions::service(&self.questions) {
            Some(q) => questions::service_lengths(q),
            None => self.durations.clone(),
        }
    }

    pub fn zone(&self) -> Tz {
        self.time_zone.parse().unwrap_or(chrono_tz::UTC)
    }

    /// The rules as they may be stored for `mode`, or which field is wrong.
    pub fn validate(&self, mode: Mode) -> Result<(), &'static str> {
        if self.time_zone.parse::<Tz>().is_err() {
            return Err("time_zone");
        }
        if self.weekly.is_empty() || self.weekly.len() > 7 * 48 {
            return Err("weekly");
        }
        for s in &self.weekly {
            let Some((a, b)) = s.minutes() else { return Err("weekly") };
            if s.day > 6 || a >= b || b > 1440 {
                return Err("weekly");
            }
        }
        if mode == Mode::Slots {
            // A slot grid: no two slots of a day overlap.
            for day in 0..7u8 {
                let mut spans: Vec<(u32, u32)> = self.weekly.iter().filter(|s| s.day == day).filter_map(Span::minutes).collect();
                spans.sort_unstable();
                if spans.windows(2).any(|w| w[1].0 < w[0].1) {
                    return Err("weekly");
                }
            }
        }
        if mode == Mode::Free {
            if self.durations.is_empty() || self.durations.len() > 6 || self.durations.iter().any(|d| !(5..=720).contains(d)) {
                return Err("durations");
            }
            if !(5..=240).contains(&self.step) {
                return Err("step");
            }
        }
        if self.buffer_before > 240 || self.buffer_after > 240 {
            return Err("buffer");
        }
        if self.min_notice > 60 * 24 * 60 {
            return Err("min_notice");
        }
        if !(1..=MAX_HORIZON_DAYS).contains(&self.horizon_days) {
            return Err("horizon_days");
        }
        if self.busy_calendars.len() > 50 || self.busy_calendars.iter().any(|k| k.len() > 300 || !busy::key_shape_ok(k)) {
            return Err("busy_calendars");
        }
        if !(1..=100).contains(&self.capacity) {
            return Err("capacity");
        }
        if mode == Mode::Slots && self.team != Team::None {
            return Err("team");
        }
        for v in [self.max_per_week, self.max_per_month, self.max_open].into_iter().flatten() {
            if !(1..=100).contains(&v) {
                return Err("limits");
            }
        }
        // Guests are mailed only once someone vouched for the booking: its
        // booker by the mailed link, or the owner by approving it. A page
        // that books at once without approval has neither.
        if self.book_at_once && !self.approval && self.max_guests > 0 {
            return Err("max_guests");
        }
        questions::validate(&self.questions, mode == Mode::Free, self.max_guests, self.consent.as_ref())
    }
}

/// An instant as the API writes it (`2027-03-01T09:00:00Z`).
pub fn iso(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// `serialize_with` for instants: [`iso`].
pub fn ser_utc<S: serde::Serializer>(t: &chrono::DateTime<chrono::Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&iso(t))
}

/// A random token, base64url without padding (`bytes` random bytes).
pub fn token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(&b)
}

/// A booking's id: 16 random bytes, hex.
pub fn new_booking_id() -> String {
    let mut b = [0u8; 16];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// SHA-256 of a token, hex: what is stored of a mailed token.
pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `token` is the one whose hash is `hash`, in constant time.
pub fn token_matches(token: &str, hash: &str) -> bool {
    let mine = token_hash(token);
    mine.len() == hash.len() && mine.bytes().zip(hash.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// The shape of a page slug or link token (base64url, 22 or 32 characters):
/// anything else is not looked up.
pub fn token_shape_ok(t: &str, len: usize) -> bool {
    t.len() == len && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A booking id's shape (32 hex digits).
pub fn booking_id_ok(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Page slugs are 16 random bytes: 22 characters.
pub const SLUG_LEN: usize = 22;
/// Share-link tokens are 24 random bytes: 32 characters.
pub const LINK_LEN: usize = 32;

/// Free-mail providers whose users are too many to share one per-domain
/// limit: their addresses count only per address and per page. `gmx.*`,
/// `yahoo.*`, `hotmail.*` and `outlook.*` count in any country.
const FREE_MAIL: &[&str] = &[
    "gmail.com", "outlook.com", "hotmail.com", "live.com", "msn.com", "yahoo.com", "icloud.com", "me.com", "mac.com", "proton.me",
    "protonmail.com", "pm.me", "aol.com", "web.de", "mail.ru", "yandex.ru", "zoho.com", "fastmail.com",
];
const FREE_MAIL_FAMILIES: &[&str] = &["gmx", "yahoo", "hotmail", "outlook", "live"];

/// The site the per-domain limit counts an address's domain (from
/// [`address_key`]) under: its registrable domain by the public suffix
/// list, so `a.example.com` and `b.example.com` are one; `None` for a big
/// free-mail provider (not limited per domain).
pub fn domain_key(domain: &str) -> Option<String> {
    let site = rave_mail::domain::registrable_domain(domain).unwrap_or_else(|| domain.to_string());
    let family = site.split('.').next().unwrap_or("");
    let free = FREE_MAIL.contains(&site.as_str()) || FREE_MAIL_FAMILIES.contains(&family);
    (!free).then_some(site)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_day_parse_strictly() {
        assert_eq!(hhmm("09:30"), Some(570));
        assert_eq!(hhmm("24:00"), Some(1440));
        for bad in ["9:30", "24:01", "12:60", "ab:cd", "", "12:3"] {
            assert_eq!(hhmm(bad), None, "{bad}");
        }
    }

    #[test]
    fn rules_validate() {
        let mut r = Rules::defaults(Mode::Free, "Europe/Stockholm");
        assert_eq!(r.validate(Mode::Free), Ok(()));
        r.time_zone = "Mars/Olympus".into();
        assert_eq!(r.validate(Mode::Free), Err("time_zone"));
        let mut r = Rules::defaults(Mode::Slots, "UTC");
        assert_eq!(r.validate(Mode::Slots), Ok(()));
        r.weekly.push(Span { day: 0, start: "08:00".into(), end: "09:00".into() });
        assert_eq!(r.validate(Mode::Slots), Err("weekly"), "overlaps 07-10");
        let mut r = Rules::defaults(Mode::Free, "UTC");
        r.durations = vec![1];
        assert_eq!(r.validate(Mode::Free), Err("durations"));
        r.durations = vec![30];
        r.busy_calendars = vec!["nope".into()];
        assert_eq!(r.validate(Mode::Free), Err("busy_calendars"));
        r.busy_calendars = vec!["rave:2".into(), "cal:7".into(), "google:1:primary".into()];
        assert_eq!(r.validate(Mode::Free), Ok(()));
        r.max_open = Some(0);
        assert_eq!(r.validate(Mode::Free), Err("limits"));
        r.max_open = None;
        r.team = Team::RoundRobin;
        assert_eq!(r.validate(Mode::Free), Ok(()));
        let mut r = Rules::defaults(Mode::Slots, "UTC");
        r.team = Team::Collective;
        assert_eq!(r.validate(Mode::Slots), Err("team"), "a resource has no hosts");
        // Rules saved before teams read as the owner alone.
        let old: Rules = serde_json::from_str(r#"{"time_zone":"UTC","weekly":[{"day":0,"start":"09:00","end":"17:00"}]}"#).unwrap();
        assert_eq!(old.team, Team::None);
        assert!(!old.book_at_once, "pages saved before the choice confirm by mail");
        // Booking at once: guests only with the owner's approval.
        let mut r = Rules::defaults(Mode::Free, "UTC");
        r.book_at_once = true;
        r.max_guests = 2;
        assert_eq!(r.validate(Mode::Free), Err("max_guests"));
        r.approval = true;
        assert_eq!(r.validate(Mode::Free), Ok(()));
    }

    #[test]
    fn addresses_count_as_their_mailbox() {
        let key = |e: &str| address_key(e).0;
        assert_eq!(key("Al.ice+promo@Example.com"), "alice@example.com");
        assert_eq!(key("alice@example.com"), key("a.l.i.c.e+1@example.com"));
        assert_eq!(key("bob@googlemail.com"), "bob@gmail.com");
        assert_ne!(key("alice@example.com"), key("alice@example.org"));
        assert_eq!(address_key("x@Sub.Example.org").1, "sub.example.org");
    }

    #[test]
    fn domains_count_as_their_site_and_free_mail_not_at_all() {
        assert_eq!(domain_key("sub.example.org").as_deref(), Some("example.org"));
        assert_eq!(domain_key("a.example.co.uk"), domain_key("b.example.co.uk"));
        assert_eq!(domain_key("example.co.uk").as_deref(), Some("example.co.uk"));
        for free in ["gmail.com", "hotmail.com", "gmx.de", "gmx.net", "yahoo.co.uk", "web.de", "proton.me"] {
            assert_eq!(domain_key(free), None, "{free}");
        }
        assert_eq!(domain_key(&address_key("bob@googlemail.com").1), None);
    }

    #[test]
    fn tokens() {
        let t = token(16);
        assert!(token_shape_ok(&t, SLUG_LEN), "{t}");
        assert!(token_shape_ok(&token(24), LINK_LEN));
        assert!(!token_shape_ok("../../etc/passwd", 16));
        let h = token_hash(&t);
        assert!(token_matches(&t, &h));
        assert!(!token_matches("other", &h));
        assert!(booking_id_ok(&new_booking_id()));
        assert!(!booking_id_ok("ABCDEF00ABCDEF00ABCDEF00ABCDEF00"));
    }

    #[test]
    fn audiences() {
        let allowed = vec!["bob@example.com".to_string()];
        assert!(Audience::Listed.admits("Bob@Example.com", &allowed));
        assert!(!Audience::Listed.admits("carol@example.com", &allowed));
        assert!(!Audience::Public.admits("bob@example.com", &allowed));
        assert!(Audience::Both.anonymous() && !Audience::Server.anonymous());
    }
}
