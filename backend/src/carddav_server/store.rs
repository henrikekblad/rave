//! What the CardDAV server serves: the address books, their cards with
//! ETags, and the vCards of Rave's own contacts and groups.
//!
//! - **Rave's own contacts** (`contacts.book_id IS NULL`) are written as
//!   vCard 3.0 from their fields ([`own_card`]): the same card the contact
//!   form's book writes ([`vcard::new_card`]) without `REV`, so a card
//!   changes only when what it shows does. `UID` is the contact's id, or the
//!   one a phone gave the card when that differs (`own_cards.uid`). The card
//!   a phone wrote is kept (`own_cards.raw`, V164) and served again with
//!   only what Rave now has differently rewritten ([`own_card`]): what Rave
//!   models is always as Rave has it (an edit in Rave wins), and the rest,
//!   the way the phone wrote what Rave models too (a structured `N`, `ORG`
//!   units, labels), as the phone left it. The photo
//!   (`contact_photos`) goes inline when the card is sent; the ETag counts
//!   its version, not its bytes.
//! - **Groups** (`contact_groups`) are cards of their own in that book, as
//!   Apple writes them (`X-ADDRESSBOOKSERVER-KIND:group`, a
//!   `X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:<uid>` per member of Rave's own;
//!   members in other books are Rave's only, see the module docs).
//! - **Address-book contacts** (a CardDAV account's book, a Google account's)
//!   are their stored vCard (`card_objects.raw`) as the book's server keeps
//!   it, with what contacts merged into them brought added ([`book_card`]):
//!   the phone sees those entries and sends them back, so a phone's edit
//!   keeps them, and taking one out on the phone removes it.
//! - Every card is named after its contact or group: `<id>.vcf`.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use crate::contacts::vcard::{self, Fields};
use crate::db::contacts::{Contact, Entry};

/// The collection of Rave's own contacts.
pub const OWN: &str = "contacts";
/// Prefix of an address book's collection (`book-<card_books.id>`).
pub const BOOK: &str = "book-";
/// The extension of every card's name.
pub const EXT: &str = ".vcf";

/// Where an address book's cards come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Rave's own contacts and groups.
    Own,
    /// An address book of a calendar & contacts account or a Google account.
    Book { id: i64, google: bool },
}

/// An address book as served.
#[derive(Debug, Clone)]
pub struct Coll {
    /// The path segment.
    pub name: String,
    pub display: String,
    pub description: String,
    pub source: Source,
    /// Whether a client may write to it (set by the caller: a book only when
    /// its server lets the user write and Rave can reach it).
    pub writable: bool,
}

/// One card of an address book.
#[derive(Debug, Clone)]
pub struct Item {
    /// The resource name (`<id>.vcf`).
    pub name: String,
    /// The contact's or group's id.
    pub id: String,
    pub group: bool,
    pub etag: String,
    /// The card as sent, but for the photo of one of Rave's own contacts
    /// (`photo` names it; [`with_photo`] adds it).
    pub card: String,
    pub photo: bool,
}

/// A short hash as hex.
pub fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The resource name of a contact or group id.
pub fn name_of(id: &str) -> String {
    format!("{id}{EXT}")
}

/// The id a resource name stands for (`None`: not a card's name).
pub fn id_of(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(EXT).or_else(|| name.strip_suffix(".VCF"))?;
    id_ok(stem).then_some(stem)
}

/// Whether a client may name a new card `<id>.vcf`: the id becomes the
/// contact's (or group's) id, which Rave also writes into URLs, so only
/// the characters UUIDs and clients' own names use.
pub fn id_ok(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@' | b'+' | b'='))
        && !id.starts_with('.')
}

/// The fields a contact shows (as the contact form has them).
pub fn fields_of(c: &Contact) -> Fields {
    Fields {
        name: c.name.clone(),
        emails: std::iter::once(Entry { value: c.email.clone(), kind: c.email_kind.clone() }).chain(c.emails.iter().cloned()).collect(),
        phones: c.phones.clone(),
        company: c.company.clone(),
        notes: c.notes.clone(),
        birthday: c.birthday.clone(),
        addresses: c.addresses.clone(),
    }
    .cleaned()
}

