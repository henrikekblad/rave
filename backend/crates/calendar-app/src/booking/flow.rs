//! What visitors, bookers and owners do with a page: see its free slots,
//! book, confirm their address, cancel or move a booking; the owner
//! approves, declines or cancels.
//!
//! Every booking is checked and written in one write transaction of the
//! owner's database ([`book`], [`move_booking`]): the slot is computed again
//! there (busy times, places held, the booker's limits), so of two people
//! taking the last place at once one gets it and the other hears it is taken.
//! A booking made by someone with the link holds its place, unconfirmed,
//! until they open the link mailed to them ([`verify`]), unless its page
//! books at once; a booking by a signed-in user of this server counts at
//! once. Pending (approval) and
//! confirmed bookings have an event in the page's calendar, titled with the
//! page and the booker's name; a confirmed one has the booker as its guest,
//! so the calendar's own invitation mail tells them (`booking::mail`).

use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde::Serialize;

use super::mail::{self, Sending, Words};
use crate::letter::Letter;
use crate::mail_text::{self, Texts};
use super::slots::{self, Ask, Slot};
use super::store::{self, Booking, Page, Who};
use super::team::{self, Host, HostBusy};
use super::{Mode, Team, busy, codes, limits};
use rave_app::Services;
use crate::auth::session::SessionState;
use crate::db;

/// Why something was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum FlowError {
    NotFound,
    SlotTaken,
    Limit,
    Busy,
    SignIn,
    NotAllowed,
    BadToken,
    Closed,
    PublicOff,
    Invalid(&'static str),
    Db(String),
}

impl From<crate::db::DbError> for FlowError {
    fn from(e: crate::db::DbError) -> Self {
        FlowError::Db(e.to_string())
    }
}

impl FlowError {
    pub fn code(&self) -> &'static str {
        match self {
            FlowError::NotFound => codes::NOT_FOUND,
            FlowError::SlotTaken => codes::SLOT_TAKEN,
            FlowError::Limit => codes::LIMIT,
            FlowError::Busy => codes::BUSY,
            FlowError::SignIn => codes::SIGN_IN,
            FlowError::NotAllowed => codes::NOT_ALLOWED,
            FlowError::BadToken => codes::BAD_TOKEN,
            FlowError::Closed => codes::CLOSED,
            FlowError::PublicOff => codes::PUBLIC_OFF,
            FlowError::Invalid(_) => codes::INVALID,
            FlowError::Db(_) => "INTERNAL_ERROR",
        }
    }
}

type R<T> = Result<T, FlowError>;

fn now() -> i64 {
    Utc::now().timestamp()
}

/// Whether anyone may book without signing in on this server: public
/// pages on (`CALENDAR_PUBLIC_PAGES`, never in the demo) and a public
/// address for the links in mails (`WEBAUTHN_RP_ORIGIN`).
pub fn public_on(services: &Services) -> bool {
    services.config.calendar_public_pages_on() && services.config.public_url().is_some()
}

// ---------------------------------------------------------------------------
// Reaching a page
// ---------------------------------------------------------------------------

/// A page reached from its slug: its owner and the page as it is now.
#[derive(Debug, Clone)]
pub struct Visit {
    pub owner_hash: String,
    pub owner_login: String,
    pub page: Page,
}

async fn server<T: Send + 'static>(services: &Services, f: impl FnOnce(&Connection) -> db::DbResult<T> + Send + 'static) -> R<T> {
    db::server::with_server_db(&services.server_db, f).await.map_err(FlowError::from)
}

async fn owner_db<T: Send + 'static>(services: &Services, owner: &str, f: impl FnOnce(&Connection) -> R<T> + Send + 'static) -> R<T> {
    match db::pool::with_user_db(&services.db_pool_manager, owner, move |c| Ok::<_, db::DbError>(f(c))).await {
        Ok(r) => r,
        Err(e) => Err(FlowError::from(e)),
    }
}

/// The page with this slug, while it can be booked: booking pages on
/// (never in the demo), the slug of the right shape and known, its owner
/// active, the page enabled. Anything else is [`FlowError::NotFound`].
pub async fn resolve(services: &Services, slug: &str) -> R<Visit> {
    if services.config.demo.mode || !super::token_shape_ok(slug, super::SLUG_LEN) {
        return Err(FlowError::NotFound);
    }
    let s = slug.to_string();
    let Some((owner_hash, owner_login)) = server(services, move |c| store::owner_of(c, &s, "page")).await? else { return Err(FlowError::NotFound) };
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), &owner_hash).await {
        return Err(FlowError::NotFound);
    }
    let s = slug.to_string();
    let page = owner_db(services, &owner_hash, move |c| Ok(store::page_by_slug(c, &s)?)).await?;
    match page {
        Some(page) if page.enabled => Ok(Visit { owner_hash, owner_login, page }),
        Some(_) => Err(FlowError::NotFound),
        None => {
            // Its calendar was deleted: the address goes too.
            let (s, o) = (slug.to_string(), owner_hash.clone());
            let _ = server(services, move |c| store::remove_address(c, &s, &o)).await;
            Err(FlowError::NotFound)
        }
    }
}

/// Who is booking.
#[derive(Debug, Clone)]
pub enum Booker {
    /// Someone with the link (name and address from the form).
    Anonymous,
    /// A user signed in to this server.
    User { hash: String, login: String },
}

impl Booker {
    /// The booker of a signed-in session: never an agent or an outside
    /// person's session (Files guests).
    pub fn of(session: &SessionState) -> R<Booker> {
        if session.is_agent() || session.is_external() {
            return Err(FlowError::SignIn);
        }
        Ok(Booker::User { hash: session.user_hash.clone(), login: session.email.to_lowercase() })
    }

    /// The booker of a signed-in session as this server knows them; `None`
    /// for an account that signs in through a mail server of its own
    /// (`ALLOW_CUSTOM_MAIL_SERVERS`): anyone can sign in as any address
    /// there, so it is no user of this server for a page and books as
    /// someone with the link does (as Files and calendar sharing treat it).
    pub async fn signed_in(services: &Services, session: &SessionState) -> R<Option<Booker>> {
        let booker = Booker::of(session)?;
        let hash = session.user_hash.clone();
        if server(services, move |c| rave_db::sharing::on_custom_server(c, &hash)).await? {
            return Ok(None);
        }
        Ok(Some(booker))
    }

    fn who(&self, email: &str) -> Who {
        match self {
            Booker::User { hash, .. } => Who::User(hash.clone()),
            Booker::Anonymous => Who::Email(email.to_string()),
        }
    }
}

/// Whether `booker` may book on the page.
fn admitted(services: &Services, page: &Page, booker: &Booker) -> R<()> {
    match booker {
        Booker::Anonymous if page.audience.anonymous() => {
            if public_on(services) {
                Ok(())
            } else {
                Err(FlowError::PublicOff)
            }
        }
        Booker::Anonymous => Err(FlowError::SignIn),
        // On a page only for people with the link, a signed-in user books as
        // anyone does (`Booker::Anonymous`).
        Booker::User { login, .. } if page.audience.admits(login, &page.allowed) => Ok(()),
        Booker::User { .. } => Err(FlowError::NotAllowed),
    }
}

// ---------------------------------------------------------------------------
// Slots
// ---------------------------------------------------------------------------

/// `[from, to)` widened by the page's buffers: what busy times are read for.
fn padded(page: &Page, from: DateTime<Utc>, to: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let pad = Duration::minutes(i64::from(page.rules.buffer_before.max(page.rules.buffer_after)) + 1);
    (from - pad, to + pad)
}

/// Who hosts the page (#331): a team only on a free-times page.
pub fn team_of(page: &Page) -> Team {
    if page.mode == Mode::Free { page.rules.team } else { Team::None }
}

/// The busy times and held places that count for the page around
/// `[from, to)`, in the owner's database.
fn busy_and_taken(conn: &Connection, page: &Page, from: DateTime<Utc>, to: DateTime<Utc>, now: i64) -> R<(Vec<busy::Interval>, Vec<busy::Interval>)> {
    let (f, t) = padded(page, from, to);
    let mut b = busy::for_page(conn, page.mode, page.calendar_id, &page.rules.busy_calendars, f, t)?;
    let held = store::held(conn, page.id, f.timestamp(), t.timestamp(), now)?;
    Ok(match page.mode {
        // Free times: a held place is busy like any other time.
        Mode::Free => {
            b.extend(held);
            (b, Vec::new())
        }
        Mode::Slots => (b, held),
    })
}

