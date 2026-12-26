//! What Rave keeps of the address books of a CalDAV account (its Contacts
//! switch) and of a Google account: `card_books` / `card_objects` (V095)
//! and the contacts made from them. The sync and the writes over CardDAV
//! are the server's (`crate::address_books`), which stores what
//! it reads with these.
//!
//! - **Contacts from vCards** ([`apply_card`]): one per vCard with an
//!   address (the preferred one is the contact's `email`, the rest `emails`),
//!   with name, phones, company and notes. A contact of Rave's own with that
//!   address is taken over (its favourite mark and counts kept; its own
//!   fields come back when the card goes, with the changes made in Rave
//!   meanwhile, and at once when the card's first address changes); an
//!   address another vCard already has is left to that one. A vCard without
//!   an address (a phone number, a name or a company is enough) is a contact
//!   of its own, found by its card (`book_id`, `card_href`), with `email`
//!   empty: it never takes over a contact of Rave's own nor is matched to
//!   one ([`contact_without_address`]). Groups (`KIND:group`) and cards
//!   with nothing to know a contact by are kept in `card_objects` only.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::vcard::{self, Fields};
use crate::db::contacts::LocalExtra;
use crate::db;
use crate::db::contacts::Contact;

/// vCards kept per address book.
pub const MAX_CARDS_PER_BOOK: i64 = 20_000;
/// Raw vCards kept per account (photos make the big ones).
pub const MAX_CARD_BYTES: i64 = 50 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BookView {
    pub id: i64,
    pub name: String,
    /// The server lets the user write: contacts are created and changed from Rave.
    pub can_write: bool,
    /// Contacts made from it.
    pub contacts: i64,
    /// Synced (off: listed only, its contacts not in Rave).
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ContactsView {
    pub enabled: bool,
    /// pending | ok | error (null while off)
    pub status: Option<String>,
    pub error: Option<String>,
    pub error_detail: Option<String>,
    pub last_ok_at: Option<i64>,
    pub books: Vec<BookView>,
}

pub fn view(conn: &Connection, source: i64) -> Result<ContactsView, String> {
    let Some(mut v) = conn
        .query_row(
            "SELECT contacts, card_status, card_error, card_error_detail, card_last_ok_at FROM cal_sources WHERE id = ?1",
            [source],
            |r| {
                Ok(ContactsView {
                    enabled: r.get::<_, i64>(0)? != 0,
                    status: r.get(1)?,
                    error: r.get(2)?,
                    error_detail: r.get(3)?,
                    last_ok_at: r.get(4)?,
                    books: Vec::new(),
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
    else {
        return Ok(ContactsView::default());
    };
    let mut st = conn
        .prepare(
            "SELECT b.id, b.name, b.can_write, (SELECT COUNT(*) FROM contacts c WHERE c.book_id = b.id), b.enabled
             FROM card_books b WHERE b.source_id = ?1 ORDER BY b.name COLLATE NOCASE, b.id",
        )
        .map_err(|e| e.to_string())?;
    v.books = st
        .query_map([source], |r| {
            Ok(BookView { id: r.get(0)?, name: r.get(1)?, can_write: r.get::<_, i64>(2)? != 0, contacts: r.get(3)?, enabled: r.get::<_, i64>(4)? != 0 })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    Ok(v)
}

/// An address book of an account with Contacts on, as the contacts list
/// names it (and the form offers it for new contacts when `can_write`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContactBook {
    pub id: i64,
    pub name: String,
    /// The account's name.
    pub account: String,
    pub can_write: bool,
    /// `carddav` (a calendar & contacts account) or `google` (a Google
    /// account's contacts, the server's `contacts::google`).
    pub kind: &'static str,
}

/// The address books of accounts with Contacts on: CardDAV books, and the
/// book of each Google account with Contacts on (once Google has granted
/// the scope).
pub fn contact_books(conn: &Connection) -> Result<Vec<ContactBook>, String> {
    let mut st = conn
        .prepare(
            "SELECT b.id, b.name, s.name, b.can_write, 'carddav' FROM card_books b JOIN cal_sources s ON s.id = b.source_id
             WHERE s.contacts = 1 AND b.enabled = 1
             UNION ALL
             SELECT b.id, b.name, g.email, b.can_write, 'google' FROM card_books b JOIN google_accounts g ON g.id = b.google_id
             WHERE g.contacts = 1 AND b.enabled = 1 AND g.contact_status IS NOT 'needs_scope'
             ORDER BY 3 COLLATE NOCASE, 2 COLLATE NOCASE, 1",
        )
        .map_err(|e| e.to_string())?;
    st.query_map([], |r| {
        let kind: String = r.get(4)?;
        Ok(ContactBook { id: r.get(0)?, name: r.get(1)?, account: r.get(2)?, can_write: r.get::<_, i64>(3)? != 0, kind: if kind == "google" { "google" } else { "carddav" } })
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<_, _>>()
    .map_err(|e| e.to_string())
}

/// Who keeps an address book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookOwner {
    /// A calendar & contacts account (`cal_sources.id`).
    CalDav(i64),
    /// A Google account (`google_accounts.id`).
    Google(i64),
}

pub fn book_owner(conn: &Connection, book: i64) -> Result<Option<BookOwner>, String> {
    conn.query_row("SELECT source_id, google_id FROM card_books WHERE id = ?1", [book], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)))
        .optional()
        .map_err(|e| e.to_string())
        .map(|o| match o {
            Some((Some(s), _)) => Some(BookOwner::CalDav(s)),
            Some((None, Some(g))) => Some(BookOwner::Google(g)),
            _ => None,
        })
}

// ---------------------------------------------------------------------------
// Contacts from vCards
// ---------------------------------------------------------------------------

fn now_text(conn: &Connection) -> Result<String, String> {
    conn.query_row("SELECT datetime('now')", [], |r| r.get(0)).map_err(|e| e.to_string())
}

fn contact_where(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Option<Contact>, String> {
    conn.query_row(&format!("SELECT {} FROM contacts WHERE {sql}", crate::db::contacts::CONTACT_SELECT_COLS), p, crate::db::contacts::row_to_contact)
        .optional()
        .map_err(|e| e.to_string())
}

/// The contact made from a book's vCard.
pub fn contact_of_card(conn: &Connection, book: i64, href: &str) -> Result<Option<Contact>, String> {
    contact_where(conn, "book_id = ?1 AND card_href = ?2", params![book, href])
}

/// A vCard gone from a book: a contact that came from it is removed; one that
/// was Rave's own before is Rave's own again.
pub fn drop_card(conn: &Connection, book: i64, href: &str) -> Result<(), String> {
    remember_card_contacts(conn, "c.book_id = ?1 AND c.card_href = ?2", params![book, href])?;
    conn.execute("DELETE FROM contacts WHERE book_id = ?1 AND card_href = ?2 AND source = 'carddav'", params![book, href]).map_err(|e| e.to_string())?;
    release(conn, "book_id = ?1 AND card_href = ?2", params![book, href])
}

/// A book's account and remote id (`card_contact_ids.owner`): the same for
/// the book when its row is made again (listed again by its server, a
/// Google account's contacts switched on again).
const BOOK_OWNER_SQL: &str =
    "CASE WHEN b.google_id IS NOT NULL THEN 'google:' || b.google_id || ':' || b.remote_id ELSE 'dav:' || b.source_id || ':' || b.remote_id END";

/// Card contacts kept in mind before they are removed (`filter` on
/// `contacts c`): when the card comes back, its contact gets the same id
/// again ([`card_contact_id`]), so the chat contact links, dismissed
/// duplicates and merges that name it still do, and what merged contacts
/// of Rave's own brought it (`local_extra`) is shown on it again, starred
/// again when it was (V118; a CardDAV card's only: a Google contact's star
/// is Google's). Chat links stay behind meanwhile (they are
/// listed only while their contact exists).
fn remember_card_contacts(conn: &Connection, filter: &str, p: impl rusqlite::Params) -> Result<(), String> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO card_contact_ids (owner, href, contact_id, created_at, local_extra, is_favorite)
             SELECT {BOOK_OWNER_SQL}, c.card_href, c.id, unixepoch(), c.local_extra, c.is_favorite FROM contacts c JOIN card_books b ON b.id = c.book_id
             WHERE {filter} AND c.source = 'carddav' AND c.card_href IS NOT NULL"
        ),
        p,
    )
    .map_err(|e| e.to_string())?;
    // Cards that never came back (an account removed for good) are forgotten after a year.
    conn.execute("DELETE FROM card_contact_ids WHERE created_at < unixepoch() - 365 * 86400", []).map_err(|e| e.to_string())?;
    Ok(())
}

/// The id for a new contact made from a card: the one it had when it was
/// last removed in Rave ([`remember_card_contacts`]), unless another contact
/// has it now; else a new one. With it, what it kept in Rave only then
/// (`local_extra` and the favourite mark, set by [`made_from_card`]).
fn card_contact_id(conn: &Connection, book: i64, href: &str) -> Result<(String, Kept), String> {
    let owner: Option<String> =
        conn.query_row(&format!("SELECT {BOOK_OWNER_SQL} FROM card_books b WHERE b.id = ?1"), [book], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if let Some(owner) = owner {
        let kept: Option<(String, Option<String>, bool)> = conn
            .query_row(
                "DELETE FROM card_contact_ids WHERE owner = ?1 AND href = ?2 RETURNING contact_id, local_extra, is_favorite",
                params![owner, href],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some((id, extra, favourite)) = kept {
            let taken: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM contacts WHERE id = ?1)", [&id], |r| r.get(0)).map_err(|e| e.to_string())?;
            if !taken {
                // Google's starred group says whether a Google contact is a
                // favourite (read with the person): a star remembered here
                // would undo an unstar made at Google meanwhile.
                let favourite = favourite && !owner.starts_with("google:");
                return Ok((id, Kept { extra, favourite }));
            }
        }
    }
    Ok((uuid::Uuid::new_v4().to_string(), Kept::default()))
}

/// What a card's contact kept in Rave only when it was last removed
/// ([`card_contact_id`]).
#[derive(Default)]
struct Kept {
    extra: Option<String>,
    favourite: bool,
}

/// A new contact made from a card stored, with what it kept in Rave only
/// when it was last removed ([`card_contact_id`]).
fn made_from_card(conn: &Connection, c: &Contact, kept: Kept) -> Result<(), String> {
    let Kept { extra, favourite } = kept;
    crate::db::contacts::upsert_contact(conn, c)?;
    if favourite {
        conn.execute("UPDATE contacts SET is_favorite = 1 WHERE id = ?1", [&c.id]).map_err(|e| e.to_string())?;
    }
    if extra.is_some() {
        conn.execute("UPDATE contacts SET local_extra = ?2 WHERE id = ?1", params![c.id, extra]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What contacts of Rave's own merged into the card's contact brought
/// (`local_extra`), after the card's own entries: each time the card is read.
fn show_local_extra(conn: &Connection, book: i64, href: &str) -> Result<(), String> {
    if let Some(mut c) = contact_of_card(conn, book, href)?
        && let Some(extra) = c.local_extra.clone()
    {
        extra.add_to(&mut c);
        crate::db::contacts::upsert_contact(conn, &c)?;
    }
    Ok(())
}

/// Set what contact `id` keeps in Rave only (`None`: nothing), and show it:
/// a card's contact is made again from its stored card with it, any other
/// has the entries it had that way taken out and these put in.
pub fn set_local_extra(conn: &Connection, id: &str, extra: Option<&LocalExtra>) -> Result<(), String> {
    let Some(mut c) = db::contacts::get_contact(conn, id)? else { return Ok(()) };
    let column = extra.and_then(LocalExtra::to_column);
    conn.execute("UPDATE contacts SET local_extra = ?2 WHERE id = ?1", params![id, column]).map_err(|e| e.to_string())?;
    if let (Some(book), Some(href)) = (c.book_id, c.card_href.clone()) {
        let raw: Option<String> = conn
            .query_row("SELECT raw FROM card_objects WHERE book_id = ?1 AND href = ?2", params![book, href], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(raw) = raw {
            return apply_card(conn, book, &href, vcard::parse(&raw).as_ref());
        }
    }
    if let Some(old) = &c.local_extra {
        old.strip(&mut c.emails, &mut c.phones, &mut c.addresses);
    }
    if let Some(x) = extra {
        x.add_to(&mut c);
    }
    db::contacts::upsert_contact(conn, &c)
}

/// A contact of Rave's own as it was before a card took it over
/// (`contacts.local_fields`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct OwnFields {
    name: String,
    email: String,
    email_kind: db::contacts::Kind,
    emails: Vec<db::contacts::Entry>,
    phones: Vec<db::contacts::Entry>,
    company: String,
    notes: String,
    birthday: String,
    addresses: Vec<db::contacts::PostalAddress>,
}

impl OwnFields {
    /// The kept fields of a contact a card took over (`None`: not taken over).
    fn of_contact(conn: &Connection, id: &str) -> Result<Option<Self>, String> {
        let json: Option<String> = conn
            .query_row("SELECT local_fields FROM contacts WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    /// A change the user made in Rave to the card of a contact it took over
    /// (from `had`, the card as they saw it, to `wanted`), made here too, so
    /// that the contact keeps what they last saw when the card lets go of it.
    /// A field they changed takes what they saved; of phones and postal
    /// addresses only the entries they added go in and those they removed
    /// go out (the card's other entries are the card's). Email addresses
    /// never: the contact keeps its own (a card whose first address changes
    /// lets go of it at once, [`contact_from_card`]).
    fn take_edit(&mut self, had: &Fields, wanted: &Fields) {
        fn scalar(own: &mut String, had: &str, wanted: &str) {
            if had != wanted {
                *own = wanted.to_string();
            }
        }
        fn list<T: PartialEq + Clone>(own: &mut Vec<T>, had: &[T], wanted: &[T]) {
            own.retain(|e| !had.contains(e) || wanted.contains(e));
            for e in wanted {
                if !had.contains(e) && !own.contains(e) {
                    own.push(e.clone());
                }
            }
        }
        scalar(&mut self.name, &had.name, &wanted.name);
        scalar(&mut self.company, &had.company, &wanted.company);
        scalar(&mut self.notes, &had.notes, &wanted.notes);
        scalar(&mut self.birthday, &had.birthday, &wanted.birthday);
        list(&mut self.phones, &had.phones, &wanted.phones);
        list(&mut self.addresses, &had.addresses, &wanted.addresses);
    }

    fn of(c: &Contact) -> Self {
        Self {
            name: c.name.clone(),
            email: c.email.clone(),
            email_kind: c.email_kind.clone(),
            emails: c.emails.clone(),
            phones: c.phones.clone(),
            company: c.company.clone(),
            notes: c.notes.clone(),
            birthday: c.birthday.clone(),
            addresses: c.addresses.clone(),
        }
    }
}

/// Contacts of Rave's own that a card took over, linked to it from now on;
/// their fields are kept to be put back by [`release`].
fn take_over(conn: &Connection, mut c: Contact, f: &Fields, photo: Option<&vcard::Photo>, book: i64, href: &str, now: &str) -> Result<(), String> {
    // Its own fields, without what merged contacts brought (kept apart).
    let own = (c.book_id.is_none()).then(|| {
        let mut own = OwnFields::of(&c);
        if let Some(x) = &c.local_extra {
            x.strip(&mut own.emails, &mut own.phones, &mut own.addresses);
        }
        own
    });
    // The contact keeps its own spelling of the address: another contact of
    // Rave's own may have the card's spelling.
    if !c.email.eq_ignore_ascii_case(&f.emails[0].value) {
        c.email = f.emails[0].value.clone();
    }
    set_fields(&mut c, f, photo, book, href, now);
    crate::db::contacts::upsert_contact(conn, &c)?;
    if let Some(own) = own {
        let json = serde_json::to_string(&own).map_err(|e| e.to_string())?;
        conn.execute("UPDATE contacts SET local_fields = ?2 WHERE id = ?1 AND local_fields IS NULL", params![c.id, json]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Another contact with the address a released one had of its own.
struct Holder {
    id: String,
    /// Made from a card (not Rave's own).
    from_card: bool,
    /// Its book and card.
    card: Option<(i64, String)>,
    /// The very address, not another case of it.
    exact: bool,
}

/// The contacts of Rave's own matching `filter` let go of their card: their
/// own fields back as they were before it took them over (with the changes
/// the user made in Rave meanwhile, [`OwnFields::take_edit`]), their own
/// address, no photo.
///
/// A taken-over contact keeps its own address all along: a card whose first
/// address changes lets go of it at once ([`contact_from_card`]). Contacts
/// linked before that rule may hold the card's address instead; their own
/// is taken back from a card's contact that has it now (that card is read
/// again after, and may take the contact over as any card would). When a
/// contact of Rave's own has it, the released one cannot have its address
/// back and must not keep the card's: it is folded into that contact
/// ([`fold_into`]: what it has of its own fills what that one lacks) and
/// removed.
fn release(conn: &Connection, filter: &str, p: impl rusqlite::Params + Clone) -> Result<(), String> {
    let kept: Vec<(String, String)> = {
        let mut st = conn.prepare(&format!("SELECT id, local_fields FROM contacts WHERE {filter} AND local_fields IS NOT NULL")).map_err(|e| e.to_string())?;
        st.query_map(p.clone(), |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let mut displaced: Vec<(i64, String)> = Vec::new();
    for (id, json) in kept {
        let (Some(mut c), Ok(own)) = (db::contacts::get_contact(conn, &id)?, serde_json::from_str::<OwnFields>(&json)) else { continue };
        // Without an address of its own nothing is matched by it (an empty
        // address would be every contact without one).
        let holders: Vec<Holder> = if own.email.trim().is_empty() {
            Vec::new()
        } else {
            let mut st = conn
                .prepare("SELECT id, source = 'carddav', book_id, card_href, email = ?1 FROM contacts WHERE email = ?1 COLLATE NOCASE AND id <> ?2")
                .map_err(|e| e.to_string())?;
            st.query_map(params![own.email, id], |r| Ok(Holder { id: r.get(0)?, from_card: r.get(1)?, card: r.get::<_, Option<i64>>(2)?.zip(r.get::<_, Option<String>>(3)?), exact: r.get(4)? }))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        };
        for h in holders.iter().filter(|h| h.from_card) {
            remember_card_contacts(conn, "c.id = ?1", [&h.id])?;
            conn.execute("DELETE FROM contacts WHERE id = ?1", [&h.id]).map_err(|e| e.to_string())?;
            displaced.extend(h.card.clone());
        }
        if let Some(twin) = holders.iter().find(|h| !h.from_card && h.exact) {
            // Another contact of Rave's own has this very address: this one
            // keeps it in another case when it has that, else it is folded
            // into that one.
            if !c.email.eq_ignore_ascii_case(&own.email) {
                fold_into(conn, &c, own, &twin.id)?;
                continue;
            }
        } else {
            c.email = own.email;
        }
        (c.name, c.email_kind, c.emails, c.phones, c.company, c.notes, c.birthday, c.addresses) =
            (own.name, own.email_kind, own.emails, own.phones, own.company, own.notes, own.birthday, own.addresses);
        // What merged contacts brought stays shown (and kept apart).
        if let Some(x) = c.local_extra.clone() {
            x.add_to(&mut c);
        }
        db::contacts::upsert_contact(conn, &c)?;
    }
    // The photo is the card's; one of Rave's own (`contact_photos`) comes back.
    conn.execute(
        &format!(
            "UPDATE contacts SET book_id = NULL, card_href = NULL, local_fields = NULL,
                    photo = COALESCE((SELECT version FROM contact_photos p WHERE p.contact_id = contacts.id), '') WHERE {filter}"
        ),
        p,
    )
    .map_err(|e| e.to_string())?;
    for (book, href) in displaced {
        let raw: Option<String> = conn
            .query_row("SELECT raw FROM card_objects WHERE book_id = ?1 AND href = ?2", params![book, href], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(raw) = raw {
            apply_card(conn, book, &href, vcard::parse(&raw).as_ref())?;
        }
    }
    Ok(())
}

/// A contact of Rave's own (`from`, with its own fields `own`) that cannot
/// have its address back because `into` has it: what `from` has fills what
/// `into` lacks (name, company, notes, birthday, phones, other addresses and
/// postal addresses when `into` has none; the favourite mark, the larger
/// count and the later last-contacted date; its groups; its own photo when
/// `into` has none), then `from` goes. When `into` is itself taken over by a
/// card, its kept fields (`local_fields`) are filled instead of the card's.
fn fold_into(conn: &Connection, from: &Contact, own: OwnFields, into: &str) -> Result<(), String> {
    let Some(mut target) = db::contacts::get_contact(conn, into)? else { return Ok(()) };
    let mut merged: Vec<&'static str> = Vec::new();
    let kept = OwnFields::of_contact(conn, into)?;
    let mut fields = kept.clone().unwrap_or_else(|| OwnFields::of(&target));
    macro_rules! fill {
        ($f:ident) => {
            if fields.$f.is_empty() && !own.$f.is_empty() {
                fields.$f = own.$f.clone();
                merged.push(stringify!($f));
            }
        };
    }
    fill!(name);
    fill!(company);
    fill!(notes);
    fill!(birthday);
    fill!(phones);
    fill!(addresses);
    if fields.emails.is_empty() {
        let others: Vec<db::contacts::Entry> = own.emails.iter().filter(|e| !e.value.eq_ignore_ascii_case(&fields.email)).cloned().collect();
        if !others.is_empty() {
            fields.emails = others;
            merged.push("emails");
        }
    }
    match kept {
        Some(_) => {
            let json = serde_json::to_string(&fields).map_err(|e| e.to_string())?;
            conn.execute("UPDATE contacts SET local_fields = ?2 WHERE id = ?1", params![into, json]).map_err(|e| e.to_string())?;
        }
        None => {
            (target.name, target.emails, target.phones, target.company, target.notes, target.birthday, target.addresses) =
                (fields.name, fields.emails, fields.phones, fields.company, fields.notes, fields.birthday, fields.addresses);
        }
    }
    if from.is_favorite && !target.is_favorite {
        target.is_favorite = true;
        merged.push("favourite");
    }
    if from.contact_count > target.contact_count {
        target.contact_count = from.contact_count;
        merged.push("count");
    }
    if from.last_contacted > target.last_contacted {
        target.last_contacted = from.last_contacted.clone();
    }
    db::contacts::upsert_contact(conn, &target)?;
    let groups = conn
        .execute("INSERT OR IGNORE INTO contact_group_members (group_id, contact_id) SELECT group_id, ?2 FROM contact_group_members WHERE contact_id = ?1", params![from.id, into])
        .map_err(|e| e.to_string())?;
    if groups > 0 {
        merged.push("groups");
    }
    let photo = conn
        .execute(
            "INSERT OR IGNORE INTO contact_photos (contact_id, mime, data, version) SELECT ?2, mime, data, version FROM contact_photos WHERE contact_id = ?1",
            params![from.id, into],
        )
        .map_err(|e| e.to_string())?;
    if photo > 0 && target.book_id.is_none() && target.photo.is_empty() {
        conn.execute("UPDATE contacts SET photo = (SELECT version FROM contact_photos WHERE contact_id = ?1) WHERE id = ?1", [into]).map_err(|e| e.to_string())?;
        merged.push("photo");
    }
    // What merged contacts brought it goes along.
    if let Some(x) = &from.local_extra {
        let mut all = target.local_extra.clone().unwrap_or_default();
        x.add(&mut all.emails, &mut all.phones, &mut all.addresses);
        set_local_extra(conn, into, Some(&all))?;
        merged.push("local");
    }
    // People in chats linked to it stay linked, to the one it went into.
    conn.execute("UPDATE chat_contact_links SET contact_id = ?2 WHERE contact_id = ?1", params![from.id, into]).map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM contacts WHERE id = ?1", [&from.id]).map_err(|e| e.to_string())?;
    tracing::info!(merged = %merged.join(","), "A released contact whose address another contact of Rave's own has was folded into that one");
    Ok(())
}

/// A change the user made in Rave to the card of contact `id`, from `had`
/// to `wanted`, also made to what a contact of Rave's own that the card took
/// over gets back ([`OwnFields::take_edit`]); when the write let go of it
/// (the first address changed), to the contact itself, Rave's own again.
pub fn keep_edit(conn: &Connection, id: &str, had: &Fields, wanted: &Fields) -> Result<(), String> {
    if let Some(mut own) = OwnFields::of_contact(conn, id)? {
        own.take_edit(had, wanted);
        let json = serde_json::to_string(&own).map_err(|e| e.to_string())?;
        conn.execute("UPDATE contacts SET local_fields = ?2 WHERE id = ?1", params![id, json]).map_err(|e| e.to_string())?;
    } else if let Some(mut c) = db::contacts::get_contact(conn, id)?.filter(|c| c.book_id.is_none()) {
        let mut own = OwnFields::of(&c);
        own.take_edit(had, wanted);
        (c.name, c.phones, c.company, c.notes, c.birthday, c.addresses) = (own.name, own.phones, own.company, own.notes, own.birthday, own.addresses);
        db::contacts::upsert_contact(conn, &c)?;
    }
    Ok(())
}

fn set_fields(c: &mut Contact, f: &Fields, photo: Option<&vcard::Photo>, book: i64, href: &str, now: &str) {
    c.name = f.name.clone();
    c.email_kind = f.emails.first().map(|e| e.kind.clone()).unwrap_or_default();
    c.emails = f.emails.iter().skip(1).cloned().collect();
    c.phones = f.phones.clone();
    c.company = f.company.clone();
    c.notes = f.notes.clone();
    c.birthday = f.birthday.clone();
    c.addresses = f.addresses.clone();
    c.book_id = Some(book);
    c.card_href = Some(href.to_string());
    c.photo = photo.map(vcard::Photo::version).unwrap_or_default();
    c.updated_at = now.to_string();
}

/// What Rave reads of a vCard; one more each time it reads more (kinds,
/// photos, birthdays, postal addresses...). Contacts made with an older
/// reading are read again from their stored vCards ([`reread_cards`]).
/// 2: each value capped; a taken-over contact whose card has another first
/// address is let go.
pub const CARD_READ: i64 = 2;

/// The account's contacts made with an older reading of their vCards, made
/// again from the stored vCards (nothing is fetched).
pub fn reread_cards(conn: &Connection, source: i64) -> Result<(), String> {
    reread_where(conn, "b.source_id = ?1", source)
}

/// [`reread_cards`] for one address book.
pub fn reread_book(conn: &Connection, book: i64) -> Result<(), String> {
    reread_where(conn, "b.id = ?1", book)
}

fn reread_where(conn: &Connection, filter: &str, id: i64) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT c.book_id, c.card_href, o.raw FROM contacts c
             JOIN card_books b ON b.id = c.book_id
             JOIN card_objects o ON o.book_id = c.book_id AND o.href = c.card_href
             WHERE {filter} AND c.card_read < ?2"
        ))
        .map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(params![id, CARD_READ], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if !rows.is_empty() {
        let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
        for (book, href, raw) in rows {
            apply_card(&tx, book, &href, vcard::parse(&raw).as_ref())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
    }
    apply_cards_without_contact(conn, filter, id)
}

/// `user_meta` key (with the book's id) set once a book's stored cards
/// without a contact were applied ([`apply_cards_without_contact`]).
const CARDS_APPLIED_KEY: &str = "card_book_applied_v106:";

/// Cards stored before contacts without an address were read (V106) made
/// no contact, and an incremental sync does not bring them again: each
/// book's stored cards that have no contact are applied once, at its next
/// sync. Those that still make none (groups, blank cards, an address
/// another card has) are not applied again: the book is marked in
/// `user_meta`.
fn apply_cards_without_contact(conn: &Connection, filter: &str, id: i64) -> Result<(), String> {
    let books: Vec<i64> = {
        let mut st = conn
            .prepare(&format!(
                "SELECT b.id FROM card_books b WHERE {filter}
                   AND NOT EXISTS (SELECT 1 FROM user_meta m WHERE m.key = ?2 || b.id)"
            ))
            .map_err(|e| e.to_string())?;
        st.query_map(params![id, CARDS_APPLIED_KEY], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    for book in books {
        let cards: Vec<(String, String)> = {
            let mut st = conn
                .prepare(
                    "SELECT o.href, o.raw FROM card_objects o
                     WHERE o.book_id = ?1 AND NOT EXISTS (SELECT 1 FROM contacts c WHERE c.book_id = o.book_id AND c.card_href = o.href)",
                )
                .map_err(|e| e.to_string())?;
            st.query_map([book], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?
        };
        let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
        for (href, raw) in &cards {
            apply_card(&tx, book, href, vcard::parse(raw).as_ref())?;
        }
        tx.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1 || ?2, '1')", params![CARDS_APPLIED_KEY, book]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        if !cards.is_empty() {
            tracing::info!(book, cards = cards.len(), "Stored cards without a contact applied once");
        }
    }
    Ok(())
}

/// The photo of a contact: from its stored vCard (a contact from an address
/// book), else one of its own (`contact_photos`: kept from a book that went).
pub fn contact_photo(conn: &Connection, contact: &str) -> Result<Option<vcard::Photo>, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT o.raw FROM contacts c JOIN card_objects o ON o.book_id = c.book_id AND o.href = c.card_href WHERE c.id = ?1",
            [contact],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(raw) = raw {
        return Ok(vcard::parse(&raw).and_then(|c| c.photo));
    }
    let own: Option<Vec<u8>> = conn.query_row("SELECT data FROM contact_photos WHERE contact_id = ?1", [contact], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    Ok(own.and_then(vcard::Photo::of_bytes))
}

/// The contact for a book's vCard as it is now (`None`: gone or unreadable).
pub fn apply_card(conn: &Connection, book: i64, href: &str, card: Option<&vcard::Card>) -> Result<(), String> {
    let Some(card) = card.filter(|c| !c.is_group && !c.fields.is_blank()) else {
        return drop_card(conn, book, href);
    };
    if card.fields.emails.is_empty() {
        contact_without_address(conn, book, href, card)?;
    } else {
        contact_from_card(conn, book, href, card)?;
    }
    show_local_extra(conn, book, href)?;
    conn.execute("UPDATE contacts SET card_read = ?3 WHERE book_id = ?1 AND card_href = ?2", params![book, href, CARD_READ]).map_err(|e| e.to_string())?;
    Ok(())
}

/// `f` with `address` (one of its addresses, in any case) first, as written
/// in `address`: a contact of Rave's own that a Google card took over keeps
/// its own address as its first one. CardDAV's (`all` false) keep the card's
/// order (its first address is the contact's) but the contact's spelling of
/// it, so that a contact of Rave's own with the card's spelling keeps its own.
fn led_by(f: &Fields, address: &str, all: bool) -> Fields {
    let mut f = f.clone();
    if let Some(i) = f.emails.iter().position(|e| e.value.eq_ignore_ascii_case(address)).filter(|i| all || *i == 0) {
        let mut e = f.emails.remove(i);
        e.value = address.to_string();
        f.emails.insert(0, e);
    }
    f
}

/// Whether a book's cards are matched to contacts of Rave's own by all their
/// addresses (Google's books) or by the first one (CardDAV's).
fn matches_all_addresses(conn: &Connection, book: i64) -> Result<bool, String> {
    Ok(conn
        .query_row("SELECT google_id IS NOT NULL FROM card_books WHERE id = ?1", [book], |r| r.get::<_, bool>(0))
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(false))
}

/// The contact of Rave's own a card with these addresses takes over (Google's
/// books): the one with the card's earliest address (in the card's order,
/// its preferred one first), that very address before another case of it,
/// then the oldest (`created_at`, then id). Deterministic: the same card and
/// contacts always give the same one.
fn own_contact_for(conn: &Connection, emails: &[vcard::Entry]) -> Result<Option<Contact>, String> {
    for e in emails {
        if let Some(c) = contact_where(conn, "email = ?1 COLLATE NOCASE AND book_id IS NULL ORDER BY email = ?1 DESC, created_at, id LIMIT 1", [&e.value])? {
            return Ok(Some(c));
        }
    }
    Ok(None)
}

/// The first of `emails` no contact has (in any case).
fn free_address(conn: &Connection, emails: &[vcard::Entry]) -> Result<Option<String>, String> {
    for e in emails {
        let held: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM contacts WHERE email = ?1 COLLATE NOCASE)", [&e.value], |r| r.get(0)).map_err(|e| e.to_string())?;
        if !held {
            return Ok(Some(e.value.clone()));
        }
    }
    Ok(None)
}

/// Whether a new card with `fields` in `book` would get a contact (checked
/// before it is written to the server, so a refusal leaves nothing there): a
/// CardDAV card's first address, any of a Google card's addresses, must not
/// be another address-book contact's.
///
/// A card without an address always gets a contact of its own.
pub fn would_get_contact(conn: &Connection, book: i64, fields: &Fields) -> Result<bool, String> {
    if fields.emails.is_empty() {
        return Ok(!fields.is_blank());
    }
    let all = matches_all_addresses(conn, book)?;
    let scope: &[vcard::Entry] = if all { &fields.emails } else { &fields.emails[..fields.emails.len().min(1)] };
    for e in scope {
        let book_held: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM contacts WHERE email = ?1 COLLATE NOCASE AND book_id IS NOT NULL)", [&e.value], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !book_held {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The contact for a card with an address.
///
/// Which contact of Rave's own a card takes over (same address,
/// case-insensitive): for CardDAV books the one with the card's first
/// address; for Google's books ([`matches_all_addresses`]) the one with any
/// of the card's addresses, chosen by [`own_contact_for`]. A taken-over
/// contact keeps its own address as its first one (the card's other
/// addresses after it), and is let go at once when the card no longer has
/// that address (CardDAV: as its first one). Other contacts of Rave's own
/// with another of the card's addresses (one person imported as two
/// contacts) stay as they are, Rave's own: nothing of theirs is merged or
/// lost.
fn contact_from_card(conn: &Connection, book: i64, href: &str, card: &vcard::Card) -> Result<(), String> {
    let f = &card.fields;
    let all = matches_all_addresses(conn, book)?;
    let scope: &[vcard::Entry] = if all { &f.emails } else { &f.emails[..1] };
    let now = now_text(conn)?;
    let mut linked = contact_of_card(conn, book, href)?;
    // A contact of Rave's own that the card took over never holds an address
    // that came from the card as its own: when the card no longer has the
    // contact's own address (CardDAV: as its first one), the card lets go of
    // it now (it is Rave's own again, as it was) and gets a contact of its
    // own below.
    let mut own_email = None;
    if let Some(mine) = &linked
        && let Some(own) = OwnFields::of_contact(conn, &mine.id)?
    {
        if scope.iter().any(|e| e.value.eq_ignore_ascii_case(&own.email)) {
            own_email = Some(own.email);
        } else {
            release(conn, "id = ?1", [&mine.id])?;
            linked = None;
        }
    }
    // The address the contact goes by: a taken-over contact's own, else the card's first.
    let lead = own_email.clone().unwrap_or_else(|| f.emails[0].value.clone());
    // Who has it: that very address first, then the card's own contact,
    // then the oldest; the same each time.
    let mine_id = linked.as_ref().map(|c| c.id.clone()).unwrap_or_default();
    let mut holder = contact_where(conn, "email = ?1 COLLATE NOCASE ORDER BY email = ?1 DESC, id = ?2 DESC, created_at, id LIMIT 1", params![lead, mine_id])?;
    if all && own_email.is_none()
        && let Some(own) = own_contact_for(conn, &f.emails)?
    {
        holder = Some(own);
    }
    // A read-only book does not take over a contact of Rave's own: it would
    // become one that cannot be changed.
    let writable: bool = conn
        .query_row("SELECT can_write FROM card_books WHERE id = ?1", [book], |r| r.get::<_, i64>(0))
        .optional()
        .map_err(|e| e.to_string())?
        .is_some_and(|w| w != 0);
    let photo = card.photo.as_ref();
    match (linked, holder) {
        // The address belongs to another contact.
        (Some(mine), Some(other)) if other.id != mine.id => {
            if other.book_id.is_none() && writable {
                // Rave's own contact with that address takes the card over;
                // the card's old contact goes (one of Rave's own is let go).
                release(conn, "id = ?1", [&mine.id])?;
                // What the card's contact kept in Rave only goes with the card.
                if mine.source == "carddav" && mine.local_extra.is_some() {
                    conn.execute(
                        "UPDATE contacts SET local_extra = (SELECT local_extra FROM contacts WHERE id = ?1) WHERE id = ?2 AND local_extra IS NULL",
                        params![mine.id, other.id],
                    )
                    .map_err(|e| e.to_string())?;
                }
                conn.execute("DELETE FROM contacts WHERE id = ?1 AND source = 'carddav'", [&mine.id]).map_err(|e| e.to_string())?;
                // So does its favourite mark.
                let mut other = other;
                other.is_favorite |= mine.is_favorite;
                let led = led_by(f, &other.email, all);
                take_over(conn, other, &led, photo, book, href, &now)
            } else {
                // Another's: everything but the address.
                let mut mine = mine;
                let (email, kind) = (mine.email.clone(), mine.email_kind.clone());
                set_fields(&mut mine, &led_by(f, &email, all), photo, book, href, &now);
                (mine.email, mine.email_kind) = (email, kind);
                mine.emails.retain(|e| !e.value.eq_ignore_ascii_case(&mine.email));
                crate::db::contacts::upsert_contact(conn, &mine)
            }
        }
        (Some(mut mine), _) => {
            let led = led_by(f, &lead, all);
            mine.email = led.emails[0].value.clone();
            set_fields(&mut mine, &led, photo, book, href, &now);
            crate::db::contacts::upsert_contact(conn, &mine)
        }
        (None, Some(other)) if other.book_id.is_some() || !writable => {
            // Google's: the card's first address no contact has goes first
            // (one person's address another person of the book has too).
            // CardDAV's go by their first address only.
            let Some(free) = all.then(|| free_address(conn, &f.emails)).transpose()?.flatten() else { return Ok(()) };
            let led = led_by(f, &free, true);
            let (id, extra) = card_contact_id(conn, book, href)?;
            let mut c = Contact { id, email: free, source: "carddav".into(), created_at: now.clone(), ..Contact::default() };
            set_fields(&mut c, &led, photo, book, href, &now);
            made_from_card(conn, &c, extra)
        }
        (None, Some(other)) => {
            let led = led_by(f, &other.email, all);
            take_over(conn, other, &led, photo, book, href, &now)
        }
        (None, None) => {
            let (id, extra) = card_contact_id(conn, book, href)?;
            let mut c = Contact { id, email: lead, source: "carddav".into(), created_at: now.clone(), ..Contact::default() };
            set_fields(&mut c, f, card.photo.as_ref(), book, href, &now);
            made_from_card(conn, &c, extra)
        }
    }
}

/// The contact for a card without an address (only a phone number, a name
/// or a company): always one of its own, found by its card (`book_id`,
/// `card_href`; a Google person's resource name), never by matching. Matching
/// is by address only, so it neither takes over a contact of Rave's own nor
/// is taken over. A contact of Rave's own the card took over while it had an
/// address is let go of first ([`release`]: it gets its own fields back), as
/// when a card's first address changes.
fn contact_without_address(conn: &Connection, book: i64, href: &str, card: &vcard::Card) -> Result<(), String> {
    let now = now_text(conn)?;
    let mut linked = contact_of_card(conn, book, href)?;
    if let Some(mine) = &linked
        && OwnFields::of_contact(conn, &mine.id)?.is_some()
    {
        release(conn, "id = ?1", [&mine.id])?;
        linked = None;
    }
    let (mut c, extra) = match linked {
        Some(c) => (c, Kept::default()),
        None => {
            let (id, extra) = card_contact_id(conn, book, href)?;
            (Contact { id, source: "carddav".into(), created_at: now.clone(), ..Contact::default() }, extra)
        }
    };
    c.email = String::new();
    set_fields(&mut c, &card.fields, card.photo.as_ref(), book, href, &now);
    made_from_card(conn, &c, extra)
}

/// Store a vCard and its contact.
pub fn put_card(conn: &Connection, book: i64, href: &str, path: &str, etag: Option<&str>, raw: &str) -> Result<(), String> {
    let card = vcard::parse(raw);
    conn.execute(
        "INSERT INTO card_objects (book_id, href, url_path, etag, uid, raw) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (book_id, href) DO UPDATE SET url_path = excluded.url_path, etag = excluded.etag, uid = excluded.uid, raw = excluded.raw",
        params![book, href, path, etag, card.as_ref().and_then(|c| c.uid.clone()), raw],
    )
    .map_err(|e| e.to_string())?;
    apply_card(conn, book, href, card.as_ref())
}

pub fn remove_card(conn: &Connection, book: i64, href: &str) -> Result<(), String> {
    conn.execute("DELETE FROM card_objects WHERE book_id = ?1 AND href = ?2", params![book, href]).map_err(|e| e.to_string())?;
    drop_card(conn, book, href)
}

/// Forget an address book, its cards and the contacts made from them.
pub fn remove_book(conn: &Connection, book: i64) -> Result<(), String> {
    forget_cards(conn, book)?;
    conn.execute("DELETE FROM card_books WHERE id = ?1", [book]).map_err(|e| e.to_string())?;
    Ok(())
}

/// An address book goes from Rave (its account's Contacts switched off, or
/// the account removed); nothing changes on the server. `keep`: its contacts
/// stay as Rave's own, as they are now (with their photos); otherwise they
/// are forgotten as when a CardDAV book is switched off ([`forget_cards`]:
/// contacts that were Rave's own before are Rave's own again).
pub fn detach_book(conn: &Connection, book: i64, keep: bool, source: &str) -> Result<(), String> {
    if keep {
        let linked: Vec<(String, String)> = {
            let mut st = conn
                .prepare("SELECT c.id, o.raw FROM contacts c JOIN card_objects o ON o.book_id = c.book_id AND o.href = c.card_href WHERE c.book_id = ?1")
                .map_err(|e| e.to_string())?;
            st.query_map([book], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?
        };
        for (id, raw) in linked {
            match vcard::parse(&raw).and_then(|c| c.photo) {
                Some(photo) => conn.execute(
                    "INSERT INTO contact_photos (contact_id, mime, data, version) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (contact_id) DO UPDATE SET mime = excluded.mime, data = excluded.data, version = excluded.version",
                    params![id, photo.mime, photo.data, photo.version()],
                ),
                None => conn.execute("DELETE FROM contact_photos WHERE contact_id = ?1", [&id]),
            }
            .map_err(|e| e.to_string())?;
        }
        // Made from a card: now Rave's own, named after where it came from.
        conn.execute(
            "UPDATE contacts SET book_id = NULL, card_href = NULL, local_fields = NULL, local_extra = NULL, card_read = 0,
                    source = CASE WHEN source = 'carddav' THEN ?2 ELSE source END
             WHERE book_id = ?1",
            params![book, source],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM card_objects WHERE book_id = ?1", [book]).map_err(|e| e.to_string())?;
    } else {
        forget_cards(conn, book)?;
    }
    conn.execute("DELETE FROM card_books WHERE id = ?1", [book]).map_err(|e| e.to_string())?;
    Ok(())
}

/// A book's cards and the contacts made from them forgotten (contacts that
/// were Rave's own before are Rave's own again); the next sync starts over.
pub fn forget_cards(conn: &Connection, book: i64) -> Result<(), String> {
    remember_card_contacts(conn, "c.book_id = ?1", [book])?;
    conn.execute("DELETE FROM contacts WHERE book_id = ?1 AND source = 'carddav'", [book]).map_err(|e| e.to_string())?;
    release(conn, "book_id = ?1", [book])?;
    conn.execute("DELETE FROM card_objects WHERE book_id = ?1", [book]).map_err(|e| e.to_string())?;
    conn.execute("UPDATE card_books SET sync_token = NULL, ctag = NULL, synced_at = NULL WHERE id = ?1", [book]).map_err(|e| e.to_string())?;
    Ok(())
}

/// One address book of an account on (synced from the next sync, which is
/// now) or off (its contacts forgotten in Rave; nothing changes on the
/// server). Returns whether the account has that book.
pub fn set_book(conn: &Connection, source: i64, book: i64, on: bool) -> Result<bool, String> {
    let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
    let found = tx
        .execute("UPDATE card_books SET enabled = ?3 WHERE id = ?2 AND source_id = ?1", params![source, book, on as i64])
        .map_err(|e| e.to_string())?
        > 0;
    if found {
        if on {
            tx.execute(
                "UPDATE cal_sources SET next_sync_at = CASE WHEN status = 'needs_auth' THEN next_sync_at ELSE 0 END WHERE id = ?1",
                [source],
            )
            .map_err(|e| e.to_string())?;
        } else {
            forget_cards(&tx, book)?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(found)
}

/// Forget every address book of an account (its contacts as in [`drop_card`]).
pub fn remove_books(conn: &Connection, source: i64) -> Result<(), String> {
    let ids: Vec<i64> = {
        let mut st = conn.prepare("SELECT id FROM card_books WHERE source_id = ?1").map_err(|e| e.to_string())?;
        st.query_map([source], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    for id in ids {
        remove_book(conn, id)?;
    }
    Ok(())
}

/// Contacts off: the books forgotten, the switch and its status cleared.
pub fn disable(conn: &Connection, source: i64) -> Result<bool, String> {
    let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
    remove_books(&tx, source)?;
    let n = tx
        .execute(
            "UPDATE cal_sources SET contacts = 0, card_home_url = NULL, card_status = NULL, card_error = NULL, card_error_detail = NULL,
                    card_last_ok_at = NULL WHERE id = ?1 AND kind = 'caldav'",
            [source],
        )
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n > 0)
}

#[cfg(test)]
#[path = "address_books_tests.rs"]
mod tests;
