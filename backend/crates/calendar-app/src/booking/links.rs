//! Read-only share links to a calendar (#263): `/c/<token>` shows it in
//! the browser and `/api/public/calendar/<token>/calendar.ics` is the same
//! as a feed calendar apps subscribe to. Each link has a level:
//!
//! - `busy`: when the calendar is busy, nothing else (`calendar::freebusy`:
//!   merged blocks, no titles; cancelled and free events left out);
//! - `titles`: each event's times and title;
//! - `full`: also its place, notes and meeting link. Guests are never shown.
//!
//! A booking's event (`busy::EVENT_SOURCE`) is titled with the booker's
//! name and has their address, answers and message in its notes: below
//! `full` it shows as its page's title, and the booker's address and the
//! answers to the page's questions are never shown.
//!
//! A feed covers 30 days back and a year ahead; repeating events are listed
//! per occurrence. A link answers while it exists, its calendar exists, its
//! owner is active and public pages are on (`CALENDAR_PUBLIC_PAGES`, never in
//! the demo); deleting it revokes it at once.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde::Serialize;

use super::store::{self, CalendarLink};
use crate::calendar::freebusy;
use crate::calendar::ical_edit as ie;
use crate::db;
use crate::db::{DbError, DbResult};

/// The levels a link can have.
pub const LEVELS: [&str; 3] = ["busy", "titles", "full"];

/// One event (or busy block) as a link shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shown {
    /// An instant (`…Z`), or a date for an all-day event.
    pub start: String,
    /// Exclusive: the instant it ends, or the day after an all-day event's last.
    pub end: String,
    pub all_day: bool,
    /// `busy` or `tentative` (busy links), else the event's status.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting_url: Option<String>,
    /// A stable key per event (not its id), for the feed's UIDs.
    #[serde(skip)]
    pub key: String,
}

fn hash_key(token: &str, s: &str) -> String {
    super::token_hash(&format!("{token}\n{s}"))[..24].to_string()
}