/// The duration asked for (free times): one the page offers (its
/// service's lengths, when it has a service), else its first.
pub fn duration_of(page: &Page, asked: Option<u32>) -> u32 {
    let offered = page.rules.offered();
    match (page.mode, asked) {
        (Mode::Slots, _) => 0,
        (Mode::Free, Some(d)) if offered.contains(&d) => d,
        (Mode::Free, _) => offered.first().copied().unwrap_or(30),
    }
}

/// The other hosts' busy times of a team page around `[from, to)`, read in
/// their databases before the owner's is opened (none for other pages).
async fn others_around(services: &Services, visit: &Visit, from: DateTime<Utc>, to: DateTime<Utc>, ignore: &std::collections::HashMap<String, Vec<String>>) -> R<Vec<HostBusy>> {
    if team_of(&visit.page) == Team::None {
        return Ok(Vec::new());
    }
    let (f, t) = padded(&visit.page, from, to);
    team::others_busy(services, visit, f, t, ignore).await
}

fn slots_in(conn: &Connection, visit: &Visit, others: &[HostBusy], duration: u32, from: DateTime<Utc>, to: DateTime<Utc>, now: DateTime<Utc>) -> R<Vec<Slot>> {
    let page = &visit.page;
    let t = team_of(page);
    if t != Team::None {
        let (f, tt) = padded(page, from, to);
        let hosts = team::with_owner(conn, visit, others, f, tt, now.timestamp())?;
        let ask = Ask { rules: &page.rules, mode: page.mode, duration, from, to, now, busy: &[], taken: &[] };
        return Ok(team::offered(t, &ask, &hosts));
    }
    let (b, taken) = busy_and_taken(conn, page, from, to, now.timestamp())?;
    let ask = Ask { rules: &page.rules, mode: page.mode, duration, from, to, now, busy: &b, taken: &taken };
    Ok(slots::offered(&ask))
}

fn slot_at(conn: &Connection, page: &Page, duration: u32, start: DateTime<Utc>, now: DateTime<Utc>) -> R<Option<Slot>> {
    let (from, to) = (start - Duration::days(1), start + Duration::days(1));
    let (b, taken) = busy_and_taken(conn, page, from, to, now.timestamp())?;
    let ask = Ask { rules: &page.rules, mode: page.mode, duration, from, to, now, busy: &b, taken: &taken };
    Ok(slots::slot_at(&ask, start))
}

/// The slot at `start` and the hosts a booking there goes to (none on a
/// page without a team), or `None` when it is not free. `prefer`: a round-
/// robin booking's host, kept when free.
fn pick(conn: &Connection, visit: &Visit, others: &[HostBusy], duration: u32, start: DateTime<Utc>, now: DateTime<Utc>, prefer: Option<&str>) -> R<Option<(Slot, Vec<Host>)>> {
    let page = &visit.page;
    let t = team_of(page);
    if t == Team::None {
        return Ok(slot_at(conn, page, duration, start, now)?.map(|s| (s, Vec::new())));
    }
    let (from, to) = (start - Duration::days(1), start + Duration::days(1));
    let (f, tt) = padded(page, from, to);
    let hosts = team::with_owner(conn, visit, others, f, tt, now.timestamp())?;
    let counts = team::counts(conn, page.id, now.timestamp() - team::FAIR_DAYS * 86_400, now.timestamp())?;
    let ask = Ask { rules: &page.rules, mode: page.mode, duration, from, to, now, busy: &[], taken: &[] };
    Ok(team::choose(t, &ask, &hosts, start, &counts, prefer))
}

/// A page as a visitor sees it.
#[derive(Debug, Clone, Serialize)]
pub struct PageView {
    pub title: String,
    pub description: String,
    pub mode: Mode,
    /// The organizer's name (their identity's), '' when none is set.
    pub owner_name: String,
    /// The zone the page's times are on.
    pub time_zone: String,
    pub durations: Vec<u32>,
    pub duration: u32,
    pub approval: bool,
    /// Someone with the link books without confirming their address by mail.
    pub book_at_once: bool,
    /// Who hosts it (#331): the owner alone, everyone, or one of a team.
    pub team: Team,
    /// Someone with the link may book here, now.
    pub anonymous: bool,
    /// The visitor must sign in to this Rave to book.
    pub sign_in_required: bool,
    /// The signed-in visitor may book.
    pub may_book: bool,
    pub signed_in: bool,
    #[serde(serialize_with = "super::ser_utc")]
    pub from: DateTime<Utc>,
    #[serde(serialize_with = "super::ser_utc")]
    pub to: DateTime<Utc>,
    /// The last instant slots are offered at.
    #[serde(serialize_with = "super::ser_utc")]
    pub until: DateTime<Utc>,
    pub slots: Vec<Slot>,
    /// The signed-in visitor's bookings on the page that still hold a place.
    pub mine: Vec<BookingView>,
    /// The page's own questions (#330), its service among them.
    pub questions: Vec<super::questions::Question>,
    /// Guests a booker may add (0: none).
    pub max_guests: u32,
    /// The policy a booker must accept.
    pub consent: Option<super::questions::Consent>,
}

/// A booking as the booker sees it.
#[derive(Debug, Clone, Serialize)]
pub struct BookingView {
    pub id: String,
    #[serde(serialize_with = "super::ser_utc")]
    pub start: DateTime<Utc>,
    #[serde(serialize_with = "super::ser_utc")]
    pub end: DateTime<Utc>,
    pub status: String,
    pub name: String,
    pub email: String,
    pub note: String,
    pub cancelled_by: Option<String>,
    /// The page's title and slug (for "My bookings").
    pub page_title: String,
    pub page_slug: String,
    pub mode: Mode,
    pub durations: Vec<u32>,
    /// Can still be cancelled or moved (holds a place, not over).
    pub open: bool,
    /// The answers to the page's questions and the guests (#330): only ever
    /// shown to the booker themselves and the page's owner.
    pub answers: Vec<super::questions::Answer>,
    pub guests: Vec<String>,
    /// When the booker accepted the page's policy.
    pub consent_at: Option<i64>,
}

fn view_of(b: &Booking, page: &Page, now: i64) -> BookingView {
    BookingView {
        id: b.id.clone(),
        start: b.start(),
        end: b.end(),
        status: b.status.clone(),
        name: b.name.clone(),
        email: b.email.clone(),
        note: b.note.clone(),
        cancelled_by: b.cancelled_by.clone(),
        page_title: page.title.clone(),
        page_slug: page.slug.clone(),
        mode: page.mode,
        durations: page.rules.offered(),
        open: b.holds(now) && b.end_at > now,
        answers: b.answers.clone(),
        guests: b.guests.clone(),
        consent_at: b.consent_at,
    }
}

/// The page's view for `[from, to)` (cut to [`super::MAX_RANGE_DAYS`]);
/// `viewer`: the signed-in visitor, if any.
pub async fn view(services: &Services, visit: &Visit, viewer: Option<&Booker>, duration: Option<u32>, from: DateTime<Utc>, to: DateTime<Utc>) -> R<PageView> {
    let page = visit.page.clone();
    let to = to.min(from + Duration::days(super::MAX_RANGE_DAYS));
    let anonymous = page.audience.anonymous() && public_on(services);
    let (signed_in, may_book) = match viewer {
        Some(b) => (true, admitted(services, &page, b).is_ok()),
        None => (false, anonymous),
    };
    let sign_in_required = viewer.is_none() && !anonymous;
    let duration = duration_of(&page, duration);
    let now = Utc::now();
    let until = now + Duration::days(i64::from(page.rules.horizon_days));
    let owner_login = visit.owner_login.clone();
    let mine_of = match viewer {
        Some(Booker::User { hash, .. }) => Some(hash.clone()),
        _ => None,
    };
    // Visitors who may not book see no times (a page for listed users does
    // not tell others when the resource is free).
    let show = may_book || anonymous;
    let others = if show { others_around(services, visit, from, to, &Default::default()).await? } else { Vec::new() };
    let p = page.clone();
    let v = visit.clone();
    let (slots, owner_name, mine) = owner_db(services, &visit.owner_hash, move |c| {
        let slots = if show { slots_in(c, &v, &others, duration, from, to, now)? } else { Vec::new() };
        let name = crate::calendar::scheduling::deliver::organizer_for(c, p.calendar_id, &owner_login).map(|s| s.name).unwrap_or_default();
        let mine = match mine_of {
            Some(h) => {
                let mut st = c
                    .prepare(&format!(
                        "SELECT id FROM bookings WHERE page_id = ?1 AND booker_hash = ?2 AND status IN {} AND end_at > ?3 ORDER BY start_at",
                        store::HOLDING
                    ))
                    .map_err(db::DbError::from)?;
                let ids: Vec<String> = st
                    .query_map(rusqlite::params![p.id, h, now.timestamp()], |r| r.get(0))
                    .and_then(|rows| rows.collect())
                    .map_err(db::DbError::from)?;
                let mut out = Vec::new();
                for id in ids {
                    if let Some(b) = store::booking(c, &id)? {
                        out.push(view_of(&b, &p, now.timestamp()));
                    }
                }
                out
            }
            None => Vec::new(),
        };
        Ok((slots, name, mine))
    })
    .await?;
    Ok(PageView {
        title: page.title.clone(),
        description: page.description.clone(),
        mode: page.mode,
        owner_name,
        time_zone: page.rules.time_zone.clone(),
        durations: if page.mode == Mode::Free { page.rules.offered() } else { Vec::new() },
        duration,
        approval: page.rules.approval,
        book_at_once: page.rules.book_at_once,
        team: team_of(&page),
        anonymous,
        sign_in_required,
        may_book,
        signed_in,
        from,
        to,
        until,
        slots,
        mine,
        questions: page.rules.questions.clone(),
        max_guests: page.rules.max_guests,
        consent: page.rules.consent.clone(),
    })
}