/// What a phone wrote on one of Rave's own contacts that Rave keeps
/// (`own_cards`, V164).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    /// The card's `UID`, when it is not the contact's id.
    pub uid: Option<String>,
    /// The card as the phone sent it, without its photo.
    pub raw: String,
}

/// The vCard of one of Rave's own contacts, without its photo.
///
/// - Written by a phone (`kept`): the card it sent, each property Rave models
///   changed only where Rave has something else now ([`vcard::edit_without_rev`]),
///   so a round trip leaves the phone's lines as written (a structured `N`,
///   `ORG` units, `X-ABShowAs`, `LABEL`, a `PHOTO` by URL, its `UID`, other
///   apps' lines) and an edit in Rave still wins.
/// - Otherwise: what the contact form's book writes for it, without `REV` (a
///   card that changes only when the contact does).
pub fn own_card(c: &Contact, kept: Option<&Kept>) -> String {
    let uid = kept.and_then(|k| k.uid.as_deref()).unwrap_or(&c.id);
    if let Some(k) = kept.filter(|k| vcard::parse(&k.raw).is_some()) {
        let card = vcard::edit_without_rev(&k.raw, &fields_of(c)).unwrap_or_else(|| k.raw.clone());
        if has_property(&card, "UID") {
            return card;
        }
        return vcard::with_lines(&card, &[vec![format!("UID:{}", vcard::escape(uid))]]).unwrap_or(card);
    }
    let card = vcard::new_card(uid, &fields_of(c), chrono::DateTime::<chrono::Utc>::from_timestamp(0, 0).unwrap_or_default());
    card.split("\r\n").filter(|l| !l.is_empty() && !l.starts_with("REV:")).fold(String::new(), |mut out, l| {
        out.push_str(l);
        out.push_str("\r\n");
        out
    })
}

/// An address book's card as served: the card its server keeps, with the
/// entries contacts merged into it brought (`contacts.local_extra`, kept in
/// Rave only) added. A phone sees them, so it sends them back: on a PUT
/// those it kept stay Rave's and those it took out go
/// (`contacts::write::save_contact`), and none of them reach the server.
pub fn book_card(raw: &str, extra: &crate::db::contacts::LocalExtra) -> String {
    let Some(card) = vcard::parse(raw) else { return raw.to_string() };
    let mut f = card.fields;
    extra.add(&mut f.emails, &mut f.phones, &mut f.addresses);
    vcard::edit_without_rev(raw, &f).unwrap_or_else(|| raw.to_string())
}

/// What is kept of the cards phones wrote, by contact id.
pub fn kept_cards(c: &Connection) -> Result<HashMap<String, Kept>, String> {
    let mut st = c.prepare("SELECT contact_id, uid, raw FROM own_cards").map_err(|e| e.to_string())?;
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, Kept { uid: r.get(1)?, raw: r.get(2)? })))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