fn utc(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// What `link` shows of its calendar in `[from, to)`, in the owner's database.
pub fn shown(conn: &Connection, link: &CalendarLink, from: DateTime<Utc>, to: DateTime<Utc>) -> DbResult<Vec<Shown>> {
    let (from, to) = freebusy::clamp_range(from, to).unwrap_or((from, from));
    if link.level == "busy" {
        return Ok(freebusy::busy_in(conn, &[link.calendar_id], from, to)?
            .into_iter()
            .map(|p| {
                let (start, end, all_day) = match p.days {
                    Some((a, b)) => (a.format("%Y-%m-%d").to_string(), b.format("%Y-%m-%d").to_string(), true),
                    None => (utc(p.start), utc(p.end), false),
                };
                let key = hash_key(&link.token, &format!("busy|{start}"));
                Shown { start, end, all_day, status: if p.kind == freebusy::Kind::Tentative { "tentative" } else { "busy" }.into(), title: None, location: None, description: None, meeting_url: None, key }
            })
            .collect());
    }
    let full = link.level == "full";
    let zone = freebusy::owner_zone(conn);
    let fmt = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let (lo, hi) = (fmt(from - Duration::days(2)), fmt(to + Duration::days(2)));
    let mut out = Vec::new();
    let events = db::calendar::list_events_in(conn, &lo, &hi, Some(&[link.calendar_id]))?;
    let booked = booked_by(conn, events.iter().filter(|e| e.source == super::busy::EVENT_SOURCE).map(|e| e.id.as_str()))?;
    for e in events {
        if e.status.eq_ignore_ascii_case("cancelled") {
            continue;
        }
        let (start, end, all_day, s_inst, e_inst) = if e.all_day {
            let Some((s, _)) = db::calendar::parse_stored_time(&e.start_time) else { continue };
            let first = s.date();
            let after: NaiveDate = rave_calendar::ical_map::all_day_last(first, &e.end_time).succ_opt().unwrap_or(first);
            let mid = |d: NaiveDate| crate::booking::slots::local(zone, d, 0);
            let (Some(a), Some(b)) = (mid(first), mid(after)) else { continue };
            (first.format("%Y-%m-%d").to_string(), after.format("%Y-%m-%d").to_string(), true, a, b)
        } else {
            let z = e.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(zone);
            let (Some(s), Some(x)) = (rave_calendar::free_time::parse_time(&e.start_time, z), rave_calendar::free_time::parse_time(&e.end_time, z)) else { continue };
            (utc(s), utc(x), false, s, x)
        };
        if e_inst <= from || s_inst >= to {
            continue;
        }
        let key = hash_key(&link.token, &format!("{}|{}", e.id, e.recurrence_id.as_deref().unwrap_or(&start)));
        let (mut title, mut description) = (e.title.clone(), e.description.clone());
        if e.source == super::busy::EVENT_SOURCE {
            let found = booked.get(&e.id).cloned();
            if found.is_none() {
                // A team host's copy (#331), whose booking is in the page
                // owner's database, or a booking of a page since deleted:
                // its answers (#330) cannot be told from the message, so
                // only who booked on which page shows.
                description = description.split("\n\n").next().unwrap_or_default().to_string();
            }
            let (email, page, answers) = found.unwrap_or_default();
            let named = without_addresses(&title, email.as_deref());
            let named = named.trim().trim_end_matches(':').trim();
            title = match (&page, full) {
                // The booker's name shows only in full, and never an address
                // (a signed-in booker without a name is named by their login).
                (_, true) if !named.is_empty() && Some(named) != page.as_deref() => named.to_string(),
                (Some(p), _) => p.clone(),
                (None, _) => "Booked".to_string(),
            };
            // The answers to the page's questions (#330) are for the owner
            // and the hosts only, as the booker's address is.
            if let Some(a) = answers.filter(|a| !a.is_empty()) {
                description = description.replace(&format!("\n\n{a}"), "").replace(&a, "");
            }
            description = without_addresses(&without_logins(&description), email.as_deref());
        }
        out.push(Shown {
            start,
            end,
            all_day,
            status: e.status.to_lowercase(),
            title: Some(if title.trim().is_empty() { "(No title)".to_string() } else { title }),
            location: full.then(|| e.location.clone()).filter(|l| !l.trim().is_empty()),
            description: full.then_some(description).filter(|d| !d.trim().is_empty()),
            meeting_url: if full { e.meeting_url.clone() } else { None },
            key,
        });
    }
    out.sort_by(|a, b| (&a.start, &a.end).cmp(&(&b.start, &b.end)));
    Ok(out)
}

/// A booking's booker address, its page's title (`None` when gone) and its
/// answers as its notes show them.
type BookedBy = (Option<String>, Option<String>, Option<String>);

/// The booker's address and the page's title of the booking each of the
/// events is, in one query (an event whose booking is gone is not in it).
fn booked_by<'a>(conn: &Connection, events: impl Iterator<Item = &'a str>) -> DbResult<std::collections::HashMap<String, BookedBy>> {
    let mut ids: Vec<&str> = events.collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(Default::default());
    }
    let ids = serde_json::to_string(&ids)?;
    let mut st = conn
        .prepare("SELECT b.event_id, b.email, p.title, b.answers FROM bookings b LEFT JOIN booking_pages p ON p.id = b.page_id WHERE b.event_id IN (SELECT value FROM json_each(?1))")?;
    let rows = st.query_map([ids], |r| {
        let answers: Vec<super::questions::Answer> = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
        Ok((r.get::<_, String>(0)?, (Some(r.get::<_, String>(1)?), r.get::<_, Option<String>>(2)?, Some(super::questions::render(&answers)))))
    })?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// A booking's notes without the logins of this Rave's users in their
