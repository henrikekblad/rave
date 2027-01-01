//! The mails of a booking, from the calendar's organizer identity through
//! the owner's outbox (`calendar::scheduling::deliver`):
//!
//! - the address confirmation (someone with the link): a mail with the
//!   link that makes the booking count;
//! - the booking itself as an iTIP REQUEST (the booker's calendar adds it),
//!   with the cancel and move link for someone with the link; a move as the
//!   updated REQUEST; a cancellation as its CANCEL (iTIP's own planning,
//!   `scheduling::plan`, so the booker's calendar follows);
//! - a declined request: a mail of its own.
//!
//! What the booker gets is a [`Letter`]: plain text with an HTML part that
//! says the same (`multipart/alternative`; the iTIP mails add the calendar
//! part). What a booking's guests get stays plain text.
//!
//! Sending needs the owner's mail login: a session of theirs signed in now,
//! else the login Rave keeps for their background work. Without either,
//! invitations are held for their next sign-in (`scheduling::held`) and
//! plain mails wait in the outbox, which their next sign-in starts. Mails
//! are in English (as the invitations Rave sends); the calendar part makes
//! the booker's calendar show the time in their language and zone.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use rusqlite::Connection;

use rave_app::Services;
use crate::auth::session::SessionState;
use crate::calendar::scheduling::{self, Message, Object, deliver, own};
use crate::db;
use super::flow::FlowError;
use crate::letter::Letter;

/// How the owner's mail goes out for a request.
pub struct Sending {
    pub session: SessionState,
    /// A login that can send now (else plain mails wait, invitations are held).
    pub now: bool,
}

impl Sending {
    pub fn mode(&self) -> deliver::Mode {
        if self.now { deliver::Mode::Now } else { deliver::Mode::Hold { share: None } }
    }
}

/// The owner's way of sending: a live session of theirs on the configured
/// server, else their kept login, else none (`now: false`, a session that
/// only names them).
pub fn sending_for(services: &Services, owner_hash: &str, owner_login: &str) -> Sending {
    let config = &services.config;
    let configured = |host: &str, port: u16, tls: bool| config.is_configured_server(host, port, tls);
    let logins = &services.logins;
    let mut live: Vec<SessionState> = logins
        .signed_in(owner_hash)
        .into_iter()
        .filter(|s| !s.is_agent() && !s.is_external() && !s.password.is_empty() && configured(&s.imap_host, s.imap_port, s.imap_tls))
        .collect();
    live.sort_by_key(|s| std::cmp::Reverse(s.created_at));
    if let Some(s) = live.into_iter().next() {
        return Sending { session: s, now: true };
    }
    let kept = logins.kept_login(owner_hash).filter(|c| configured(&c.host, c.port, c.tls));
    let session = session_of(services, owner_hash, owner_login, kept.as_ref());
    Sending { now: kept.is_some(), session }
}

/// A session for the owner's mail: their kept login, or (none) only their name.
fn session_of(services: &Services, owner_hash: &str, owner_login: &str, creds: Option<&rave_mail::imap::client::ImapCredentials>) -> SessionState {
    let config = &services.config;
    SessionState {
        account_id: format!("booking:{owner_hash}"),
        email: creds.map_or_else(|| owner_login.to_string(), |c| c.email.clone()),
        password: creds.map(|c| c.password.clone()).unwrap_or_default(),
        user_hash: owner_hash.to_string(),
        imap_host: config.imap_host.clone().unwrap_or_default(),
        imap_port: config.imap_port,
        imap_tls: config.tls_enabled,
        smtp_host: config.smtp_host.clone().unwrap_or_default(),
        smtp_port: config.smtp_port,
        smtp_tls: config.tls_enabled,
        created_at: Utc::now().timestamp_millis(),
        last_accessed: std::time::Instant::now(),
        timeout_override: None,
        folder_key: [0u8; 32],
        auth_method: crate::auth::session::AuthMethod::Password,
        local_step_up: None,
        agent: None,
    }
}

/// `t` as the booker reads it: `Monday 1 March 2027, 09:00 (Europe/Stockholm)`.
pub fn when(t: DateTime<Utc>, end: DateTime<Utc>, zone: Tz) -> String {
    let (s, e) = (t.with_timezone(&zone), end.with_timezone(&zone));
    let same_day = s.date_naive() == e.date_naive();
    let end = if same_day { e.format("%H:%M").to_string() } else { e.format("%A %-d %B %Y, %H:%M").to_string() };
    format!("{}–{end} ({})", s.format("%A %-d %B %Y, %H:%M"), zone.name())
}

/// One plain-text mail into the owner's outbox, due now, from the
/// calendar's organizer identity. Returns the outbox entry's id.
pub fn plain(conn: &Connection, calendar: i64, owner_login: &str, to: &str, subject: &str, text: &str) -> Result<String, FlowError> {
    queue(conn, calendar, owner_login, to, subject, text, None)
}

/// [`plain`] for a [`Letter`]: its text with its HTML as the alternative.
pub fn letter(conn: &Connection, calendar: i64, owner_login: &str, to: &str, subject: &str, letter: &Letter) -> Result<String, FlowError> {
    queue(conn, calendar, owner_login, to, subject, &letter.text(), Some(&letter.html()))
}