/// Keep the card a phone wrote for contact `id` of Rave's own, without an
/// inline photo (`contact_photos` has it; one by URL stays), and its `UID`
/// when not the id: the card is served from it ([`own_card`]). The next card
/// written replaces it.
pub fn put_own_card(c: &Connection, id: &str, uid: Option<&str>, sent: &str) -> Result<(), String> {
    let uid = uid.map(str::trim).filter(|u| !u.is_empty() && *u != id);
    let raw = vcard::without_inline_photos(sent);
    c.execute(
        "INSERT INTO own_cards (contact_id, uid, raw) VALUES (?1, ?2, ?3)
         ON CONFLICT (contact_id) DO UPDATE SET uid = excluded.uid, raw = excluded.raw",
        params![id, uid, raw],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A group's vCard (Apple's form, which DAVx⁵ and iOS read): its name and
/// its members by `UID` (Rave's own contacts' `UID` is their id).
pub fn group_card(id: &str, name: &str, members: &[String]) -> String {
    let mut lines = vec![
        "BEGIN:VCARD".to_string(),
        "VERSION:3.0".to_string(),
        "PRODID:-//Rave//EN".to_string(),
        format!("UID:{}", vcard::escape(id)),
        format!("FN:{}", vcard::escape(name)),
        format!("N:{};;;;", vcard::escape(name)),
        "X-ADDRESSBOOKSERVER-KIND:group".to_string(),
    ];
    for m in members {
        lines.push(format!("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:{m}"));
    }
    lines.push("END:VCARD".to_string());
    lines.iter().fold(String::new(), |mut out, l| {
        out.push_str(&vcard::fold(l));
        out.push_str("\r\n");
        out
    })
}

/// `card` with the photo of contact `id` inline, when it has one (in place
/// of a photo by URL the card may name).
pub fn with_photo(c: &Connection, id: &str, card: &str) -> Result<String, String> {
    Ok(match crate::contacts::address_books::contact_photo(c, id)? {
        Some(p) => vcard::with_photo(&vcard::without_property(card, "PHOTO"), &p),
        None => card.to_string(),
    })
}

/// The card as a client gets it.
pub fn body(c: &Connection, item: &Item) -> Result<String, String> {
    if item.photo { with_photo(c, &item.id, &item.card) } else { Ok(item.card.clone()) }
}

/// The address books: Rave's own contacts, then each address book of an
/// account with Contacts on (`contacts::address_books::contact_books`).
/// `writable` is false for the books here; the caller sets it.
pub fn collections(c: &Connection) -> Result<Vec<Coll>, String> {
    let mut out = vec![Coll {
        name: OWN.to_string(),
        display: "Rave".to_string(),
        description: "Contacts kept in Rave".to_string(),
        source: Source::Own,
        writable: true,
    }];
    for b in crate::contacts::address_books::contact_books(c)? {
        out.push(Coll {
            name: format!("{BOOK}{}", b.id),
            display: format!("{} ({})", b.name, b.account),
            description: b.account.clone(),
            source: Source::Book { id: b.id, google: b.kind == "google" },
            writable: b.can_write,
        });
    }
    Ok(out)
}

/// The address book of a collection name (`None`: no such book).
pub fn collection(c: &Connection, name: &str) -> Result<Option<Coll>, String> {
    if name != OWN && !name.strip_prefix(BOOK).is_some_and(|id| id.parse::<i64>().is_ok_and(|n| n > 0)) {
        return Ok(None);
    }
    Ok(collections(c)?.into_iter().find(|coll| coll.name == name))
}

fn own_contacts(c: &Connection) -> Result<Vec<Contact>, String> {
    let mut st = c
        .prepare(&format!("SELECT {} FROM contacts WHERE book_id IS NULL ORDER BY id", crate::db::contacts::CONTACT_SELECT_COLS))
        .map_err(|e| e.to_string())?;
    st.query_map([], crate::db::contacts::row_to_contact).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// Each group (id → name) and its members of Rave's own (by id, sorted).
pub fn own_groups(c: &Connection) -> Result<BTreeMap<String, (String, Vec<String>)>, String> {
    let mut out: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut st = c.prepare("SELECT id, name FROM contact_groups").map_err(|e| e.to_string())?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())? {
        let (id, name) = row.map_err(|e| e.to_string())?;
        out.insert(id, (name, Vec::new()));
    }
    let mut st = c
        .prepare(
            "SELECT m.group_id, m.contact_id FROM contact_group_members m JOIN contacts c ON c.id = m.contact_id
             WHERE c.book_id IS NULL ORDER BY m.contact_id",
        )
        .map_err(|e| e.to_string())?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())? {
        let (group, contact) = row.map_err(|e| e.to_string())?;
        if let Some((_, members)) = out.get_mut(&group) {
            members.push(contact);
        }
    }
    Ok(out)
}