// ---------------------------------------------------------------------------
// Booking
// ---------------------------------------------------------------------------

/// A booking asked for.
#[derive(Debug, Clone)]
pub struct Request {
    pub start: DateTime<Utc>,
    pub duration: Option<u32>,
    /// Someone with the link: their name and address. A signed-in user:
    /// their name (else their login) and their login as the address.
    pub name: String,
    pub email: String,
    pub note: String,
    /// The booker's zone (IANA), for the mails.
    pub time_zone: Option<String>,
    /// The answers to the page's questions, by question id (#330).
    pub answers: std::collections::HashMap<String, String>,
    /// Addresses to invite too.
    pub guests: Vec<String>,
    /// The booker ticked the page's policy.
    pub consent: bool,
    /// The interface language the page was in (its mails are in it, when
    /// Rave has it: `mail_text::given`).
    pub language: Option<String>,
    /// Who sent the request, for the per-client limits
    /// (`limits::client_of_ip`, `limits::client_of_user`).
    pub client: String,
}

/// What became of a booking.
#[derive(Debug, Clone, Serialize)]
pub struct Booked {
    /// `unverified` (check your mail), `pending` (the owner approves) or `confirmed`.
    pub status: String,
    pub booking: BookingView,
}

const MAX_NAME: usize = 100;
const MAX_NOTE: usize = 1000;

pub(crate) fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
}

/// A booker's name: one line, white space run together.
pub(crate) fn clean_name(s: &str) -> String {
    let one_line: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one_line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect::<String>().trim().to_string()
}

/// A booking's times as its event stores them: local times on the page's
/// zone, or (when a local time does not name the instant alone: the hour
/// repeated as the clocks go back, where a slot can even end before it
/// starts by the clock) UTC. Returns (start, end, zone).
pub(super) fn event_times(rules: &super::Rules, start: DateTime<Utc>, end: DateTime<Utc>) -> (String, String, String) {
    event_times_on(&rules.time_zone, start, end)
}

