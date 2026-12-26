//! Bookings found in mail (#264): flights, trains, buses, hotel stays,
//! restaurant tables, event tickets and rental cars, read from the schema.org
//! data senders put in their confirmation mail (JSON-LD or microdata, see
//! [`extract`]) and made into [`Booking`]s ([`normalize`]). Nothing is
//! guessed from the text, nothing leaves the server, no AI.
//!
//! A message is read once when its body is fetched (opened, or the sync's
//! deep indexing), never in junk or trash, and what was found is kept by
//! its Message-ID ([`store`]). The reading pane shows the bookings with
//! *Add to calendar* ([`calendar`]: an event in one of Rave's own
//! calendars, updated rather than added again), and "Happening soon" lists
//! the coming ones.

pub mod calendar;
pub mod extract;
pub mod itinerary;
pub mod normalize;
pub mod store;

#[cfg(test)]
mod tests;

pub use normalize::{Booking, BookingKind, BookingPlace};

use crate::imap::types::ImapAttachment;
use crate::realtime::events::{EventBus, MailEvent};

/// The reader's version: mail read by an older one is read again when
/// opened. 3: the per-sender rules and the attachments (#272).
pub const VERSION: i64 = 3;

/// The per-sender rules in use: the built-in ones, with an administrator's
/// `BOOKING_RULES_DIR` once [`load_rules`] has read it.
static RULES: std::sync::OnceLock<rave_itinerary::rules::Rules> = std::sync::OnceLock::new();

/// The per-sender rules the readers use ([`load_rules`]).
pub fn rules() -> &'static rave_itinerary::rules::Rules {
    RULES.get().unwrap_or_else(|| rave_itinerary::rules::builtin())
}

/// At start: the built-in rules with the rule files in `dir`
/// (`BOOKING_RULES_DIR`), each file logged: read, replacing a built-in
/// rule, or skipped with the reason. A directory that cannot be read is
/// logged and the built-in rules apply alone; nothing here stops the server.
pub fn load_rules(dir: Option<&str>) {
    use rave_itinerary::rules::{Loaded, Rules};
    let Some(dir) = dir else { return };
    match Rules::builtin_with_dir(std::path::Path::new(dir)) {
        Ok((rules, log)) => {
            for l in &log {
                match l {
                    Loaded::Added { file, id } => tracing::info!(file, rule = id, "Bookings: rule file read from BOOKING_RULES_DIR"),
                    Loaded::Replaced { file, id } => tracing::warn!(file, rule = id, "Bookings: a rule file in BOOKING_RULES_DIR replaces the built-in rule with the same id"),
                    Loaded::Skipped { file, reason } => tracing::warn!(file, reason = %reason, "Bookings: rule file in BOOKING_RULES_DIR skipped"),
                }
            }
            tracing::info!(dir, rules = rules.0.len(), "Bookings: per-sender rules loaded");
            let _ = RULES.set(rules);
        }
        Err(e) => tracing::error!(error = %e, "Bookings: BOOKING_RULES_DIR cannot be read; only the built-in rules apply"),
    }
}

/// Whether the HTML may hold schema.org data at all (a quick look first).
pub fn mentions_schema(html: &str) -> bool {
    ["schema.org", "Schema.org", "SCHEMA.ORG"].iter().any(|s| html.contains(s))
}

/// The bookings in a mail's HTML.
pub fn find(html: &str) -> Vec<Booking> {
    if !mentions_schema(html) {
        return Vec::new();
    }
    normalize::bookings(&extract::schema_objects(html))
}

/// What [`scan`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scanned {
    /// Bookings the message has.
    pub found: usize,
    /// It was read now (not before by this version): its attachments are
    /// worth a look ([`wants_attachments`], [`read_attachments`]).
    pub read_now: bool,
    /// When the mail was sent.
    pub date_epoch: i64,
}

/// Reads the bookings of the cached message `uid` in `folder` from its
/// HTML (schema.org data) and its text (the per-sender rules), unless
/// already read by this version (or it is in junk or trash, or has no
/// Message-ID), and keeps them. Its attachments are read after, off this
/// connection ([`read_attachments`]).
pub fn scan(conn: &rusqlite::Connection, folder: &str, uid: u32, html: Option<&str>, text: Option<&str>, excluded: bool) -> Result<Scanned, String> {
    scan_with(conn, folder, uid, html, text, excluded, rules())
}

fn scan_with(conn: &rusqlite::Connection, folder: &str, uid: u32, html: Option<&str>, text: Option<&str>, excluded: bool, rules: &rave_itinerary::rules::Rules) -> Result<Scanned, String> {
    if excluded {
        return Ok(Scanned::default());
    }
    let Some((message_id, mail, date_epoch)) = store::facts_of(conn, folder, uid)? else { return Ok(Scanned::default()) };
    if let Some(n) = store::scanned(conn, &message_id, VERSION)? {
        return Ok(Scanned { found: n, read_now: false, date_epoch });
    }
    let schema = html.filter(|h| mentions_schema(h));
    let found = itinerary::from_text(rules, &mail, html, text, schema.map(find).unwrap_or_default());
    if schema.is_none() && found.is_empty() {
        // Nothing to keep (mail without bookings leaves no row behind,
        // unless its attachments are read: `read_attachments`).
        return Ok(Scanned { found: 0, read_now: true, date_epoch });
    }
    store::save(conn, &message_id, &found, VERSION)?;
    Ok(Scanned { found: found.len(), read_now: true, date_epoch })
}

/// Whether a message just read ([`Scanned::read_now`]) with these
/// attachments (content type, file name, size, inline) is worth reading
/// the attachments of: recent mail with a Wallet pass, a PDF or a picture.
pub fn wants_attachments(scanned: &Scanned, attachments: &[(String, Option<String>, usize, bool)]) -> bool {
    scanned.read_now && itinerary::recent(scanned.date_epoch, chrono::Utc::now().timestamp()) && itinerary::has_inputs(attachments)
}

/// The attachments' shape for [`wants_attachments`].
pub fn shapes(attachments: &[ImapAttachment]) -> Vec<(String, Option<String>, usize, bool)> {
    attachments
        .iter()
        .map(|a| {
            let inline = a.content_id.is_some() && a.content_type.to_ascii_lowercase().starts_with("image/");
            (a.content_type.clone(), a.filename.clone(), a.data.len().max(a.size), inline)
        })
        .collect()
}

/// Reads the bookings in the attachments of message `uid` in `folder`
/// (Wallet passes; barcodes in PDFs and pictures, in the OCR worker) and
/// adds them to what it has, noting the message as read (so they are not
/// read again on every opening). When that changed what the message has,
/// the user's open Rave is told (`MailEvent::BookingsFound`), so a reading
/// pane showing it gets the card now. `user` is the one whose data has the
/// message (a member's own, for a shared mailbox's folder). Returns how many
/// it has then.
pub async fn read_attachments(pools: &crate::db::pool::DbPoolManager, events: &EventBus, user: &str, folder: &str, uid: u32, attachments: &[ImapAttachment], date_epoch: i64) -> Result<usize, String> {
    let more = itinerary::from_attachments(user, attachments, itinerary::mail_day(date_epoch)).await;
    let name = folder.to_string();
    let added = crate::db::pool::with_user_db(pools, user, move |conn| store::add(conn, &name, uid, more, VERSION)).await?;
    if added.changed {
        events.publish(user, MailEvent::BookingsFound { folder: folder.to_string(), uid, count: u32::try_from(added.total).unwrap_or(u32::MAX) }).await;
    }
    Ok(added.total)
}