/// first paragraph (what `flow::event_text` and `team::copy_text` write):
/// a team's "Hosts: …" line, and the page owner's login that ends a host's
/// copy's first line (`… on the booking page "Sauna" of owner@…`).
fn without_logins(text: &str) -> String {
    let (head, rest) = match text.split_once("\n\n") {
        Some((h, r)) => (h, Some(r)),
        None => (text, None),
    };
    let mut lines = Vec::new();
    for line in head.lines() {
        if line.starts_with("Hosts: ") {
            continue;
        }
        let found = if line.starts_with("Booked by ") { line.rfind("\" of ") } else { None };
        let owner = found.filter(|&at| {
            let login = &line[at + 5..];
            login.ends_with('.') && login.contains('@') && !login.contains(char::is_whitespace)
        });
        lines.push(match owner {
            Some(at) => format!("{}\".", &line[..at]),
            None => line.to_string(),
        });
    }
    let mut out = lines.join("\n");
    if let Some(r) = rest {
        out.push_str("\n\n");
        out.push_str(r);
    }
    out
}

/// A booking's notes without the booker's address: `email` wherever it is,
/// and any `<…@…>` (as "Booked by Name <address>" writes it).
fn without_addresses(text: &str, email: Option<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        match rest[open..].find('>') {
            Some(close) if rest[open..open + close].contains('@') => {
                out.push_str(rest[..open].trim_end_matches(' '));
                rest = &rest[open + close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    match email.filter(|e| !e.is_empty()) {
        Some(e) => {
            let lower = out.to_ascii_lowercase();
            let mut clean = String::with_capacity(out.len());
            let mut at = 0;
            while let Some(i) = lower[at..].find(e) {
                clean.push_str(&out[at..at + i]);
                at += i + e.len();
            }
            clean.push_str(&out[at..]);
            clean
        }
        None => out,
    }
}

/// The feed of a link: a VCALENDAR with one VEVENT per event or block.
pub fn ics(name: &str, shown: &[Shown], now: DateTime<Utc>) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Rave//Booking//EN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        format!("X-WR-CALNAME:{}", ie::escape_text(name)),
        "REFRESH-INTERVAL;VALUE=DURATION:PT1H".to_string(),
    ];
    let stamp = ie::stamp(now);
    let dt = |prop: &str, v: &str, all_day: bool| {
        if all_day {
            format!("{prop};VALUE=DATE:{}", v.replace('-', ""))
        } else {
            format!("{prop}:{}", v.replace(['-', ':'], ""))
        }
    };
    for s in shown {
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}@rave", s.key));
        lines.push(format!("DTSTAMP:{stamp}"));
        lines.push(dt("DTSTART", &s.start, s.all_day));
        lines.push(dt("DTEND", &s.end, s.all_day));
        let summary = match (&s.title, s.status.as_str()) {
            (Some(t), _) => t.clone(),
            (None, "tentative") => "Tentative".to_string(),
            (None, _) => "Busy".to_string(),
        };
        lines.push(format!("SUMMARY:{}", ie::escape_text(&summary)));
        if s.status == "tentative" {
            lines.push("STATUS:TENTATIVE".into());
        }
        if let Some(l) = &s.location {
            lines.push(format!("LOCATION:{}", ie::escape_text(l)));
        }
        if let Some(d) = &s.description {
            lines.push(format!("DESCRIPTION:{}", ie::escape_text(d)));
        }
        if let Some(u) = s.meeting_url.as_deref().and_then(|u| crate::calendar::safe_link(u, false)) {
            lines.push(format!("URL:{u}"));
        }
        lines.push("TRANSP:OPAQUE".into());
        lines.push("END:VEVENT".into());
    }
    lines.push("END:VCALENDAR".into());
    let mut out: String = lines.iter().map(|l| ie::fold(l, "\r\n")).collect::<Vec<_>>().join("\r\n");
    out.push_str("\r\n");
    out
}

/// A link reached from its token: the owner, the link, its calendar's name
/// and the owner's zone.
pub struct Reached {
    pub owner_hash: String,
    pub link: CalendarLink,
    pub name: String,
    pub time_zone: String,
}