/// [`event_times`] on the zone `time_zone` (IANA; UTC when unknown), for
/// events made elsewhere than a booking page (a meeting poll's time).
pub fn event_times_on(time_zone: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> (String, String, String) {
    use chrono::TimeZone;
    let zone: chrono_tz::Tz = time_zone.parse().unwrap_or(chrono_tz::UTC);
    let fmt = |t: chrono::NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let (s, e) = (start.with_timezone(&zone).naive_local(), end.with_timezone(&zone).naive_local());
    let alone = |n: chrono::NaiveDateTime, t: DateTime<Utc>| zone.from_local_datetime(&n).single().is_some_and(|x| x.with_timezone(&Utc) == t);
    if s < e && alone(s, start) && alone(e, end) {
        (fmt(s), fmt(e), zone.name().to_string())
    } else {
        (fmt(start.naive_utc()), fmt(end.naive_utc()), "UTC".to_string())
    }
}

/// What the event of a booking says: who booked, on a team page the hosts
/// it went to, the policy they accepted, the answers to the page's
/// questions and their message.
fn event_text(conn: &Connection, page: &Page, b: &Booking) -> R<String> {
    let mut description = format!("Booked by {} <{}> on the booking page \"{}\".", b.name, b.email, page.title);
    let hosts = team::hosts_of(conn, &b.id)?;
    if !hosts.is_empty() {
        let names: Vec<&str> = hosts.iter().map(|h| h.host_login.as_str()).collect();
        description.push_str(&format!("\nHosts: {}.", names.join(", ")));
    }
    description.push_str(&booker_text(b));
    Ok(description)
}

/// What a booking's notes add after who booked: the policy accepted, the
/// answers and the message (the hosts' copies say the same).
pub(super) fn booker_text(b: &Booking) -> String {
    let mut t = String::new();
    if let (Some(at), Some(text), Some(url)) = (b.consent_at, &b.consent_text, &b.consent_url) {
        let at = DateTime::from_timestamp(at, 0).map(|t| super::iso(&t)).unwrap_or_default();
        t.push_str(&format!("\nAccepted \"{text}\" ({url}) at {at}."));
    }
    if !b.answers.is_empty() {
        t.push_str("\n\n");
        t.push_str(&super::questions::render(&b.answers));
    }
    if !b.note.is_empty() {
        t.push_str("\n\n");
        t.push_str(&b.note);
    }
    t
}

/// A confirmed booking's guests in the calendar's sense: the booker and
/// the guests they invited (#330).
fn attendees_of(b: &Booking) -> String {
    let mut all = vec![b.email.as_str()];
    all.extend(b.guests.iter().map(String::as_str));
    serde_json::to_string(&all).unwrap_or_else(|_| "[]".into())
}

/// The event a pending or confirmed booking is in the page's calendar.
fn make_event(conn: &Connection, page: &Page, b: &Booking, owner_login: &str, confirmed: bool) -> R<String> {
    let (start_time, end_time, time_zone) = event_times(&page.rules, b.start(), b.end());
    let sender = mail::organizer(conn, page.calendar_id, owner_login)?;
    let description = event_text(conn, page, b)?;
    let attendees = if confirmed { attendees_of(b) } else { "[]".to_string() };
    let ev = db::calendar::CreateEvent {
        title: format!("{}: {}", page.title, b.name),
        description,
        location: String::new(),
        start_time,
        end_time,
        all_day: false,
        recurrence_rule: None,
        attendees,
        organizer: sender.email,
        status: if confirmed { "confirmed" } else { "tentative" }.to_string(),
        source: busy::EVENT_SOURCE.to_string(),
        source_uid: None,
        source_message_uid: None,
        source_message_folder: None,
        meeting_url: None,
        color: None,
        reminder_minutes: None,
        time_zone: Some(time_zone),
    };
    let made = db::calendar::create_event_in(conn, &ev, Some(page.calendar_id))?;
    db::calendar::mark_created(conn, &made.id, owner_login)?;
    store::set_event(conn, &b.id, Some(&made.id))?;
    Ok(made.id)
}

/// Book `req` on the page as `booker`. In one write transaction of the
/// owner's database: unconfirmed holds that ran out are released, the
/// page's hourly and unconfirmed limits checked, the slot computed again,
/// the booker's limits checked, and the booking (and, unless it waits for
/// the address to be confirmed, its event) written.
pub async fn book(services: &Services, visit: &Visit, booker: &Booker, req: Request) -> R<Booked> {
    admitted(services, &visit.page, booker)?;
    let page = visit.page.clone();
    let name = clean_name(&req.name);
    let email = req.email.trim().to_lowercase();
    if name.is_empty() {
        return Err(FlowError::Invalid("name"));
    }
    if !crate::calendar::scheduling::plain_address(&email) {
        return Err(FlowError::Invalid("email"));
    }
    let note = clean(&req.note, MAX_NOTE);
    let time_zone = req.time_zone.filter(|z| z.parse::<chrono_tz::Tz>().is_ok());
    let language = mail_text::given(req.language.as_deref());
    let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
    // The page's own questions, guests and policy (#330), checked here: the
    // form's checks are only a convenience.
    let (answers, service_length) = super::questions::answers_of(&page.rules.questions, &req.answers).map_err(FlowError::Invalid)?;
    let consent = match &page.rules.consent {
        Some(_) if !req.consent => return Err(FlowError::Invalid("consent")),
        Some(c) => Some((c.text.trim().to_string(), c.url.trim().to_string())),
        None => None,
    };
    let guests = super::questions::guests_of(&req.guests, page.rules.max_guests, &email, std::slice::from_ref(&visit.owner_login)).map_err(FlowError::Invalid)?;
    // A service's length is the option's, whatever the request says.
    let duration = match service_length {
        Some(len) if req.duration.is_some_and(|d| d != len) => return Err(FlowError::Invalid("duration")),
        Some(len) => len,
        None => duration_of(&page, req.duration),
    };
    let anonymous = matches!(booker, Booker::Anonymous);
    // Someone with the link confirms their address by mail, unless the page
    // books at once.
    let unverified = anonymous && !page.rules.book_at_once;
    let sending = mail::sending_for(services, &visit.owner_hash, &visit.owner_login);
    let hold = if sending.now { super::HOLD_SECS } else { super::HOLD_WAITING_SECS };
    // Someone with the link: a few bookings waiting for their confirmation
    // per client address and page, and a few confirmation mails an hour per
    // client address in all (taken back if the booking is refused). Each
    // guest takes one of those mails too, whoever books. On a page that
    // books at once the booking's invitation takes the confirmation's mail,
    // and its place among the client's unconfirmed ones is kept for as long
    // as an unconfirmed booking would hold it, so booking at once lets one
    // client mail no more addresses than confirming would.
    let mut held = Vec::new();
    let mails_key = format!("mails\n{}", req.client);
    let hour = std::time::Duration::from_secs(3600);
    if anonymous {
        let ttl = std::time::Duration::from_secs(hold.unsigned_abs());
        held.push(limits::hold(&format!("unconfirmed\n{}\n{}", page.slug, req.client), limits::CLIENT_UNCONFIRMED_PER_PAGE, ttl).ok_or(FlowError::Busy)?);
    }
    for _ in 0..usize::from(anonymous) + guests.len() {
        match limits::hold(&mails_key, limits::CLIENT_CONFIRMATION_MAILS_PER_HOUR, hour) {
            Some(h) => held.push(h),
            None => {
                held.into_iter().for_each(limits::release);
                return Err(FlowError::Busy);
            }
        }
    }
    let who = booker.who(&email);
    let booker_ids = match booker {
        Booker::User { hash, login } => Some((hash.clone(), login.clone())),
        Booker::Anonymous => None,
    };
    let owner_login = visit.owner_login.clone();
    let verify_token = super::token(32);
    let manage_token = super::token(32);
    let id = super::new_booking_id();
    let links = Links::new(services, &page.slug);
    let mail_links = Links::new(services, &page.slug);
    // The request mail of a booking with the link that waits for approval
    // at once carries its manage link, as after a confirmation (`verify`).
    let pending_manage = booker_link(&links, booker, &id, &manage_token);
    let (start, vt, mt, bid) = (req.start, verify_token.clone(), manage_token.clone(), id.clone());
    let p = page.clone();
    let others = match others_around(services, visit, req.start - Duration::days(1), req.start + Duration::days(1), &Default::default()).await {
        Ok(o) => o,
        Err(e) => {
            held.into_iter().for_each(limits::release);
            return Err(e);
        }
    };
    let v = visit.clone();
    let written = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let now_t = Utc::now();
            let now = now_t.timestamp();
            store::expire(c, now)?;
            if store::made_since(c, p.id, now - 3600)? >= super::MAX_BOOKINGS_PER_HOUR {
                return Err(FlowError::Busy);
            }
            if anonymous {
                let mut waiting = store::unverified_addresses(c, p.id, now)?;
                if !unverified {
                    waiting.extend(booked_at_once_since(c, p.id, now - hold)?);
                }
                let (mailbox, domain) = super::address_key(&email);
                let site = super::domain_key(&domain);
                let keys: Vec<(String, String)> = waiting.iter().map(|e| super::address_key(e)).collect();
                if waiting.len() >= super::MAX_UNVERIFIED_PER_PAGE
                    || keys.iter().filter(|(m, _)| *m == mailbox).count() >= super::MAX_UNVERIFIED_PER_EMAIL
                    || site.as_ref().is_some_and(|site| {
                        keys.iter().filter(|(_, d)| super::domain_key(d).as_ref() == Some(site)).count() >= super::MAX_UNVERIFIED_PER_DOMAIN
                    })
                {
                    return Err(FlowError::Busy);
                }
            }
            if !guests.is_empty() && store::guests_since(c, p.id, now - 3600, now)? + guests.len() as i64 > super::MAX_GUESTS_PER_HOUR {
                return Err(FlowError::Busy);
            }
            let Some((slot, hosts)) = pick(c, &v, &others, duration, start, now_t, None)? else { return Err(FlowError::SlotTaken) };
            if !slots::within_limits(&p.rules, slot.start, now_t, &store::mine(c, p.id, &who, now)?) {
                return Err(FlowError::Limit);
            }
            let status = if unverified {
                "unverified"
            } else if p.rules.approval {
                "pending"
            } else {
                "confirmed"
            };
            let verify_hash = unverified.then(|| super::token_hash(&vt));
            store::insert_booking(
                c,
                &store::NewBooking {
                    id: &bid,
                    page_id: p.id,
                    start: slot.start,
                    end: slot.end,
                    status,
                    name: &name,
                    email: &email,
                    booker: booker_ids.as_ref().map(|(h, l)| (h.as_str(), l.as_str())),
                    time_zone: time_zone.as_deref(),
                    note: &note,
                    secret_hash: &super::token_hash(&mt),
                    verify_hash: verify_hash.as_deref(),
                    hold_until: unverified.then_some(now + hold),
                    answers: &answers,
                    guests: &guests,
                    consent: consent.as_ref().map(|(t, u)| (t.as_str(), u.as_str())),
                    language,
                },
                now,
            )?;
            if !hosts.is_empty() {
                team::set_hosts(c, &bid, &hosts, now)?;
            }
            let b = store::booking(c, &bid)?.ok_or_else(|| FlowError::Db("booking not found after insert".into()))?;
            let tx = texts_of(&b, owner_lang);
            let mut mails = Vec::new();
            let event = match status {
                "unverified" => {
                    // Without the name the booker typed: this mail goes to an
                    // address nobody has confirmed yet, so nothing in it is
                    // the sender's own words.
                    let letter = Letter {
                        greeting: tx.hello(None),
                        lead: vec![tx.raw("booking.confirmLead").to_string()],
                        rows: booker_details(&b, false, &tx),
                        links: vec![(tx.raw("booking.confirmLink").to_string(), mail_links.verify(&b.id, &vt))],
                        after: vec![tx.raw(if hold <= super::HOLD_SECS { "booking.held30" } else { "booking.held" }).to_string()],
                        ..letter_of(&p, &b, &tx)
                    };
                    mails.push(mail::letter(c, p.calendar_id, &owner_login, &b.email, &tx.titled("booking.subject.confirm", &p.title), &letter)?);
                    None
                }
                s => Some(make_event(c, &p, &b, &owner_login, s == "confirmed")?),
            };
            if status == "pending" {
                let (subject, letter) = pending_letter(&p, &b, pending_manage.as_deref(), &tx);
                mails.push(mail::letter(c, p.calendar_id, &owner_login, &b.email, &subject, &letter)?);
            }
            Ok((b, event, mails))
        })
    })
    .await;
    let (booking, event, mails) = match written {
        Ok(w) => w,
        Err(e) => {
            held.into_iter().for_each(limits::release);
            return Err(e);
        }
    };
    // The client's place among a page's unconfirmed bookings comes back
    // when this one is confirmed (`verify`), not only when its hold ends.
    if booking.status == "unverified"
        && let Some(on_page) = held.into_iter().next()
    {
        limits::tie(&booking.id, on_page, std::time::Duration::from_secs(hold.unsigned_abs()));
    }
    after_write(services, visit, &sending, &booking, booker, &mails).await;
    if event.is_some() {
        team::sync_copies(services, visit, &booking.id, Vec::new()).await;
    }
    if let Some(event) = event
        && booking.status == "confirmed"
    {
        invite(services, visit, &sending, &booking, &event, booker_link(&links, booker, &booking.id, &manage_token)).await;
    }
    Ok(Booked { status: booking.status.clone(), booking: view_of(&booking, &page, now()) })
}

