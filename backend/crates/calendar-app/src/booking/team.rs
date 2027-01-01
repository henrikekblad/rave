//! Booking pages for teams (#331): a free-times page hosted by its owner
//! and other users of this server ([`super::Team`]).
//!
//! - **Consent**: the owner invites a user by login; they are a host only
//!   once they accept in their own settings, choosing the calendar of
//!   theirs bookings go into and whether their other calendars block times
//!   (`booking_team_members`, server V030). Until then nothing of theirs is
//!   read. They leave, or the owner removes them, by deleting the row.
//! - **Free times**: every host's busy times are read in their own database
//!   ([`others_busy`], `busy::for_host`); only intervals leave it, so the
//!   owner and the visitor see free times, never a host's events. The
//!   page's own bookings count per host (`booking_hosts`, V182): a
//!   collective page offers a time when everyone is free, a round-robin one
//!   when anyone is ([`offered`]).
//! - **Round robin** ([`choose`]): among the hosts free at the time, the
//!   one with the fewest bookings on the page that hold a place, starting
//!   from [`FAIR_DAYS`] ago; then the one whose last booking is oldest;
//!   then by login.
//! - **Writing**: the booking's event (the booker's invitation) stays in
//!   the owner's page calendar, naming the hosts; every other host gets a
//!   copy in their chosen calendar ([`sync_copies`]), made and moved while
//!   they are still a host, removed with the booking.
//!
//! Host busy times are read before the owner's write transaction (another
//! database); the page's bookings are read in it, so two bookings on one
//! page never take one host twice.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::busy::{self, Interval};
use super::flow::{FlowError, Visit};
use super::slots::{self, Ask, Slot};
use super::{Team, store};
use crate::db::{self, DbError, DbResult};
use rave_app::Services;

/// Hosts one page may have beside its owner.
pub const MAX_HOSTS: i64 = 20;
/// Team pages one user may be invited to or host.
pub const MAX_TEAMS_PER_MEMBER: i64 = 50;
/// How far back round robin counts a host's bookings (days).
pub const FAIR_DAYS: i64 = 30;

type R<T> = Result<T, FlowError>;

// ---------------------------------------------------------------------------
// The server database: who was invited, who accepted
// ---------------------------------------------------------------------------

/// A user invited to host a page.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Member {
    pub page_slug: String,
    #[serde(skip)]
    pub owner_hash: String,
    pub owner_login: String,
    pub page_title: String,
    #[serde(skip)]
    pub member_hash: String,
    pub member_login: String,
    /// `invited` or `accepted`.
    pub status: String,
    /// The host's calendar bookings go into (theirs; only shown to them).
    pub calendar_id: Option<i64>,
    pub busy_all: bool,
    pub invited_at: i64,
    pub accepted_at: Option<i64>,
}

impl Member {
    pub fn accepted(&self) -> bool {
        self.status == "accepted" && self.calendar_id.is_some()
    }
}

const MEMBER_COLS: &str = "page_slug, owner_hash, owner_login, page_title, member_hash, member_login, status, calendar_id, busy_all, invited_at, accepted_at";

fn member_row(r: &rusqlite::Row) -> rusqlite::Result<Member> {
    Ok(Member {
        page_slug: r.get(0)?,
        owner_hash: r.get(1)?,
        owner_login: r.get(2)?,
        page_title: r.get(3)?,
        member_hash: r.get(4)?,
        member_login: r.get(5)?,
        status: r.get(6)?,
        calendar_id: r.get(7)?,
        busy_all: r.get::<_, i64>(8)? != 0,
        invited_at: r.get(9)?,
        accepted_at: r.get(10)?,
    })
}