/// Every card of an address book, sorted by name.
pub fn list(c: &Connection, coll: &Coll) -> Result<Vec<Item>, String> {
    let mut out: Vec<Item> = Vec::new();
    match coll.source {
        Source::Own => {
            let kept = kept_cards(c)?;
            for contact in own_contacts(c)? {
                let card = own_card(&contact, kept.get(&contact.id));
                let etag = digest(&[&card, &contact.photo]);
                out.push(Item { name: name_of(&contact.id), id: contact.id, group: false, etag, card, photo: !contact.photo.is_empty() });
            }
            let taken: std::collections::HashSet<String> = out.iter().map(|i| i.name.clone()).collect();
            // Members by the UID their cards have.
            let uid_of = |m: String| kept.get(&m).and_then(|k| k.uid.clone()).unwrap_or(m);
            for (id, (name, members)) in own_groups(c)? {
                let card = group_card(&id, &name, &members.into_iter().map(uid_of).collect::<Vec<_>>());
                // A group whose id is a contact's (never made so by Rave) is left out.
                if taken.contains(&name_of(&id)) {
                    continue;
                }
                out.push(Item { name: name_of(&id), etag: digest(&[&card]), id, group: true, card, photo: false });
            }
        }
        Source::Book { id, .. } => {
            let mut st = c
                .prepare(
                    "SELECT c.id, o.raw, c.local_extra FROM contacts c JOIN card_objects o ON o.book_id = c.book_id AND o.href = c.card_href
                     WHERE c.book_id = ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (contact, raw, extra) = row.map_err(|e| e.to_string())?;
                let card = match crate::db::contacts::LocalExtra::from_column(extra.as_deref()) {
                    Some(x) => book_card(&raw, &x),
                    None => raw,
                };
                out.push(Item { name: name_of(&contact), etag: digest(&[&card]), id: contact, group: false, card, photo: false });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Where an id is used already: a contact (in which book), or a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Contact(Option<i64>),
    Group,
}

pub fn taken(c: &Connection, id: &str) -> Result<Option<Taken>, String> {
    use rusqlite::OptionalExtension;
    if let Some(book) = c.query_row("SELECT book_id FROM contacts WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0)).optional().map_err(|e| e.to_string())? {
        return Ok(Some(Taken::Contact(book)));
    }
    let group = c.query_row("SELECT 1 FROM contact_groups WHERE id = ?1", [id], |_| Ok(())).optional().map_err(|e| e.to_string())?;
    Ok(group.map(|_| Taken::Group))
}

/// The state of an address book for sync tokens: each card's ETag by name.
pub fn state(items: &[Item]) -> BTreeMap<String, String> {
    items.iter().map(|i| (i.name.clone(), i.etag.clone())).collect()
}

/// Every card of an address book ([`list`]), and its sync log brought up
/// to them ([`sync::record`], in a write of its own only when they differ
/// from what the log has).
///
/// [`sync::record`]: super::sync::record
pub fn list_logged(c: &Connection, coll: &Coll) -> Result<(Vec<Item>, super::sync::Pos), String> {
    let items = list(c, coll)?;
    if let Some(p) = super::sync::current(c, &coll.name, &state(&items))? {
        return Ok((items, p));
    }
    crate::db::write_atomic(c, |tx| {
        // Listed again inside the write: what is recorded is what is there.
        let items = list(tx, coll)?;
        let p = super::sync::record(tx, &coll.name, &state(&items), chrono::Utc::now().timestamp())?;
        Ok((items, p))
    })
}

// ---------------------------------------------------------------------------
// Writes of Rave's own (the contact itself goes through contacts::write)
// ---------------------------------------------------------------------------

/// Why a group card was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum GroupRefusal {
    /// Another group has that name.
    NameTaken,
    /// No name.
    Unnamed,
}

/// Make or change group `id` from a client's card: its name and its members
/// of Rave's own (by `UID`: their id, or the one their card has); members
/// in address books stay as they are. Returns whether it was made.
pub fn put_group(c: &Connection, id: &str, name: &str, members: &[String]) -> Result<Result<bool, GroupRefusal>, String> {
    use rusqlite::OptionalExtension;
    let name = name.trim();
    if name.is_empty() {
        return Ok(Err(GroupRefusal::Unnamed));
    }
    let name = crate::calendar::ics::clip_chars(name, 200);
    let other: Option<String> = c.query_row("SELECT id FROM contact_groups WHERE name = ?1 AND id <> ?2", params![name, id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if other.is_some() {
        return Ok(Err(GroupRefusal::NameTaken));
    }
    let had: Option<String> = c.query_row("SELECT name FROM contact_groups WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    let made = match had {
        None => {
            crate::db::contact_groups::create_group(c, id, &name)?;
            true
        }
        Some(old) => {
            if old != name {
                crate::db::contact_groups::update_group(c, id, &name)?;
            }
            false
        }
    };
    let own: std::collections::HashSet<String> = own_contacts_ids(c)?;
    let by_uid: HashMap<String, String> = kept_cards(c)?.into_iter().filter_map(|(id, k)| k.uid.map(|u| (u, id))).collect();
    let wanted: std::collections::HashSet<&str> =
        members.iter().map(|m| by_uid.get(m).unwrap_or(m).as_str()).filter(|m| own.contains(*m)).collect();
    let current: Vec<String> = own_groups(c)?.remove(id).map(|(_, m)| m).unwrap_or_default();
    for m in &current {
        if !wanted.contains(m.as_str()) {
            crate::db::contact_groups::remove_member(c, id, m)?;
        }
    }
    for m in wanted {
        if !current.iter().any(|x| x == m) {
            crate::db::contact_groups::add_member(c, id, m)?;
        }
    }
    Ok(Ok(made))
}

fn own_contacts_ids(c: &Connection) -> Result<std::collections::HashSet<String>, String> {
    let mut st = c.prepare("SELECT id FROM contacts WHERE book_id IS NULL").map_err(|e| e.to_string())?;
    st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// The photo of one of Rave's own contacts from a client's card: a photo
/// the card holds is kept (`contact_photos`); a card without any `PHOTO`
/// line takes the photo away; one Rave cannot read (a URL, an image type
/// it does not show) leaves it as it was.
pub fn put_own_photo(c: &Connection, id: &str, photo: Option<&vcard::Photo>, raw: &str) -> Result<(), String> {
    match photo {
        Some(p) => {
            c.execute(
                "INSERT INTO contact_photos (contact_id, mime, data, version) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (contact_id) DO UPDATE SET mime = excluded.mime, data = excluded.data, version = excluded.version",
                params![id, p.mime, p.data, p.version()],
            )
            .map_err(|e| e.to_string())?;
            c.execute("UPDATE contacts SET photo = ?2 WHERE id = ?1 AND book_id IS NULL", params![id, p.version()]).map_err(|e| e.to_string())?;
        }
        None if !has_property(raw, "PHOTO") => {
            c.execute("DELETE FROM contact_photos WHERE contact_id = ?1", [id]).map_err(|e| e.to_string())?;
            c.execute("UPDATE contacts SET photo = '' WHERE id = ?1 AND book_id IS NULL", [id]).map_err(|e| e.to_string())?;
        }
        None => {}
    }
    Ok(())
}

/// Give a contact just made in an address book the id the client named its
/// card after, so the card is where the client put it. Nothing names a new
/// contact yet (groups, photos, links come later).
pub fn rename_contact(c: &Connection, from: &str, to: &str) -> Result<(), String> {
    if from != to {
        c.execute("UPDATE contacts SET id = ?2 WHERE id = ?1", params![from, to]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Reading clients' cards
// ---------------------------------------------------------------------------

/// The content lines of the first vCard in `raw`, unfolded: (name without
/// its group, upper case; parameters; value).
pub fn lines(raw: &str) -> Vec<(String, String, String)> {
    let unfolded = raw.replace("\r\n ", "").replace("\r\n\t", "").replace("\n ", "").replace("\n\t", "");
    let mut out = Vec::new();
    let mut inside = false;
    for line in unfolded.lines() {
        let line = line.trim_end_matches('\r');
        let Some((head, value)) = split_head(line) else { continue };
        let mut parts = head.splitn(2, ';');
        let full = parts.next().unwrap_or_default();
        let params = parts.next().unwrap_or_default().to_string();
        let name = full.rsplit('.').next().unwrap_or_default().trim().to_ascii_uppercase();
        if name == "BEGIN" && value.trim().eq_ignore_ascii_case("VCARD") {
            inside = true;
            continue;
        }
        if name == "END" && value.trim().eq_ignore_ascii_case("VCARD") {
            break;
        }
        if inside {
            out.push((name, params, value.to_string()));
        }
    }
    out
}

/// A content line's name and parameters, and its value (the first `:` not
/// inside a quoted parameter value).
fn split_head(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some((&line[..i], &line[i + 1..])),
            _ => {}
        }
    }
    None
}

/// Whether the first vCard in `raw` has property `name`.
pub fn has_property(raw: &str, name: &str) -> bool {
    lines(raw).iter().any(|(n, _, _)| n == name)
}

/// The members a group card names (`X-ADDRESSBOOKSERVER-MEMBER`, vCard 4.0's
/// `MEMBER`), as `UID`s: `urn:uuid:` taken off.
pub fn group_members(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (name, _, value) in lines(raw) {
        if name == "X-ADDRESSBOOKSERVER-MEMBER" || name == "MEMBER" {
            let v = value.trim();
            let v = if v.len() >= 9 && v[..9].eq_ignore_ascii_case("urn:uuid:") { &v[9..] } else { v };
            if !v.is_empty() && !out.iter().any(|m| m == v) {
                out.push(v.to_string());
            }
        }
    }
    out
}

/// Each property's values in the first vCard of `raw` (by upper-case name), for
/// addressbook-query filters.
pub fn values(raw: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for (name, _, value) in lines(raw) {
        out.entry(name).or_default().push(vcard::unescape(&value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_ids() {
        assert_eq!(id_of("4F1C2D7E-AAAA-BBBB.vcf"), Some("4F1C2D7E-AAAA-BBBB"));
        assert_eq!(id_of("x.VCF"), Some("x"));
        assert_eq!(id_of("x.ics"), None);
        assert_eq!(id_of(".vcf"), None);
        assert_eq!(id_of("a b.vcf"), None);
        assert_eq!(id_of(".hidden.vcf"), None);
        assert!(id_ok("alice@example.com") && !id_ok(&"a".repeat(129)));
        assert_eq!(name_of("abc"), "abc.vcf");
    }

    #[test]
    fn own_cards_have_no_rev_and_groups_list_members() {
        let c = Contact { id: "c1".into(), name: "Alice Example".into(), email: "alice@example.com".into(), company: "Example Ltd".into(), ..Default::default() };
        let card = own_card(&c, None);
        assert!(card.starts_with("BEGIN:VCARD\r\nVERSION:3.0\r\n") && card.ends_with("END:VCARD\r\n"), "{card}");
        assert!(card.contains("UID:c1\r\n") && card.contains("FN:Alice Example\r\n") && card.contains("ORG:Example Ltd\r\n"));
        assert!(!card.contains("REV:"));
        assert_eq!(own_card(&c, None), card, "the same card every time");
        // What a phone wrote that Rave does not model rides along; what Rave models is Rave's.
        let kept = Kept {
            uid: Some("phone-uid".into()),
            raw: "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:phone-uid\r\nFN:Old Name\r\nNICKNAME:Al\r\nitem1.URL:https://example.com\r\nitem1.X-ABLabel:site\r\nX-EXAMPLE-APP:1\r\nEND:VCARD\r\n".into(),
        };
        let card = own_card(&c, Some(&kept));
        assert!(card.contains("UID:phone-uid\r\n") && !card.contains("UID:c1") && card.contains("FN:Alice Example\r\n") && !card.contains("Old Name"), "{card}");
        assert!(card.contains("NICKNAME:Al\r\n") && card.contains("item1.URL:https://example.com\r\nitem1.X-ABLabel:site\r\n") && card.contains("X-EXAMPLE-APP:1\r\n"), "{card}");
        assert!(card.ends_with("END:VCARD\r\n"), "{card}");
        let g = group_card("g1", "Friends", &["c1".into(), "c2".into()]);
        assert!(g.contains("X-ADDRESSBOOKSERVER-KIND:group\r\n") && g.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:c2\r\n"));
        assert_eq!(group_members(&g), vec!["c1".to_string(), "c2".to_string()]);
        let v4 = "BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:Team\r\nMEMBER:urn:uuid:a\r\nMEMBER:URN:UUID:b\r\nMEMBER:urn:uuid:a\r\nEND:VCARD\r\n";
        assert_eq!(group_members(v4), vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn a_kept_card_is_served_as_written_but_for_what_rave_changed() {
        let raw = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Example;Alice;Marie;Dr.;\r\nFN:Alice Example\r\nORG:Example Ltd;Sales\r\nX-ABShowAs:COMPANY\r\n\
EMAIL;type=INTERNET;type=pref:alice@example.com\r\nPHOTO;VALUE=uri:https://example.com/a.jpg\r\nREV:2026-01-01T00:00:00Z\r\nUID:u1\r\nEND:VCARD\r\n";
        let kept = Kept { uid: Some("u1".into()), raw: raw.into() };
        let mut c = Contact { id: "c1".into(), name: "Alice Example".into(), email: "alice@example.com".into(), company: "Example Ltd".into(), ..Default::default() };
        assert_eq!(own_card(&c, Some(&kept)), raw, "nothing changed: as written");
        c.notes = "Hi".into();
        let card = own_card(&c, Some(&kept));
        assert!(card.contains("NOTE:Hi\r\n") && card.contains("N:Example;Alice;Marie;Dr.;\r\n") && card.contains("ORG:Example Ltd;Sales\r\n"), "{card}");
        assert!(card.contains("X-ABShowAs:COMPANY\r\n") && card.contains("PHOTO;VALUE=uri:https://example.com/a.jpg\r\n") && !card.contains("REV:"), "{card}");
        // A kept card without a UID gets one.
        let kept = Kept { uid: None, raw: raw.replace("UID:u1\r\n", "") };
        assert!(own_card(&c, Some(&kept)).contains("UID:c1\r\n"));
        // Only an inline photo is left out of what is kept.
        let inline = raw.replace("PHOTO;VALUE=uri:https://example.com/a.jpg", "PHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgo=");
        assert!(!vcard::without_inline_photos(&inline).contains("PHOTO"));
        assert!(vcard::without_inline_photos(raw).contains("PHOTO;VALUE=uri:"));
    }

    #[test]
    fn a_book_card_shows_what_merges_brought() {
        let raw = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:bob-uid\r\nFN:Bob Example\r\nEMAIL:bob@example.com\r\nNICKNAME:Bobby\r\nEND:VCARD\r\n";
        let extra = crate::db::contacts::LocalExtra { emails: vec!["bob@work.example.org".into(), "BOB@example.com".into()], phones: vec!["+1 555 0199".into()], addresses: vec![] };
        let card = book_card(raw, &extra);
        assert!(card.contains("EMAIL:bob@example.com\r\n") && card.contains("bob@work.example.org") && card.contains("+1 555 0199"), "{card}");
        assert_eq!(card.matches("EMAIL").count(), 2, "one it has already is not added again: {card}");
        assert!(card.contains("NICKNAME:Bobby\r\n") && card.contains("VERSION:4.0\r\n") && !card.contains("REV:"), "{card}");
        assert_eq!(book_card(raw, &crate::db::contacts::LocalExtra::default()), raw);
    }

    #[test]
    fn lines_are_unfolded_and_grouped_names_read() {
        let raw = "BEGIN:VCARD\r\nVERSION:3.0\r\nitem1.EMAIL;TYPE=\"a:b\":bob@exa\r\n mple.com\r\nNOTE:x\\, y\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Other\r\nEND:VCARD\r\n";
        let l = lines(raw);
        assert_eq!(l[1], ("EMAIL".to_string(), "TYPE=\"a:b\"".to_string(), "bob@example.com".to_string()));
        let v = values(raw);
        assert_eq!(v["NOTE"], vec!["x, y".to_string()]);
        assert!(!v.contains_key("FN"), "only the first card");
        assert!(has_property(raw, "NOTE") && !has_property(raw, "PHOTO"));
    }
}