/// Addresses of the bookings with the link made on the page since `since`
/// without a confirmation by mail (its page books at once: no verify token
/// was ever stored), whatever became of them. They count for the page's
/// per-page, per-mailbox and per-domain limits for as long as an
/// unconfirmed booking would have held its place, so booking at once lets
/// no more bookings in someone's name through than confirming would.
fn booked_at_once_since(c: &Connection, page: i64, since: i64) -> R<Vec<String>> {
    let mut st = c
        .prepare("SELECT email FROM bookings WHERE page_id = ?1 AND booker_hash IS NULL AND verify_hash IS NULL AND created_at >= ?2")
        .map_err(db::DbError::from)?;
    let rows = st.query_map(rusqlite::params![page, since], |r| r.get(0)).and_then(|rows| rows.collect::<Result<Vec<String>, _>>());
    Ok(rows.map_err(db::DbError::from)?)
}

/// Whether the booker's address is known to be theirs: a signed-in user's
/// login, or an address confirmed by the mailed link (only such a booking
/// has a verify token). A booking with the link on a page that books at
/// once has neither, so its mails carry none of the booker's own words, as
/// the confirmation mail does not: anyone could have typed that address.
pub(super) fn address_confirmed(b: &Booking) -> bool {
    b.booker_hash.is_some() || b.verify_hash.is_some()
}

/// The language of a booking's mails to its booker: the one they booked
/// in, else the owner's (`owner_lang`).
fn texts_of(b: &Booking, owner_lang: &str) -> Texts {
    Texts::kept_or(b.language.as_deref(), owner_lang)
}

/// A mail's first line to the booker: by the name they gave, once their
/// address is confirmed ([`address_confirmed`]).
fn greeting(b: &Booking, tx: &Texts) -> String {
    tx.hello(address_confirmed(b).then_some(b.name.as_str()))
}

/// What a mail to the booker repeats of what they asked for, as (label,
/// value) rows in the page's order: the service and the other choices
/// (the owner's own options, so safe to mail to any address), and, once the
/// address is the booker's own (`confirmed`), the free-text answers and the
/// message too. A mail to an address nobody confirmed carries none of the
/// booker's own words, so it cannot carry someone's text to a stranger.
pub(super) fn booker_details(b: &Booking, confirmed: bool, tx: &Texts) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = b.answers.iter().filter(|a| a.choice || confirmed).map(|a| (a.question.clone(), a.answer.clone())).collect();
    if confirmed && !b.note.is_empty() {
        rows.push((tx.raw("booking.message").to_string(), b.note.clone()));
    }
    rows
}

/// A letter to the booker about the booking, in `tx`'s language: the page
/// and the time on the booker's zone (else the page's), greeted as
/// [`greeting`] allows.
fn letter_of(p: &Page, b: &Booking, tx: &Texts) -> Letter {
    let zone = b.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(p.rules.zone());
    Letter {
        lang: tx.lang(),
        heading: p.title.clone(),
        when: Some(mail_text::capitalized(&tx.when(b.start(), b.end(), zone))),
        greeting: greeting(b, tx),
        ..Default::default()
    }
}

/// The mail that a booking waits for the owner's approval: (subject, letter).
fn pending_letter(p: &Page, b: &Booking, manage: Option<&str>, tx: &Texts) -> (String, Letter) {
    let letter = Letter {
        lead: vec![tx.raw("booking.requestedLead").to_string()],
        rows: booker_details(b, address_confirmed(b), tx),
        links: manage.map(|m| (tx.raw("booking.cancelRequest").to_string(), m.to_string())).into_iter().collect(),
        ..letter_of(p, b, tx)
    };
    (tx.titled("booking.subject.requested", &p.title), letter)
}

/// A letter as the words of a mail: its text and its HTML.
fn words_of((subject, letter): (String, Letter)) -> Words {
    Words { subject, text: letter.text(), html: Some(letter.html()) }
}
/// The links in a booking's mails.
pub struct Links {
    base: String,
    slug: String,
}

impl Links {
    pub fn new(services: &Services, slug: &str) -> Links {
        Links { base: services.config.public_url().unwrap_or_default(), slug: slug.to_string() }
    }

    /// Opens the page and confirms the booking (the token in the fragment:
    /// never sent to a server in a request line or a referrer).
    pub fn verify(&self, id: &str, token: &str) -> String {
        format!("{}/b/{}#v={id}.{token}", self.base, self.slug)
    }

    pub fn manage(&self, id: &str, token: &str) -> String {
        format!("{}/b/{}#m={id}.{token}", self.base, self.slug)
    }
}

/// The manage link a booker with the link gets (signed-in users use My bookings).
fn booker_link(links: &Links, booker: &Booker, id: &str, token: &str) -> Option<String> {
    matches!(booker, Booker::Anonymous).then(|| links.manage(id, token))
}

/// After a write: the plain mails go, a signed-in booker's index row is
/// written, and the owner's open calendars load again.
async fn after_write(services: &Services, visit: &Visit, sending: &Sending, b: &Booking, booker: &Booker, mails: &[String]) {
    mail::kick(services, sending, mails).await;
    if let Booker::User { hash, .. } = booker {
        let (owner, id, hash) = (visit.owner_hash.clone(), b.id.clone(), hash.clone());
        let now = now();
        if let Err(e) = server(services, move |c| store::index_booking(c, &owner, &id, &hash, now)).await {
            tracing::warn!(error = ?e, "Booking: indexing a booking for its booker failed");
        }
    }
    crate::calendar::notify(services, &visit.owner_hash, Some(visit.page.calendar_id), None).await;
}

/// The words of a booking's mails to its booker, in `tx`'s language.
fn words(kind: &str, page: &Page, b: &Booking, manage: Option<&str>, tx: &Texts) -> Words {
    let (subject, first) = match kind {
        "cancel" => ("booking.subject.cancelled", "booking.cancelledLead"),
        "move" => ("booking.subject.moved", "booking.movedLead"),
        _ => ("booking.subject.confirmed", "booking.confirmedLead"),
    };
    let mut letter = Letter { lead: vec![tx.raw(first).to_string()], ..letter_of(page, b, tx) };
    if kind != "cancel" {
        letter.rows = booker_details(b, address_confirmed(b), tx);
        match manage {
            Some(m) => letter.links.push((tx.raw("booking.manageLink").to_string(), m.to_string())),
            None => letter.after.push(tx.raw("booking.myBookings").to_string()),
        }
    }
    words_of((tx.titled(subject, &page.title), letter))
}

/// What a booking's guests (#330) read in its mails, in the owner's
/// language (theirs is not known): the page and the time on the page's
/// zone, never the booker's name, words or manage link. `kind`: `confirm`,
/// `move`, `cancel`, or `paused` (a move that waits for the owner's
/// approval again takes the invitation back for now).
fn guest_words(kind: &str, page: &Page, b: &Booking, owner_lang: &str) -> Words {
    let tx = Texts::new(owner_lang);
    let when = tx.when(b.start(), b.end(), page.rules.zone());
    let key = match kind {
        "cancel" => "cancelled",
        "paused" => "paused",
        "move" => "moved",
        _ => "invite",
    };
    let first = tx.get(&format!("guest.{key}"), &[("title", &page.title), ("when", &when)]);
    Words { subject: tx.titled(&format!("guest.subject.{key}"), &page.title), text: format!("{}\r\n\r\n{first}\r\n", tx.hello(None)), html: None }
}

/// A booking's iTIP mail: `words` for its booker and, when it has guests,
/// theirs of `kind`.
fn wording(words: Words, kind: &str, page: &Page, b: &Booking, owner_lang: &str) -> mail::Wording {
    if b.guests.is_empty() {
        return words.into();
    }
    mail::Wording { words: guest_words(kind, page, b, owner_lang), own: vec![(vec![b.email.clone()], words)] }
}