/// The link with this token while it answers (see the module); anything
/// else is `None`, answered as the one 404.
pub async fn resolve(services: &rave_app::Services, token: &str) -> Option<Reached> {
    if !services.config.calendar_public_pages_on() || !super::token_shape_ok(token, super::LINK_LEN) {
        return None;
    }
    let t = token.to_string();
    let (owner_hash, _) = db::server::with_server_db(&services.server_db, move |c| store::owner_of(c, &t, "calendar")).await.ok()??;
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), &owner_hash).await {
        return None;
    }
    let t = token.to_string();
    let found = db::pool::with_user_db(&services.db_pool_manager, &owner_hash, move |c| {
        let Some(link) = store::link_by_token(c, &t)? else { return Ok::<_, String>(None) };
        let name = store::calendar_name(c, link.calendar_id)?.unwrap_or_default();
        let zone = freebusy::owner_zone(c).name().to_string();
        let _ = store::touch_link(c, link.id, Utc::now().timestamp());
        Ok(Some((link, name, zone)))
    })
    .await
    .ok()?;
    match found {
        Some((link, name, time_zone)) => Some(Reached { owner_hash, link, name, time_zone }),
        None => {
            let (t, o) = (token.to_string(), owner_hash.clone());
            let _ = db::server::with_server_db(&services.server_db, move |c| store::remove_address(c, &t, &o)).await;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bookers_address_is_left_out() {
        let d = "Booked by Dana <dana@example.org> on the booking page \"Sauna\".\n\nCall DANA@example.org if late; 2 < 3 > 1";
        assert_eq!(without_addresses(d, Some("dana@example.org")), "Booked by Dana on the booking page \"Sauna\".\n\nCall  if late; 2 < 3 > 1");
        assert_eq!(without_addresses("<a@b> x", None), " x");
    }

    #[test]
    fn hosts_and_the_page_owner_are_left_out() {
        let owner = "Booked by Dana <dana@example.org> on the booking page \"Sauna\".\nHosts: alice@example.com, bob@example.com.\nAccepted \"Terms\" (https://example.com/t) at 2027-03-01T08:00:00Z.\n\nHosts: as the booker wrote it";
        assert_eq!(
            without_addresses(&without_logins(owner), Some("dana@example.org")),
            "Booked by Dana on the booking page \"Sauna\".\nAccepted \"Terms\" (https://example.com/t) at 2027-03-01T08:00:00Z.\n\nHosts: as the booker wrote it"
        );
        let copy = "Booked by Dana <dana@example.org> on the booking page \"Sauna \" of x\" of alice@example.com.";
        assert_eq!(without_addresses(&without_logins(copy), None), "Booked by Dana on the booking page \"Sauna \" of x\".");
        assert_eq!(without_logins("Lunch \" of bob@example.com."), "Lunch \" of bob@example.com.", "only a booking's first line");
    }

    #[test]
    fn the_feed_is_valid_icalendar_with_only_what_the_level_shows() {
        let s = vec![
            Shown { start: "2027-03-01T08:00:00Z".into(), end: "2027-03-01T09:00:00Z".into(), all_day: false, status: "busy".into(), title: None, location: None, description: None, meeting_url: None, key: "k1".into() },
            Shown { start: "2027-03-02".into(), end: "2027-03-03".into(), all_day: true, status: "confirmed".into(), title: Some("Trip, with; commas".into()), location: None, description: None, meeting_url: None, key: "k2".into() },
        ];
        let text = ics("Family", &s, DateTime::parse_from_rfc3339("2027-02-01T00:00:00Z").unwrap().with_timezone(&Utc));
        assert!(text.contains("DTSTART:20270301T080000Z\r\n"), "{text}");
        assert!(text.contains("SUMMARY:Busy\r\n"));
        assert!(text.contains("DTSTART;VALUE=DATE:20270302\r\nDTEND;VALUE=DATE:20270303\r\n"));
        assert!(text.contains("SUMMARY:Trip\\, with\\; commas\r\n"));
        assert!(!text.contains("ATTENDEE") && !text.contains("ORGANIZER"));
        assert!(rave_calendar::feed::parse_feed(&text, Utc::now(), None).is_ok());
    }
}