/// Everyone invited to the owner's page, accepted or not.
pub fn members_of_page(conn: &Connection, slug: &str, owner_hash: &str) -> DbResult<Vec<Member>> {
    let mut st = conn.prepare(&format!("SELECT {MEMBER_COLS} FROM booking_team_members WHERE page_slug = ?1 AND owner_hash = ?2 ORDER BY member_login"))?;
    let rows = st.query_map(params![slug, owner_hash], member_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// The pages a user was invited to host.
pub fn teams_of_member(conn: &Connection, member_hash: &str) -> DbResult<Vec<Member>> {
    let mut st = conn.prepare(&format!("SELECT {MEMBER_COLS} FROM booking_team_members WHERE member_hash = ?1 ORDER BY invited_at DESC"))?;
    let rows = st.query_map([member_hash], member_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

pub enum Invited {
    New(Member),
    Exists(Member),
    /// The page has [`MAX_HOSTS`].
    TooMany,
    /// The user is on [`MAX_TEAMS_PER_MEMBER`] pages.
    MemberLimit,
}

/// Invite `m` (status `invited`), unless they already are.
pub fn invite(conn: &Connection, m: &Member) -> DbResult<Invited> {
    let tx = db::write_tx(conn)?;
    if let Some(old) = tx
        .query_row(&format!("SELECT {MEMBER_COLS} FROM booking_team_members WHERE page_slug = ?1 AND member_hash = ?2"), params![m.page_slug, m.member_hash], member_row)
        .optional()?
    {
        return Ok(Invited::Exists(old));
    }
    let on_page: i64 = tx.query_row("SELECT COUNT(*) FROM booking_team_members WHERE page_slug = ?1", [&m.page_slug], |r| r.get(0))?;
    if on_page >= MAX_HOSTS {
        return Ok(Invited::TooMany);
    }
    let theirs: i64 = tx.query_row("SELECT COUNT(*) FROM booking_team_members WHERE member_hash = ?1", [&m.member_hash], |r| r.get(0))?;
    if theirs >= MAX_TEAMS_PER_MEMBER {
        return Ok(Invited::MemberLimit);
    }
    tx.execute(
        "INSERT INTO booking_team_members (page_slug, owner_hash, owner_login, page_title, member_hash, member_login, status, busy_all, invited_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'invited', 1, ?7)",
        params![m.page_slug, m.owner_hash, m.owner_login, m.page_title, m.member_hash, m.member_login, m.invited_at],
    )?;
    tx.commit()?;
    Ok(Invited::New(Member { status: "invited".into(), calendar_id: None, busy_all: true, accepted_at: None, ..m.clone() }))
}

/// The invited user accepts (or changes their calendar): only their own row.
pub fn accept(conn: &Connection, slug: &str, member_hash: &str, calendar_id: i64, busy_all: bool, now: i64) -> DbResult<Option<Member>> {
    let n = conn.execute(
        "UPDATE booking_team_members SET status = 'accepted', calendar_id = ?3, busy_all = ?4, accepted_at = COALESCE(accepted_at, ?5)
         WHERE page_slug = ?1 AND member_hash = ?2",
        params![slug, member_hash, calendar_id, busy_all as i64, now],
    )?;
    if n == 0 {
        return Ok(None);
    }
    conn.query_row(&format!("SELECT {MEMBER_COLS} FROM booking_team_members WHERE page_slug = ?1 AND member_hash = ?2"), params![slug, member_hash], member_row)
        .optional()
        .map_err(DbError::from)
}

/// The user declines or leaves.
pub fn leave(conn: &Connection, slug: &str, member_hash: &str) -> DbResult<bool> {
    Ok(conn.execute("DELETE FROM booking_team_members WHERE page_slug = ?1 AND member_hash = ?2", params![slug, member_hash])? > 0)
}

/// The owner takes a host (or an invitation) off their page.
pub fn remove(conn: &Connection, slug: &str, owner_hash: &str, member_login: &str) -> DbResult<bool> {
    Ok(conn.execute(
        "DELETE FROM booking_team_members WHERE page_slug = ?1 AND owner_hash = ?2 AND rave_lower(member_login) = rave_lower(?3)",
        params![slug, owner_hash, member_login.trim()],
    )? > 0)
}

/// The page was deleted: its team goes.
pub fn remove_page(conn: &Connection, slug: &str, owner_hash: &str) -> DbResult<()> {
    conn.execute("DELETE FROM booking_team_members WHERE page_slug = ?1 AND owner_hash = ?2", params![slug, owner_hash]).map(|_| ()).map_err(DbError::from)
}

/// The page's title changed: the hosts' lists follow.
pub fn retitle(conn: &Connection, slug: &str, owner_hash: &str, title: &str) -> DbResult<()> {
    conn.execute("UPDATE booking_team_members SET page_title = ?3 WHERE page_slug = ?1 AND owner_hash = ?2", params![slug, owner_hash, title])
        .map(|_| ())
        .map_err(DbError::from)
}

// ---------------------------------------------------------------------------
// The owner's database: which hosts a booking went to
// ---------------------------------------------------------------------------

/// A host of a team page (the owner among them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub hash: String,
    pub login: String,
    /// Their calendar bookings go into (in their database).
    pub calendar_id: i64,
}

/// A booking's host as stored, with its copy of the booking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRow {
    pub host_hash: String,
    pub host_login: String,
    pub calendar_id: i64,
    pub event_id: Option<String>,
}

pub fn hosts_of(conn: &Connection, booking: &str) -> DbResult<Vec<HostRow>> {
    let mut st = conn.prepare("SELECT host_hash, host_login, calendar_id, event_id FROM booking_hosts WHERE booking_id = ?1 ORDER BY created_at, host_login")?;
    let rows = st.query_map([booking], |r| Ok(HostRow { host_hash: r.get(0)?, host_login: r.get(1)?, calendar_id: r.get(2)?, event_id: r.get(3)? }))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// The booking goes to `hosts`: rows of hosts no longer among them go and
/// are returned (their copies to remove), rows of hosts kept stay.
pub fn set_hosts(conn: &Connection, booking: &str, hosts: &[Host], now: i64) -> DbResult<Vec<HostRow>> {
    let before = hosts_of(conn, booking)?;
    let mut removed = Vec::new();
    for r in before.iter().filter(|r| !hosts.iter().any(|h| h.hash == r.host_hash)) {
        conn.execute("DELETE FROM booking_hosts WHERE booking_id = ?1 AND host_hash = ?2", params![booking, r.host_hash])?;
        removed.push(r.clone());
    }
    for h in hosts.iter().filter(|h| !before.iter().any(|r| r.host_hash == h.hash)) {
        conn.execute(
            "INSERT INTO booking_hosts (booking_id, host_hash, host_login, calendar_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![booking, h.hash, h.login, h.calendar_id, now],
        )?;
    }
    Ok(removed)
}

/// Notes the host's copy of the booking (`None`: it was removed).
pub fn set_copy(conn: &Connection, booking: &str, host_hash: &str, event: Option<&str>) -> DbResult<()> {
    conn.execute("UPDATE booking_hosts SET event_id = ?3 WHERE booking_id = ?1 AND host_hash = ?2", params![booking, host_hash, event])
        .map(|_| ())
        .map_err(DbError::from)
}

/// Places held on the page overlapping `[from, to)` at `now`, with the host
/// each went to (`None`: a booking from before the page had a team, the
/// owner's). A booking with several hosts is listed once per host.
pub fn held_by_host(conn: &Connection, page: i64, from: i64, to: i64, now: i64) -> DbResult<Vec<(Option<String>, Interval)>> {
    let mut st = conn.prepare(&format!(
        "SELECT b.start_at, b.end_at, h.host_hash FROM bookings b LEFT JOIN booking_hosts h ON h.booking_id = b.id
         WHERE b.page_id = ?1 AND b.start_at < ?3 AND b.end_at > ?2
           AND b.status IN {} AND (b.status != 'unverified' OR b.hold_until > ?4)",
        store::HOLDING
    ))?;
    let rows = st.query_map(params![page, from, to, now], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (s, e, h) = row?;
        if let (Some(s), Some(e)) = (DateTime::from_timestamp(s, 0), DateTime::from_timestamp(e, 0)) {
            out.push((h, (s, e)));
        }
    }
    Ok(out)
}

/// Per host: the page's bookings that hold a place starting from `since`,
/// and when the last of those was made.
pub fn counts(conn: &Connection, page: i64, since: i64, now: i64) -> DbResult<HashMap<String, (i64, i64)>> {
    let mut st = conn.prepare(&format!(
        "SELECT h.host_hash, COUNT(*), MAX(b.created_at) FROM bookings b JOIN booking_hosts h ON h.booking_id = b.id
         WHERE b.page_id = ?1 AND b.start_at >= ?2 AND b.status IN {} AND (b.status != 'unverified' OR b.hold_until > ?3)
         GROUP BY h.host_hash",
        store::HOLDING
    ))?;
    let rows = st.query_map(params![page, since, now], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

// ---------------------------------------------------------------------------
// Free times and the choice of host (pure)
// ---------------------------------------------------------------------------

/// A host and the times they are busy (their calendars and the page's
/// bookings that went to them).
#[derive(Debug, Clone)]
pub struct HostBusy {
    pub host: Host,
    pub busy: Vec<Interval>,
}

fn union_slots(mut all: Vec<Slot>) -> Vec<Slot> {
    all.sort_by_key(|s| (s.start, s.end));
    all.dedup_by_key(|s| s.start);
    all
}

/// The times a team page offers: when every host is free (collective), or
/// when any host is (round robin). `ask.busy` is not used: each host's is.
pub fn offered(team: Team, ask: &Ask, hosts: &[HostBusy]) -> Vec<Slot> {
    match team {
        Team::RoundRobin => union_slots(hosts.iter().flat_map(|h| slots::offered(&Ask { busy: &h.busy, ..*ask })).collect()),
        Team::Collective | Team::None => {
            let all: Vec<Interval> = hosts.iter().flat_map(|h| h.busy.iter().copied()).collect();
            slots::offered(&Ask { busy: &all, ..*ask })
        }
    }
}

/// The slot at `start` and the hosts a booking there goes to, or `None`
/// when it is not free: every host (collective), or one of those free then
/// (round robin): `prefer` if free (a booking keeps its host when moved),
/// else the one with the fewest bookings ([`counts`]), then the one whose
/// last booking is oldest, then by login.
pub fn choose(team: Team, ask: &Ask, hosts: &[HostBusy], start: DateTime<Utc>, counts: &HashMap<String, (i64, i64)>, prefer: Option<&str>) -> Option<(Slot, Vec<Host>)> {
    match team {
        Team::RoundRobin => {
            let free: Vec<(&HostBusy, Slot)> = hosts.iter().filter_map(|h| slots::slot_at(&Ask { busy: &h.busy, ..*ask }, start).map(|s| (h, s))).collect();
            let pick = free.iter().find(|(h, _)| prefer == Some(h.host.hash.as_str())).or_else(|| {
                free.iter().min_by(|(a, _), (b, _)| {
                    let key = |h: &HostBusy| counts.get(&h.host.hash).copied().unwrap_or((0, 0));
                    key(a).cmp(&key(b)).then_with(|| a.host.login.cmp(&b.host.login))
                })
            })?;
            Some((pick.1.clone(), vec![pick.0.host.clone()]))
        }
        Team::Collective | Team::None => {
            let all: Vec<Interval> = hosts.iter().flat_map(|h| h.busy.iter().copied()).collect();
            let slot = slots::slot_at(&Ask { busy: &all, ..*ask }, start)?;
            Some((slot, hosts.iter().map(|h| h.host.clone()).collect()))
        }
    }
}

/// Everyone's busy times for the page around `[from, to)`: the owner's
/// (read here, in their database) and the page's held bookings, added to
/// `others` (read before, in the hosts' databases). A held booking of a
/// host no longer on the page blocks nobody.
pub fn with_owner(conn: &Connection, visit: &Visit, others: &[HostBusy], from: DateTime<Utc>, to: DateTime<Utc>, now: i64) -> DbResult<Vec<HostBusy>> {
    let page = &visit.page;
    let owner = Host { hash: visit.owner_hash.clone(), login: visit.owner_login.to_lowercase(), calendar_id: page.calendar_id };
    let mut all = vec![HostBusy { busy: busy::for_team_owner(conn, page.calendar_id, &page.rules.busy_calendars, from, to)?, host: owner }];
    all.extend(others.iter().filter(|h| h.host.hash != visit.owner_hash).cloned());
    for (host, span) in held_by_host(conn, page.id, from.timestamp(), to.timestamp(), now)? {
        let h = host.unwrap_or_else(|| visit.owner_hash.clone());
        if let Some(hb) = all.iter_mut().find(|x| x.host.hash == h) {
            hb.busy.push(span);
        }
    }
    Ok(all)
}

// ---------------------------------------------------------------------------
// Reading the hosts, writing their copies
// ---------------------------------------------------------------------------

async fn server<T: Send + 'static>(services: &Services, f: impl FnOnce(&Connection) -> DbResult<T> + Send + 'static) -> R<T> {
    db::server::with_server_db(&services.server_db, f).await.map_err(FlowError::from)
}

/// The page's hosts who accepted and can be reached now (active, with a
/// database), without the owner.
pub async fn accepted(services: &Services, visit: &Visit) -> R<Vec<Member>> {
    let (slug, owner) = (visit.page.slug.clone(), visit.owner_hash.clone());
    let members = server(services, move |c| members_of_page(c, &slug, &owner)).await?;
    let env = crate::calendar::sharing::Env::of(services);
    let mut out = Vec::new();
    for m in members.into_iter().filter(|m| m.accepted() && m.member_hash != visit.owner_hash) {
        if crate::calendar::sharing::owner_usable(&env, &m.member_hash).await {
            out.push(m);
        }
    }
    Ok(out)
}

/// The other hosts' busy times around `[from, to)`, each read in their own
/// database; `ignore`: per host, events not counted (a moved booking's
/// copy). A host whose chosen calendar is gone hosts nothing until they
/// choose another.
pub async fn others_busy(services: &Services, visit: &Visit, from: DateTime<Utc>, to: DateTime<Utc>, ignore: &HashMap<String, Vec<String>>) -> R<Vec<HostBusy>> {
    if visit.page.rules.team == Team::None || visit.page.mode != super::Mode::Free {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for m in accepted(services, visit).await? {
        let Some(cal) = m.calendar_id else { continue };
        let (all, skip) = (m.busy_all, ignore.get(&m.member_hash).cloned().unwrap_or_default());
        let busy = db::pool::with_user_db(&services.db_pool_manager, &m.member_hash, move |c| {
            if !store::own_calendar(c, cal)? {
                return Ok::<_, DbError>(None);
            }
            busy::for_host(c, cal, all, &skip, from, to).map(Some)
        })
        .await
        .map_err(FlowError::from)?;
        if let Some(busy) = busy {
            out.push(HostBusy { host: Host { hash: m.member_hash.clone(), login: m.member_login.clone(), calendar_id: cal }, busy });
        }
    }
    Ok(out)
}

/// The copies of a booking in its other hosts' calendars, per host (what a
/// move does not count as busy).
pub async fn copies_of(services: &Services, visit: &Visit, booking: &str) -> R<HashMap<String, Vec<String>>> {
    let id = booking.to_string();
    let rows = db::pool::with_user_db(&services.db_pool_manager, &visit.owner_hash, move |c| hosts_of(c, &id)).await.map_err(FlowError::from)?;
    Ok(rows.into_iter().filter_map(|r| r.event_id.map(|e| (r.host_hash, vec![e]))).collect())
}

/// Bring the booking's copies in its other hosts' calendars up to date: a
/// pending or confirmed booking has one in each host's calendar (made or
/// moved while they are still a host), any other has none. `removed`: hosts
/// the booking no longer goes to (their copies go). Failures are logged:
/// the booking itself stands.
pub async fn sync_copies(services: &Services, visit: &Visit, booking: &str, removed: Vec<HostRow>) {
    let (id, page, login) = (booking.to_string(), visit.page.clone(), visit.owner_login.clone());
    let read = db::pool::with_user_db(&services.db_pool_manager, &visit.owner_hash, move |c| {
        let Some(b) = store::booking(c, &id)? else { return Ok::<_, DbError>(None) };
        let organizer = super::mail::organizer(c, page.calendar_id, &login).map(|s| s.email).unwrap_or(login);
        Ok(Some((b, hosts_of(c, &id)?, organizer)))
    })
    .await;
    let (b, rows, organizer) = match read {
        Ok(Some(x)) => x,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!(error = %e, "Booking: reading a team booking's hosts failed");
            return;
        }
    };
    let live = matches!(b.status.as_str(), "pending" | "confirmed");
    let members: Vec<String> = accepted(services, visit).await.unwrap_or_default().into_iter().map(|m| m.member_hash).collect();
    for r in removed {
        if let Some(ev) = r.event_id {
            remove_copy(services, &r.host_hash, r.calendar_id, ev).await;
        }
    }
    let (start_time, end_time, time_zone) = super::flow::event_times(&visit.page.rules, b.start(), b.end());
    for r in rows.into_iter().filter(|r| r.host_hash != visit.owner_hash) {
        let copy = if !live {
            if let Some(ev) = r.event_id.clone() {
                remove_copy(services, &r.host_hash, r.calendar_id, ev).await;
            }
            None
        } else if members.contains(&r.host_hash) {
            let ev = db::calendar::CreateEvent {
                title: format!("{}: {}", visit.page.title, b.name),
                description: copy_text(&visit.page.title, &visit.owner_login, &b),
                location: String::new(),
                start_time: start_time.clone(),
                end_time: end_time.clone(),
                all_day: false,
                recurrence_rule: None,
                attendees: "[]".into(),
                organizer: organizer.clone(),
                status: if b.status == "confirmed" { "confirmed" } else { "tentative" }.to_string(),
                source: busy::EVENT_SOURCE.to_string(),
                source_uid: None,
                source_message_uid: None,
                source_message_folder: None,
                meeting_url: None,
                color: None,
                reminder_minutes: None,
                time_zone: Some(time_zone.clone()),
            };
            match write_copy(services, &r, ev).await {
                Ok(id) => id,
                Err(e) => {
                    tracing::warn!(error = %e, "Booking: writing a team booking into a host's calendar failed");
                    r.event_id.clone()
                }
            }
        } else {
            // No longer a host: their calendar is not written to any more.
            r.event_id.clone()
        };
        if copy != r.event_id {
            let (id, host, c2) = (b.id.clone(), r.host_hash.clone(), copy.clone());
            if let Err(e) = db::pool::with_user_db(&services.db_pool_manager, &visit.owner_hash, move |c| set_copy(c, &id, &host, c2.as_deref())).await {
                tracing::warn!(error = %e, "Booking: noting a host's copy failed");
            }
        }
    }
}

/// What a host's copy says: who booked, on whose page, and as the
/// booking's own event the policy accepted, the answers and the message.
fn copy_text(title: &str, owner_login: &str, b: &store::Booking) -> String {
    let mut t = format!("Booked by {} <{}> on the booking page \"{}\" of {}.", b.name, b.email, title, owner_login);
    t.push_str(&super::flow::booker_text(b));
    t
}

/// Make or move the host's copy; its id (`None`: their calendar is gone).
async fn write_copy(services: &Services, r: &HostRow, ev: db::calendar::CreateEvent) -> Result<Option<String>, String> {
    let (cal, existing, login) = (r.calendar_id, r.event_id.clone(), r.host_login.clone());
    let written = db::pool::with_user_db(&services.db_pool_manager, &r.host_hash, move |c| {
        db::write_atomic(c, |c| {
            if let Some(id) = existing.filter(|e| store::event_exists(c, e).unwrap_or(false)) {
                let change = db::calendar::UpdateEvent {
                    title: Some(ev.title.clone()),
                    description: Some(ev.description.clone()),
                    start_time: Some(ev.start_time.clone()),
                    end_time: Some(ev.end_time.clone()),
                    time_zone: ev.time_zone.clone(),
                    status: Some(ev.status.clone()),
                    ..Default::default()
                };
                db::calendar::update_event(c, &id, &change)?;
                return Ok::<_, DbError>(Some(id));
            }
            if !store::own_calendar(c, cal)? {
                return Ok(None);
            }
            let made = db::calendar::create_event_in(c, &ev, Some(cal))?;
            db::calendar::mark_created(c, &made.id, &login)?;
            Ok(Some(made.id))
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    crate::calendar::notify(services, &r.host_hash, Some(cal), None).await;
    Ok(written)
}

async fn remove_copy(services: &Services, host: &str, calendar: i64, event: String) {
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), host).await {
        return;
    }
    let done = db::pool::with_user_db(&services.db_pool_manager, host, move |c| db::calendar::delete_event(c, &event).map(|_| ())).await;
    match done {
        Ok(()) => crate::calendar::notify(services, host, Some(calendar), None).await,
        Err(e) => tracing::warn!(error = %e, "Booking: removing a team booking from a host's calendar failed"),
    }
}

#[cfg(test)]
#[path = "team_tests.rs"]
mod tests;