/// Mail the confirmed booking to its booker (and their guests): the event as an invitation.
async fn invite(services: &Services, visit: &Visit, sending: &Sending, b: &Booking, event: &str, manage: Option<String>) {
    let (ev, login) = (event.to_string(), visit.owner_login.clone());
    let obj = owner_db(services, &visit.owner_hash, move |c| mail::object_of(c, &ev, &login, None)).await;
    let Ok(Some((obj, me, calendar))) = obj else {
        tracing::warn!("Booking: the confirmed booking's event could not be read");
        return;
    };
    let Some(msg) = mail::request_now(&obj, &me) else { return };
    let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
    let w = words("confirm", &visit.page, b, manage.as_deref(), &texts_of(b, owner_lang));
    let out = mail::send_itip(services, sending, calendar, vec![msg.clone()], Some(msg), event, wording(w, "confirm", &visit.page, b, owner_lang)).await;
    if out.status != "queued" && out.status != "held" {
        tracing::warn!(status = out.status, code = ?out.code, "Booking: the confirmation was not sent");
    }
}

// ---------------------------------------------------------------------------
// The booker's address, the manage link, My bookings
// ---------------------------------------------------------------------------

/// `booking.token` from a link's fragment.
pub fn split_ref(r: &str) -> Option<(&str, &str)> {
    let (id, token) = r.split_once('.')?;
    (super::booking_id_ok(id) && token.len() == 43).then_some((id, token))
}

/// The address was confirmed: the booking counts (or waits for the owner's
/// approval) and gets its event. Opening the link again shows the booking
/// as it is. A link opened after the hold ran out still books the time if
/// it is free (and within the booker's limits) then.
pub async fn verify(services: &Services, visit: &Visit, id: &str, token: &str) -> R<Booked> {
    let page = visit.page.clone();
    let owner_login = visit.owner_login.clone();
    let (id, token) = (id.to_string(), token.to_string());
    let manage_token = super::token(32);
    let mt = manage_token.clone();
    let sending = mail::sending_for(services, &visit.owner_hash, &visit.owner_login);
    let links = Links::new(services, &page.slug);
    let p = page.clone();
    let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
    // A confirmation after the hold ran out checks the time again, with
    // the hosts' busy times as they are now.
    let bid = id.clone();
    let start_of = owner_db(services, &visit.owner_hash, move |c| Ok(store::booking(c, &bid)?.map(|b| b.start()))).await?;
    let others = match start_of {
        Some(s) => others_around(services, visit, s - Duration::days(1), s + Duration::days(1), &Default::default()).await?,
        None => Vec::new(),
    };
    let v = visit.clone();
    let (b, event, mails, changed, removed) = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let now = now();
            let Some(b) = store::booking(c, &id)?.filter(|b| b.page_id == p.id) else { return Err(FlowError::BadToken) };
            if !b.verify_hash.as_deref().is_some_and(|h| super::token_matches(&token, h)) {
                return Err(FlowError::BadToken);
            }
            let lapsed = b.status == "expired" || (b.status == "unverified" && !b.holds(now));
            if b.status != "unverified" && !lapsed {
                return Ok((b, None, Vec::new(), false, Vec::new()));
            }
            let mut removed = Vec::new();
            if lapsed {
                // Its place was given up: the time must be free again now.
                let now_dt = Utc::now();
                let duration = duration_of(&p, Some(((b.end_at - b.start_at) / 60) as u32));
                let prefer = team::hosts_of(c, &b.id)?.into_iter().map(|h| h.host_hash).find(|h| *h != v.owner_hash);
                let free = pick(c, &v, &others, duration, b.start(), now_dt, prefer.as_deref())?.filter(|(s, _)| s.start == b.start() && s.end == b.end());
                let Some((slot, hosts)) = free else { return Err(FlowError::SlotTaken) };
                if !slots::within_limits(&p.rules, slot.start, now_dt, &store::mine(c, p.id, &Who::Email(b.email.clone()), now)?) {
                    return Err(FlowError::Limit);
                }
                if !hosts.is_empty() {
                    removed = team::set_hosts(c, &b.id, &hosts, now)?;
                }
            }
            let status = if p.rules.approval { "pending" } else { "confirmed" };
            c.execute(
                "UPDATE bookings SET status = ?2, hold_until = NULL, secret_hash = ?3, updated_at = ?4 WHERE id = ?1",
                rusqlite::params![b.id, status, super::token_hash(&mt), now],
            )
            .map_err(db::DbError::from)?;
            let b = store::booking(c, &b.id)?.ok_or(FlowError::BadToken)?;
            let event = make_event(c, &p, &b, &owner_login, status == "confirmed")?;
            let mut mails = Vec::new();
            if status == "pending" {
                let (subject, letter) = pending_letter(&p, &b, Some(&links.manage(&b.id, &mt)), &texts_of(&b, owner_lang));
                mails.push(mail::letter(c, p.calendar_id, &owner_login, &b.email, &subject, &letter)?);
            }
            Ok((b, Some(event), mails, true, removed))
        })
    })
    .await?;
    if changed {
        limits::release_tied(&b.id);
        after_write(services, visit, &sending, &b, &Booker::Anonymous, &mails).await;
        team::sync_copies(services, visit, &b.id, removed).await;
        if let Some(event) = event
            && b.status == "confirmed"
        {
            let links = Links::new(services, &page.slug);
            invite(services, visit, &sending, &b, &event, Some(links.manage(&b.id, &manage_token))).await;
        }
    }
    Ok(Booked { status: b.status.clone(), booking: view_of(&b, &page, now()) })
}

/// The booking a manage link is for (its token checked).
pub async fn managed(services: &Services, visit: &Visit, id: &str, token: &str) -> R<BookingView> {
    let b = by_token(services, visit, id, token).await?;
    Ok(view_of(&b, &visit.page, now()))
}

async fn by_token(services: &Services, visit: &Visit, id: &str, token: &str) -> R<Booking> {
    let (page, id, token) = (visit.page.id, id.to_string(), token.to_string());
    owner_db(services, &visit.owner_hash, move |c| {
        let b = store::booking(c, &id)?.filter(|b| b.page_id == page).ok_or(FlowError::BadToken)?;
        if !super::token_matches(&token, &b.secret_hash) {
            return Err(FlowError::BadToken);
        }
        Ok(b)
    })
    .await
}

/// Whose booking a change is for: someone with its manage token, a
/// signed-in booker (through their index), or the page's owner.
pub enum Actor {
    Token(String),
    Booker(String),
    Owner,
}

/// Reach a booking for a change by `actor`: the visit (page and owner) and the booking.
async fn reach(services: &Services, visit: &Visit, id: &str, actor: &Actor) -> R<Booking> {
    match actor {
        Actor::Token(t) => by_token(services, visit, id, t).await,
        Actor::Booker(hash) => {
            let (page, id, hash) = (visit.page.id, id.to_string(), hash.clone());
            owner_db(services, &visit.owner_hash, move |c| store::booking(c, &id)?.filter(|b| b.page_id == page && b.booker_hash.as_deref() == Some(hash.as_str())).ok_or(FlowError::NotFound)).await
        }
        Actor::Owner => {
            let (page, id) = (visit.page.id, id.to_string());
            owner_db(services, &visit.owner_hash, move |c| store::booking(c, &id)?.filter(|b| b.page_id == page).ok_or(FlowError::NotFound)).await
        }
    }
}

/// Cancel a booking (the booker's, or the owner's cancel): its event goes
/// and, when the booker was invited, they get the cancellation.
pub async fn cancel(services: &Services, visit: &Visit, id: &str, actor: Actor, sending: Option<Sending>) -> R<BookingView> {
    let b = reach(services, visit, id, &actor).await?;
    let now_t = now();
    if !b.holds(now_t) || b.end_at <= now_t {
        return Err(FlowError::Closed);
    }
    let by = if matches!(actor, Actor::Owner) { "owner" } else { "booker" };
    let sending = sending.unwrap_or_else(|| mail::sending_for(services, &visit.owner_hash, &visit.owner_login));
    let (bid, login) = (b.id.clone(), visit.owner_login.clone());
    let before = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            // Again in the transaction: an approval, a decline or another
            // cancel may have come in between.
            let b = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
            let now = now();
            if !b.holds(now) || b.end_at <= now {
                return Err(FlowError::Closed);
            }
            let mut before = None;
            if let Some(ev) = b.event_id.as_deref().filter(|e| store::event_exists(c, e).unwrap_or(false)) {
                before = mail::object_of(c, ev, &login, None)?;
                db::calendar::delete_event(c, ev)?;
            }
            store::set_status(c, &bid, "cancelled", Some(by), now)?;
            store::set_event(c, &bid, None)?;
            Ok((before, b))
        })
    })
    .await?;
    let (before, b) = before;
    team::sync_copies(services, visit, &b.id, Vec::new()).await;
    if let Some((obj, me, calendar)) = before
        && b.status == "confirmed"
    {
        let messages = mail::planned(Some(&obj), None, &me);
        if !messages.is_empty() {
            let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
            let w = words("cancel", &visit.page, &b, None, &texts_of(&b, owner_lang));
            mail::send_itip(services, &sending, calendar, messages, None, b.event_id.as_deref().unwrap_or_default(), wording(w, "cancel", &visit.page, &b, owner_lang)).await;
        }
    }
    crate::calendar::notify(services, &visit.owner_hash, Some(visit.page.calendar_id), None).await;
    let mut b = b;
    b.status = "cancelled".into();
    b.cancelled_by = Some(by.into());
    Ok(view_of(&b, &visit.page, now()))
}