fn queue(conn: &Connection, calendar: i64, owner_login: &str, to: &str, subject: &str, text: &str, html: Option<&str>) -> Result<String, FlowError> {
    let sender = organizer(conn, calendar, owner_login)?;
    let id = uuid::Uuid::new_v4().to_string();
    let due = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let to = [to.to_string()];
    db::outbox::enqueue(
        conn,
        &db::outbox::NewOutboxEntry {
            id: &id,
            draft_id: None,
            to_addrs: &to,
            cc_addrs: &[],
            bcc_addrs: &[],
            subject,
            text_body: text,
            html_body: html,
            in_reply_to: None,
            references_hdr: None,
            from_identity_id: sender.identity_id,
            pgp_json: None,
            send_after: &due,
            scheduled: false,
            calendar: None,
            agent_token: None,
            forwarded: None,
        },
    )?;
    Ok(id)
}

/// The calendar's organizer identity; a refusal (no identity sends as its
/// address) is an internal error of the booking, as the owner set it up.
pub(super) fn organizer(conn: &Connection, calendar: i64, owner_login: &str) -> Result<deliver::Sender, FlowError> {
    deliver::organizer_for(conn, calendar, owner_login).map_err(|e| FlowError::Db(format!("{e:?}")))
}

/// Starts the owner's outbox after plain mails were queued (when a login
/// can send now; else their next sign-in does).
pub async fn kick(services: &Services, sending: &Sending, ids: &[String]) {
    if !sending.now || ids.is_empty() || services.config.demo.mode {
        return;
    }
    services.outbox.ring(&sending.session);
    for id in ids {
        services
            .event_bus
            .publish(
                &sending.session.user_hash,
                rave_core::events::MailEvent::OutboxStateChanged { id: id.clone(), state: "scheduled".to_string(), fail_reason: None },
            )
            .await;
    }
}

/// The booking's event as its guests get it: (object, the owner's
/// addresses as organizer, calendar).
pub fn object_of(conn: &Connection, event_id: &str, owner_login: &str, sequence: Option<i64>) -> Result<Option<(Object, Vec<String>, i64)>, FlowError> {
    let Some(mut ev) = own::load_master(conn, event_id)? else { return Ok(None) };
    // A booking with guests (#330), or one booked at once to an address
    // nobody confirmed: the invitation names only the page, so the guests
    // (or whoever owns that address) get none of the booker's own words
    // (their name, answers or message), and a booking page cannot mail a
    // stranger someone's text.
    if let Some(page) = super::store::page_only(conn, event_id)? {
        ev.master.description = format!("Booked on the booking page \"{page}\".");
        ev.master.title = page;
    }
    let calendar = ev.calendar_id();
    let sender = organizer(conn, calendar, owner_login)?;
    let me = vec![sender.email.clone(), owner_login.to_lowercase()];
    let guests = ev.guests(&me);
    let text = own::render(&ev, &sender, &guests, sequence.unwrap_or(ev.sequence), Utc::now());
    Ok(Object::parse(&text, None).map(|o| (o, me, calendar)))
}

/// The text a booking's invitation carries: what, when, and the links;
/// with an HTML part that says the same, for the booker ([`Letter`]).
pub struct Words {
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
}

/// What a booking's iTIP mail says: its words, and on a booking with guests
/// (#330) the booker's address and what the guests' mail says, so they get
/// their own message without the booker's name or manage link.
pub struct Wording<'a> {
    pub words: Words,
    pub guests: Option<(&'a str, Words)>,
}

impl From<Words> for Wording<'_> {
    fn from(words: Words) -> Self {
        Wording { words, guests: None }
    }
}

/// Send iTIP messages of a booking (REQUEST or CANCEL) with the booking's
/// own words ([`Wording`]), as the calendar's organizer.
pub async fn send_itip(services: &Services, sending: &Sending, calendar: i64, messages: Vec<Message>, current: Option<Message>, target: &str, wording: Wording<'_>) -> deliver::Outcome {
    let Wording { words, guests } = wording;
    let worded = |m: &Message, to: Vec<String>, w: &Words| Message { to, subject: w.subject.clone(), text: w.text.clone(), html: w.html.clone(), ..m.clone() };
    let mut out = Vec::new();
    for m in &messages {
        match &guests {
            Some((booker, theirs)) => {
                let (mine, others): (Vec<String>, Vec<String>) = m.to.iter().cloned().partition(|a| a == booker);
                if !mine.is_empty() {
                    out.push(worded(m, mine, &words));
                }
                if !others.is_empty() {
                    out.push(worded(m, others, theirs));
                }
            }
            None => out.push(worded(m, m.to.clone(), &words)),
        }
    }
    let count = messages.iter().map(|m| m.to.len()).max().unwrap_or(0);
    // Held invitations are brought up to `current` with its words, which
    // are the booker's: with guests, none (a later message to the same
    // people supersedes what waits for them, `held::hold`).
    let current = if guests.is_some() { None } else { current.map(|c| worded(&c, c.to.clone(), &words)) };
    deliver::send(services, &sending.session, deliver::SendAs::Calendar(calendar), (out, current), count, target, &sending.mode()).await
}

/// The REQUEST for the booking's event as it is now (a new booking, or a
/// confirmed one).
pub fn request_now(obj: &Object, me: &[String]) -> Option<Message> {
    scheduling::current_request(obj, me, Utc::now())
}

/// The messages for a change of the event from `before` to `after`.
pub fn planned(before: Option<&Object>, after: Option<&Object>, me: &[String]) -> Vec<Message> {
    scheduling::plan(before, after, me, Utc::now())
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_read_in_the_bookers_zone() {
        let s = chrono::DateTime::parse_from_rfc3339("2027-03-01T08:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let e = s + chrono::Duration::minutes(45);
        assert_eq!(super::when(s, e, chrono_tz::Europe::Stockholm), "Monday 1 March 2027, 09:00–09:45 (Europe/Stockholm)");
        assert_eq!(super::when(s, e, chrono_tz::America::New_York), "Monday 1 March 2027, 03:00–03:45 (America/New_York)");
    }
}
