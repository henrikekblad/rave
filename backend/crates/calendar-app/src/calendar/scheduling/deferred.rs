//! Updates held back while a meeting is being dragged (#270).
//!
//! Moving or resizing a meeting in the calendar by dragging it is often a
//! few changes in a row (a bit later, no, back a little). Each would mail
//! its guests an update; instead the web asks for the update to be held
//! back (`PUT /api/calendar/events/{id}?defer=true`):
//!
//! - **Storage**: the update is an ordinary outbox entry (state
//!   `scheduled`) due [`DEFER_SECS`] after the change, and its `itip_log`
//!   row (`queued`) carries a `baseline` (V167): the event as its guests
//!   last had it (its iCalendar object) and their answers then. The outbox
//!   worker sends it when it is due, as it sends mail after the undo-send
//!   delay, so it goes out with the tab closed too; *Send now* (`POST
//!   /api/outbox/{id}/send-now`) sends it at once. Only whole-event REQUESTs
//!   are held back (a drag never adds or removes guests).
//! - **Coalescing** ([`defer`]): a further held-back change to the event
//!   while its update waits replaces that update (`superseded`, the entry
//!   deleted) with one due [`DEFER_SECS`] from now, carrying the same
//!   baseline; the guests get one update with the final state.
//! - **Back where it was**: when the change brings the event back to its
//!   baseline (an Undo, or dragged back), the waiting update is withdrawn
//!   and nothing is sent.
//! - **The guests' answers**: while an update waits, each guest's `sent`
//!   stays at the SEQUENCE they last got (`own::record_deferred`), so an
//!   answer arriving within the minute still counts and an undo keeps it;
//!   they are asked again once the update actually goes out
//!   (`own::note_delivered`, from the outbox worker).
//! - **Any other change** ([`settle_pending`], from [`super::deliver::queue`]):
//!   a change sent at once (the event form, an agent, a deletion) takes the
//!   waiting update's place for the guests it is sent to; what is left of
//!   it goes out now, before the new messages.
//! - **A change the guests are not told of** ([`drop_pending`], from
//!   `own::run`): a quiet change, one held for the next sign-in, or the
//!   event deleted, whatever became of its cancellation: what waits is
//!   withdrawn, so the guests never get an update of an event that is gone
//!   or that the user changed since without telling them.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::deliver::{self, Refusal, Sender};
use super::{any_change, Message, Method, Object, Settings};
use crate::db;

/// How long a held-back update waits for more changes to its event (since
/// the last one) before it goes to the guests.
pub const DEFER_SECS: i64 = 60;

/// The event as its guests last had it: what a held-back update compares with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    /// Its iCalendar object as the guests got it ("" when not known: a new
    /// series split off by "this and following").
    pub ics: String,
}

/// What [`defer`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Deferred {
    /// The outbox entries waiting now.
    pub ids: Vec<String>,
    /// When they go (unix seconds).
    pub due: i64,
    /// Recipients of what waits.
    pub guests: usize,
    /// The event came back to how the guests have it: nothing waits.
    pub withdrawn: bool,
}

/// A held-back update still waiting.
struct Pending {
    log_id: i64,
    outbox_id: String,
    to: Vec<String>,
    baseline: Option<String>,
}