/// Move a booking to another slot (and, for free times, another length).
/// The new slot is computed without the booking itself, in the write
/// transaction that moves it; the booker gets the updated invitation. On a
/// page with approval, a confirmed booking the booker moves waits for the
/// owner again: pending, its event tentative and without the booker as a
/// guest (their calendar gets the CANCEL, with the words of a request).
pub async fn move_booking(services: &Services, visit: &Visit, id: &str, actor: Actor, start: DateTime<Utc>, duration: Option<u32>) -> R<BookingView> {
    let b = reach(services, visit, id, &actor).await?;
    let now_t = now();
    if !b.holds(now_t) || b.end_at <= now_t || b.status == "unverified" {
        return Err(FlowError::Closed);
    }
    let page = visit.page.clone();
    let length = ((b.end_at - b.start_at) / 60) as u32;
    // A booking of a service (#330) keeps the length of the option chosen:
    // a move changes its time, not what was booked.
    let duration = if super::questions::service(&page.rules.questions).is_some() && page.mode == Mode::Free {
        if duration.is_some_and(|d| d != length) {
            return Err(FlowError::Invalid("duration"));
        }
        length
    } else {
        duration_of(&page, duration.or(Some(length)))
    };
    let sending = mail::sending_for(services, &visit.owner_hash, &visit.owner_login);
    let (bid, login, p) = (b.id.clone(), visit.owner_login.clone(), page.clone());
    let who = match &b.booker_hash {
        Some(h) => Who::User(h.clone()),
        None => Who::Email(b.email.clone()),
    };
    let by_owner = matches!(actor, Actor::Owner);
    // Its copies in the hosts' calendars do not count against the new time.
    let others = if team_of(&page) == Team::None {
        Vec::new()
    } else {
        let copies = team::copies_of(services, visit, &b.id).await?;
        others_around(services, visit, start - Duration::days(1), start + Duration::days(1), &copies).await?
    };
    let v = visit.clone();
    let (moved, objs, was, removed) = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let now_dt = Utc::now();
            let now = now_dt.timestamp();
            let b = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
            // Again in the transaction: it may have been cancelled meanwhile.
            if !b.holds(now) || b.end_at <= now || b.status == "unverified" {
                return Err(FlowError::Closed);
            }
            let status = if p.rules.approval && !by_owner { "pending" } else { b.status.as_str() };
            let event = b.event_id.clone().filter(|e| store::event_exists(c, e).unwrap_or(false));
            // Out of the way while the new slot is computed (rolled back if refused).
            c.execute("UPDATE bookings SET status = 'expired' WHERE id = ?1", [&bid]).map_err(db::DbError::from)?;
            if let Some(ev) = &event {
                c.execute("UPDATE calendar_events SET status = 'cancelled' WHERE id = ?1", [ev]).map_err(db::DbError::from)?;
            }
            let prefer = team::hosts_of(c, &bid)?.into_iter().map(|h| h.host_hash).find(|h| *h != v.owner_hash);
            let Some((slot, hosts)) = pick(c, &v, &others, duration, start, now_dt, prefer.as_deref())? else { return Err(FlowError::SlotTaken) };
            if !slots::within_limits(&p.rules, slot.start, now_dt, &store::mine(c, p.id, &who, now)?) {
                return Err(FlowError::Limit);
            }
            c.execute("UPDATE bookings SET status = ?2 WHERE id = ?1", rusqlite::params![bid, status]).map_err(db::DbError::from)?;
            store::set_times(c, &bid, slot.start, slot.end, now)?;
            let removed = if hosts.is_empty() { Vec::new() } else { team::set_hosts(c, &bid, &hosts, now)? };
            let mut objs = None;
            if let Some(ev) = &event {
                // The event as the booker had it, for what changes.
                c.execute(
                    "UPDATE calendar_events SET status = ?2 WHERE id = ?1",
                    rusqlite::params![ev, if b.status == "confirmed" { "confirmed" } else { "tentative" }],
                )
                .map_err(db::DbError::from)?;
                let before = mail::object_of(c, ev, &login, None)?;
                let (start_time, end_time, time_zone) = event_times(&p.rules, slot.start, slot.end);
                let now_b = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
                let change = db::calendar::UpdateEvent {
                    start_time: Some(start_time),
                    end_time: Some(end_time),
                    time_zone: Some(time_zone),
                    status: Some(if status == "confirmed" { "confirmed" } else { "tentative" }.to_string()),
                    attendees: (status != "confirmed").then(|| "[]".to_string()),
                    // A round-robin booking may have gone to another host.
                    description: (!hosts.is_empty()).then(|| event_text(c, &p, &now_b)).transpose()?,
                    ..Default::default()
                };
                db::calendar::update_event(c, ev, &change)?;
                // A new time asks the guest again: the next SEQUENCE.
                let seq = before.as_ref().map(|(o, _, _)| o.sequence() + 1).unwrap_or(1);
                c.execute("UPDATE calendar_events SET sequence = ?2 WHERE id = ?1", rusqlite::params![ev, seq]).map_err(db::DbError::from)?;
                let after = mail::object_of(c, ev, &login, Some(seq))?;
                objs = Some((before, after, ev.clone()));
            }
            let moved = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
            Ok((moved, objs, b.status, removed))
        })
    })
    .await?;
    team::sync_copies(services, visit, &moved.id, removed).await;
    let manage = match &actor {
        Actor::Token(t) => Some(Links::new(services, &page.slug).manage(&moved.id, t)),
        _ => None,
    };
    let requested = was == "confirmed" && moved.status == "pending";
    let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
    let tx = texts_of(&moved, owner_lang);
    let mut told = false;
    if let Some((Some((before, me, calendar)), Some((after, _, _)), ev)) = objs
        && was == "confirmed"
    {
        let messages = mail::planned(Some(&before), Some(&after), &me);
        if !messages.is_empty() {
            let (w, current) = if requested {
                (words_of(pending_letter(&page, &moved, manage.as_deref(), &tx)), None)
            } else {
                (words("move", &page, &moved, None, &tx), mail::request_now(&after, &me))
            };
            let w = wording(w, if requested { "paused" } else { "move" }, &page, &moved, owner_lang);
            mail::send_itip(services, &sending, calendar, messages, current, &ev, w).await;
            told = true;
        }
    }
    if requested && !told {
        // No invitation to take back: the request in a plain mail.
        let (m, p, login, to) = (moved.clone(), page.clone(), visit.owner_login.clone(), moved.email.clone());
        let (subject, letter) = pending_letter(&p, &m, manage.as_deref(), &tx);
        let queued = owner_db(services, &visit.owner_hash, move |c| mail::letter(c, p.calendar_id, &login, &to, &subject, &letter)).await;
        match queued {
            Ok(id) => mail::kick(services, &sending, &[id]).await,
            Err(e) => tracing::warn!(error = ?e, "Booking: the request mail for a moved booking was not queued"),
        }
    }
    crate::calendar::notify(services, &visit.owner_hash, Some(page.calendar_id), None).await;
    Ok(view_of(&moved, &page, now()))
}

// ---------------------------------------------------------------------------
// The owner
// ---------------------------------------------------------------------------

