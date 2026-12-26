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
pub mod normalize;
pub mod store;

#[cfg(test)]
mod tests;

pub use normalize::{Booking, BookingKind, BookingPlace};

/// The reader's version: mail read by an older one is read again when opened.
pub const VERSION: i64 = 2;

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

/// Reads the bookings of the cached message `uid` in `folder` from its HTML,
/// unless already read (or it is in junk or trash, or has no Message-ID),
/// and keeps them. Returns how many it has.
pub fn scan(conn: &rusqlite::Connection, folder: &str, uid: u32, html: Option<&str>, excluded: bool) -> Result<usize, String> {
    let Some(html) = html.filter(|h| !excluded && mentions_schema(h)) else { return Ok(0) };
    let Some(message_id) = store::message_id_of(conn, folder, uid)? else { return Ok(0) };
    if let Some(n) = store::scanned(conn, &message_id, VERSION)? {
        return Ok(n);
    }
    let found = find(html);
    store::save(conn, &message_id, &found, VERSION)?;
    Ok(found.len())
}