pub(super) fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn pending(tx: &Connection, uid: &str, now: i64) -> Result<Vec<Pending>, Refusal> {
    let mut st = tx.prepare(
        "SELECT l.id, l.message_id, o.to_addrs, l.baseline FROM itip_log l JOIN outbox o ON o.id = l.message_id
         WHERE l.direction = 'out' AND l.outcome = 'queued' AND l.baseline IS NOT NULL AND l.method = 'REQUEST'
           AND l.recurrence_id = '' AND l.ical_uid = ?1 AND o.state = 'scheduled' AND o.send_after > ?2
         ORDER BY l.id",
    )?;
    let rows = st.query_map(params![uid, stamp(now)], |r| {
        let to: String = r.get(2)?;
        Ok(Pending { log_id: r.get(0)?, outbox_id: r.get(1)?, to: serde_json::from_str(&to).unwrap_or_default(), baseline: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn supersede(tx: &Connection, p: &Pending) -> Result<(), Refusal> {
    tx.execute("DELETE FROM outbox WHERE id = ?1 AND state = 'scheduled'", [&p.outbox_id])?;
    tx.execute("UPDATE itip_log SET outcome = 'superseded' WHERE id = ?1", [p.log_id])?;
    Ok(())
}

/// Whether a change's messages can be held back: whole-event REQUESTs only.
pub fn deferrable(messages: &[Message]) -> bool {
    !messages.is_empty() && messages.iter().all(|m| m.method == Method::Request && m.recurrence_id.is_empty())
}

/// The event as `after` (a REQUEST's object) is what the guests have as `baseline`.
fn same_as(baseline: &str, after: &str) -> bool {
    let (Some(b), Some(a)) = (Object::parse(baseline, None), Object::parse(after, None)) else { return false };
    let emails = |o: &Object| {
        let mut v: Vec<String> = o.guests().into_iter().map(|g| g.email).collect();
        v.sort();
        v
    };
    !any_change(&b, &a) && emails(&b) == emails(&a)
}

/// Hold a change's REQUESTs back for [`DEFER_SECS`], replacing what waits
/// for the same event (module docs); `baseline`: the event as it was before
/// this change, used when nothing waits for it yet. All or nothing, within
/// the limits.
pub fn defer(conn: &Connection, sender: &Sender, messages: &[Message], target: &str, now: i64, s: &Settings, baseline: &Baseline) -> Result<Deferred, Refusal> {
    deliver::plain_recipients(messages)?;
    db::write_atomic(conn, |tx| {
        let due = now + DEFER_SECS;
        let mut out = Deferred { due, ..Default::default() };
        let mut queue: Vec<(&Message, Vec<String>, String)> = Vec::new();
        for m in messages {
            let waiting = pending(tx, &m.uid, now)?;
            // The baseline of the first update still waiting: what the guests have.
            let base = match waiting.iter().find_map(|p| p.baseline.clone()) {
                Some(b) => serde_json::from_str::<Baseline>(&b).unwrap_or_default(),
                None => baseline.clone(),
            };
            for p in &waiting {
                supersede(tx, p)?;
            }
            if !base.ics.is_empty() && same_as(&base.ics, &m.ics) {
                out.withdrawn = true;
                continue;
            }
            let to: Vec<String> = m.to.iter().filter(|a| **a != sender.email).cloned().collect();
            if to.is_empty() {
                continue;
            }
            queue.push((m, to, serde_json::to_string(&base).unwrap_or_default()));
        }
        let recipients: usize = queue.iter().map(|(_, to, _)| to.len()).sum();
        if recipients > 0 {
            deliver::check_limits(tx, now, recipients, s)?;
        }
        let send_after = stamp(due);
        for (m, to, base) in queue {
            let id = uuid::Uuid::new_v4().to_string();
            db::outbox::enqueue(
                tx,
                &db::outbox::NewOutboxEntry {
                    id: &id,
                    draft_id: None,
                    to_addrs: &to,
                    cc_addrs: &[],
                    bcc_addrs: &[],
                    subject: &m.subject,
                    text_body: &m.text,
                    html_body: m.html.as_deref(),
                    in_reply_to: None,
                    references_hdr: None,
                    from_identity_id: sender.identity_id,
                    pgp_json: None,
                    send_after: &send_after,
                    scheduled: false,
                    calendar: Some(&m.ics),
                    agent_token: None,
                    forwarded: None,
                },
            )?;
            tx.execute(
                "INSERT INTO itip_log (at, direction, method, ical_uid, recurrence_id, sequence, message_id, peer, recipients, target, outcome, baseline)
                 VALUES (?1, 'out', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'queued', ?10)",
                params![now, m.method.as_str(), m.uid, m.recurrence_id, m.sequence, id, to[0], to.len() as i64, target, base],
            )?;
            out.guests += to.len();
            out.ids.push(id);
        }
        if !out.ids.is_empty() {
            // Something still goes: the guests do not have the baseline.
            out.withdrawn = false;
        }
        Ok(out)
    })
}

/// Withdraw every update held back for the event `uid` (module docs).
/// Returns the outbox entries removed.
pub(super) fn drop_pending(conn: &Connection, uid: &str, now: i64) -> Result<Vec<String>, Refusal> {
    db::write_atomic(conn, |tx| {
        let mut ids = Vec::new();
        for p in pending(tx, uid, now)? {
            supersede(tx, &p)?;
            ids.push(p.outbox_id);
        }
        Ok(ids)
    })
}

/// Before a change's messages are sent at once: the updates held back for
/// the same events give way. A whole-event message takes its recipients out
/// of them (it carries the latest state, or cancels); what is left of them
/// goes now, so it arrives before the new messages.
pub(super) fn settle_pending(tx: &Connection, messages: &[Message], sender: &str, now: i64) -> Result<(), Refusal> {
    give_way(tx, messages, sender, now, true).map(drop)
}

/// A change held until the user signs in (`deliver::Mode::Hold`, a phone's
/// change over CalDAV): the updates held back for the same events lose the
/// recipients its whole-event messages reach, as with [`settle_pending`],
/// and the rest still go when due. Returns the outbox entries removed.
pub(super) fn withdraw_covered(conn: &Connection, messages: &[Message], now: i64) -> Result<Vec<String>, Refusal> {
    db::write_atomic(conn, |tx| give_way(tx, messages, "", now, false))
}

/// The updates held back for `messages`' events without the recipients
/// those messages reach; `due_now`: what is left goes now. Returns the
/// outbox entries removed.
fn give_way(tx: &Connection, messages: &[Message], sender: &str, now: i64, due_now: bool) -> Result<Vec<String>, Refusal> {
    let mut removed = Vec::new();
    let mut uids: Vec<&str> = messages.iter().map(|m| m.uid.as_str()).collect();
    uids.sort();
    uids.dedup();
    for uid in uids {
        let covered: Vec<&String> = messages
            .iter()
            .filter(|m| m.uid == uid && m.recurrence_id.is_empty())
            .flat_map(|m| m.to.iter())
            .filter(|a| **a != sender)
            .collect();
        for p in pending(tx, uid, now)? {
            let left: Vec<String> = p.to.iter().filter(|a| !covered.contains(a)).cloned().collect();
            if left.is_empty() {
                supersede(tx, &p)?;
                removed.push(p.outbox_id);
                continue;
            }
            if left.len() == p.to.len() && !due_now {
                continue;
            }
            let json = serde_json::to_string(&left).unwrap_or_default();
            if due_now {
                // Sent now: no longer held back, so nothing replaces it.
                tx.execute(
                    "UPDATE outbox SET to_addrs = ?2, send_after = ?3 WHERE id = ?1 AND state = 'scheduled'",
                    params![p.outbox_id, json, stamp(now)],
                )?;
                tx.execute("UPDATE itip_log SET recipients = ?2, peer = ?3, baseline = NULL WHERE id = ?1", params![p.log_id, left.len() as i64, left[0]])?;
            } else {
                // Still held back, for those left: the next change replaces it.
                tx.execute("UPDATE outbox SET to_addrs = ?2 WHERE id = ?1 AND state = 'scheduled'", params![p.outbox_id, json])?;
                tx.execute("UPDATE itip_log SET recipients = ?2, peer = ?3 WHERE id = ?1", params![p.log_id, left.len() as i64, left[0]])?;
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
#[path = "deferred_tests.rs"]
mod tests;