/// The owner approves a pending booking: it is confirmed and the booker invited.
pub async fn approve(services: &Services, session: &SessionState, visit: &Visit, id: &str) -> R<BookingView> {
    let b = reach(services, visit, id, &Actor::Owner).await?;
    if b.status != "pending" {
        return Err(FlowError::Closed);
    }
    let manage_token = super::token(32);
    let mt = manage_token.clone();
    let bid = b.id.clone();
    let (p, login) = (visit.page.clone(), visit.owner_login.clone());
    let (b, event) = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let now = now();
            // Again in the transaction: the booker may have cancelled it, or
            // another approval or decline come in, since it was read.
            if store::booking(c, &bid)?.is_none_or(|b| b.status != "pending") {
                return Err(FlowError::Closed);
            }
            c.execute(
                "UPDATE bookings SET status = 'confirmed', secret_hash = ?2, updated_at = ?3 WHERE id = ?1",
                rusqlite::params![bid, super::token_hash(&mt), now],
            )
            .map_err(db::DbError::from)?;
            let b = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
            let event = match b.event_id.clone().filter(|e| store::event_exists(c, e).unwrap_or(false)) {
                Some(ev) => {
                    let change = db::calendar::UpdateEvent {
                        status: Some("confirmed".into()),
                        attendees: Some(attendees_of(&b)),
                        ..Default::default()
                    };
                    db::calendar::update_event(c, &ev, &change)?;
                    // The next SEQUENCE: a booking moved back to pending was
                    // cancelled in the booker's calendar at the last one.
                    c.execute("UPDATE calendar_events SET sequence = sequence + 1 WHERE id = ?1", [&ev]).map_err(db::DbError::from)?;
                    ev
                }
                None => make_event(c, &p, &b, &login, true)?,
            };
            Ok((b, event))
        })
    })
    .await?;
    let sending = Sending { session: session.clone(), now: true };
    let links = Links::new(services, &visit.page.slug);
    let manage = b.booker_hash.is_none().then(|| links.manage(&b.id, &manage_token));
    team::sync_copies(services, visit, &b.id, Vec::new()).await;
    invite(services, visit, &sending, &b, &event, manage).await;
    crate::calendar::notify(services, &visit.owner_hash, Some(visit.page.calendar_id), None).await;
    Ok(view_of(&b, &visit.page, now()))
}

/// The owner declines a pending booking: its tentative event goes and the
/// booker is told by mail.
pub async fn decline(services: &Services, session: &SessionState, visit: &Visit, id: &str) -> R<BookingView> {
    let b = reach(services, visit, id, &Actor::Owner).await?;
    if b.status != "pending" {
        return Err(FlowError::Closed);
    }
    let (bid, p, login) = (b.id.clone(), visit.page.clone(), visit.owner_login.clone());
    let owner_lang = mail_text::owner_lang(services, &visit.owner_hash).await;
    let mails = owner_db(services, &visit.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let b = store::booking(c, &bid)?.ok_or(FlowError::NotFound)?;
            if b.status != "pending" {
                return Err(FlowError::Closed);
            }
            if let Some(ev) = b.event_id.as_deref() {
                db::calendar::delete_event(c, ev)?;
            }
            store::set_status(c, &bid, "declined", Some("owner"), now())?;
            store::set_event(c, &bid, None)?;
            let tx = texts_of(&b, owner_lang);
            let letter = Letter { lead: vec![tx.raw("booking.declinedLead").to_string()], ..letter_of(&p, &b, &tx) };
            Ok(vec![mail::letter(c, p.calendar_id, &login, &b.email, &tx.titled("booking.subject.declined", &p.title), &letter)?])
        })
    })
    .await?;
    mail::kick(services, &Sending { session: session.clone(), now: true }, &mails).await;
    team::sync_copies(services, visit, &b.id, Vec::new()).await;
    crate::calendar::notify(services, &visit.owner_hash, Some(visit.page.calendar_id), None).await;
    let mut b = b;
    b.status = "declined".into();
    b.cancelled_by = Some("owner".into());
    Ok(view_of(&b, &visit.page, now()))
}

/// A booking as its page's owner sees it.
#[derive(Debug, Clone, Serialize)]
pub struct OwnerBooking {
    #[serde(flatten)]
    pub booking: BookingView,
    /// Made by a signed-in user of this server (their login).
    pub booker_login: Option<String>,
    pub event_id: Option<String>,
    /// On a team page: the hosts it went to (logins).
    pub hosts: Vec<String>,
}

/// The page's bookings from a day ago on (bookings whose event the owner
/// deleted in the calendar count as cancelled by the owner).
pub async fn owner_bookings(services: &Services, owner_hash: &str, page_id: i64) -> R<Vec<OwnerBooking>> {
    owner_db(services, owner_hash, move |conn| {
        let Some(page) = store::page(conn, page_id)? else { return Err(FlowError::NotFound) };
        let now = now();
        db::write_atomic(conn, |c| {
            store::expire(c, now)?;
            store::settle_deleted_events(c, page_id, now).map(|_| ())
        })?;
        let mut out = Vec::new();
        for b in store::bookings_of_page(conn, page_id, now - 86_400, 500)? {
            let hosts = team::hosts_of(conn, &b.id)?.into_iter().map(|h| h.host_login).collect();
            out.push(OwnerBooking { booking: view_of(&b, &page, now), booker_login: b.booker_login.clone(), event_id: b.event_id.clone(), hosts });
        }
        Ok(out)
    })
    .await
}

/// A signed-in user's bookings on pages of this server ("My bookings"),
/// newest first.
pub async fn my_bookings(services: &Services, booker_hash: &str) -> R<Vec<BookingView>> {
    let me = booker_hash.to_string();
    let rows = server(services, move |c| store::indexed(c, &me, 200)).await?;
    let mut out = Vec::new();
    for (owner, id) in rows {
        if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), &owner).await {
            continue;
        }
        let me = booker_hash.to_string();
        let found = owner_db(services, &owner, move |c| {
            let now = now();
            let Some(b) = store::booking(c, &id)?.filter(|b| b.booker_hash.as_deref() == Some(me.as_str())) else { return Ok(None) };
            let Some(page) = store::page(c, b.page_id)? else { return Ok(None) };
            let _ = store::settle_deleted_events(c, page.id, now);
            let b = store::booking(c, &b.id)?.unwrap_or(b);
            Ok(Some(view_of(&b, &page, now)))
        })
        .await;
        if let Ok(Some(v)) = found {
            out.push(v);
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.start));
    Ok(out)
}

/// A signed-in booker's booking: the visit of its page (`None`: not theirs).
pub async fn visit_of_mine(services: &Services, booker_hash: &str, id: &str) -> R<Visit> {
    if !super::booking_id_ok(id) {
        return Err(FlowError::NotFound);
    }
    let (me, bid) = (booker_hash.to_string(), id.to_string());
    let Some(owner) = server(services, move |c| store::indexed_owner(c, &me, &bid)).await? else { return Err(FlowError::NotFound) };
    let bid = id.to_string();
    let slug = owner_db(services, &owner, move |c| {
        let Some(b) = store::booking(c, &bid)? else { return Ok(None) };
        Ok(store::page(c, b.page_id)?.map(|p| p.slug))
    })
    .await?;
    match slug {
        Some(s) => resolve(services, &s).await,
        None => Err(FlowError::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn events_keep_their_instants_across_the_clock_change() {
        let rules = super::super::Rules::defaults(Mode::Slots, "Europe/Stockholm");
        // An ordinary day: local times on the page's zone.
        assert_eq!(
            event_times(&rules, at("2027-03-01T08:00:00Z"), at("2027-03-01T09:00:00Z")),
            ("2027-03-01T09:00:00".into(), "2027-03-01T10:00:00".into(), "Europe/Stockholm".into())
        );
        // 31 October 2027, clocks go back at 03:00 CEST: 02:30 CEST to 02:00
        // CET ends "before" it starts by the clock, and 02:30 is twice.
        assert_eq!(
            event_times(&rules, at("2027-10-31T00:30:00Z"), at("2027-10-31T01:00:00Z")),
            ("2027-10-31T00:30:00".into(), "2027-10-31T01:00:00".into(), "UTC".into())
        );
        // A slot that starts in the repeated hour (its second time) too.
        assert_eq!(event_times(&rules, at("2027-10-31T01:15:00Z"), at("2027-10-31T02:15:00Z")).2, "UTC");
    }

    #[test]
    fn a_bookers_name_is_one_line() {
        assert_eq!(clean_name("  Dana\r\nVisit https://spam.example \t now "), "Dana Visit https://spam.example now");
        assert_eq!(clean_name(&"x".repeat(300)).len(), MAX_NAME);
    }
}
