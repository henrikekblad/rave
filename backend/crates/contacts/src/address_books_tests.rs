//! What is kept of a book's cards and the contacts made from them, on a
//! migrated database (no server): which contact a card takes over, cards
//! without an address, cards kept without a contact, ids kept across a book
//! switched off and on, stars. The sync against a CardDAV server is tested
//! in the server (`contacts::address_books::tests`).

use super::*;
use crate::db::contacts::{Contact, Entry};

fn local(id: &str, email: &str, name: &str) -> Contact {
    Contact { id: id.into(), email: email.into(), name: name.into(), is_favorite: true, contact_count: 7, source: "manual".into(), ..Contact::default() }
}

// ---------------------------------------------------------------------------
// Matching cards to contacts, on the database alone
// ---------------------------------------------------------------------------

/// A migrated database with one address book (CardDAV, or Google's when
/// `google`), writable unless `read_only`.
fn book_db(google: bool, read_only: bool) -> (rusqlite::Connection, i64) {
    let conn = db::pool::open_test_db();
    conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    let (source, gid): (Option<i64>, Option<i64>) = if google { (None, Some(1)) } else { (Some(1), None) };
    conn.execute(
        "INSERT INTO card_books (source_id, google_id, remote_id, name, can_write) VALUES (?1, ?2, 'book', 'Book', ?3)",
        rusqlite::params![source, gid, !read_only as i64],
    )
    .unwrap();
    let book = conn.last_insert_rowid();
    (conn, book)
}

fn own_at(id: &str, email: &str, created: &str) -> Contact {
    Contact { created_at: created.into(), ..local(id, email, id) }
}

fn card(uid: &str, emails: &[&str]) -> String {
    let mails: String = emails.iter().map(|e| format!("EMAIL:{e}\r\n")).collect();
    format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\nFN:Card {uid}\r\n{mails}END:VCARD\r\n")
}

fn apply(conn: &rusqlite::Connection, book: i64, uid: &str, emails: &[&str]) {
    let raw = card(uid, emails);
    conn.execute(
        "INSERT INTO card_objects (book_id, href, url_path, raw) VALUES (?1, ?2, ?2, ?3) ON CONFLICT (book_id, href) DO UPDATE SET raw = excluded.raw",
        rusqlite::params![book, uid, raw],
    )
    .unwrap();
    apply_card(conn, book, uid, vcard::parse(&raw).as_ref()).unwrap();
}

fn by_id(conn: &rusqlite::Connection, id: &str) -> Option<Contact> {
    crate::db::contacts::get_contact(conn, id).unwrap()
}

fn all_emails(conn: &rusqlite::Connection) -> Vec<String> {
    let mut v: Vec<String> = crate::db::contacts::list_contacts(conn, None, 100, 0).unwrap().into_iter().map(|c| c.email).collect();
    v.sort();
    v
}

#[test]
fn a_card_takes_over_the_very_address_or_the_oldest_and_keeps_its_spelling_never_deleting_a_twin() {
    let (conn, book) = book_db(false, false);
    crate::db::contacts::upsert_contact(&conn, &own_at("lower", "bo@example.com", "2020-01-01 00:00:00")).unwrap();
    crate::db::contacts::upsert_contact(&conn, &own_at("mixed", "Bo@Example.com", "2021-01-01 00:00:00")).unwrap();
    // The very address: that contact, the other untouched.
    apply(&conn, book, "c1", &["Bo@Example.com"]);
    let mixed = by_id(&conn, "mixed").unwrap();
    assert_eq!((mixed.book_id, mixed.email.as_str()), (Some(book), "Bo@Example.com"));
    let lower = by_id(&conn, "lower").unwrap();
    assert_eq!((lower.book_id, lower.email.as_str(), lower.name.as_str()), (None, "bo@example.com", "lower"));
    // Neither spelling: the oldest, which keeps its own spelling.
    apply(&conn, book, "c2", &["BO@EXAMPLE.COM"]);
    let lower = by_id(&conn, "lower").unwrap();
    assert_eq!((lower.book_id, lower.email.as_str(), lower.name.as_str()), (Some(book), "bo@example.com", "Card c2"));
    assert_eq!(all_emails(&conn), ["Bo@Example.com", "bo@example.com"]);
    // Read again: the same.
    apply(&conn, book, "c1", &["Bo@Example.com"]);
    apply(&conn, book, "c2", &["BO@EXAMPLE.COM"]);
    assert_eq!((by_id(&conn, "lower").unwrap().card_href.as_deref(), by_id(&conn, "mixed").unwrap().card_href.as_deref()), (Some("c2"), Some("c1")));
}

#[test]
fn a_cards_address_changing_to_the_case_of_a_contact_of_raves_own_does_not_delete_that_contact() {
    for read_only in [false, true] {
        let (conn, book) = book_db(false, read_only);
        apply(&conn, book, "c1", &["bo@example.com"]);
        let card_contact = contact_of_card(&conn, book, "c1").unwrap().unwrap();
        crate::db::contacts::upsert_contact(&conn, &own_at("own", "Bo@Example.com", "2021-01-01 00:00:00")).unwrap();
        apply(&conn, book, "c1", &["Bo@Example.com"]);
        let own = by_id(&conn, "own").expect("the contact of Rave's own stays");
        assert!(own.is_favorite && own.contact_count == 7);
        if read_only {
            assert_eq!(own.book_id, None);
            assert_eq!(by_id(&conn, &card_contact.id).unwrap().email, "bo@example.com", "keeps its address");
        } else {
            assert_eq!((own.book_id, own.email.as_str()), (Some(book), "Bo@Example.com"), "taken over");
            assert!(by_id(&conn, &card_contact.id).is_none(), "the card's old contact made way");
        }
    }
}

#[test]
fn a_contact_that_cannot_get_its_address_back_is_folded_into_the_one_that_has_it() {
    let (conn, book) = book_db(false, false);
    apply(&conn, book, "c1", &["evil@elsewhere.example"]);
    // As an earlier Rave left it: "a" followed its card to the card's
    // address; its own (bo@) is another contact of Rave's own's now.
    let mut a = contact_of_card(&conn, book, "c1").unwrap().unwrap();
    a.is_favorite = true;
    a.contact_count = 9;
    a.source = "manual".into();
    crate::db::contacts::upsert_contact(&conn, &a).unwrap();
    let snapshot = OwnFields {
        name: "Bo".into(),
        email: "bo@example.com".into(),
        email_kind: Default::default(),
        emails: vec![Entry::from("bo@home.example")],
        phones: vec![Entry::from("+46 8 9")],
        company: String::new(),
        notes: "Owes me a beer".into(),
        birthday: String::new(),
        addresses: vec![],
    };
    conn.execute("UPDATE contacts SET local_fields = ?2, card_read = 1 WHERE id = ?1", rusqlite::params![a.id, serde_json::to_string(&snapshot).unwrap()]).unwrap();
    let mut b = own_at("b", "bo@example.com", "2022-01-01 00:00:00");
    (b.name, b.is_favorite, b.contact_count, b.company) = ("Bo B".into(), false, 2, "Berg AB".into());
    crate::db::contacts::upsert_contact(&conn, &b).unwrap();
    conn.execute("INSERT INTO contact_groups (id, name) VALUES ('g1', 'Friends')", []).unwrap();
    conn.execute("INSERT INTO contact_group_members (group_id, contact_id) VALUES ('g1', ?1)", [&a.id]).unwrap();

    // The CARD_READ repair reads the card again: "a" is let go.
    reread_book(&conn, book).unwrap();
    assert!(by_id(&conn, &a.id).is_none(), "folded, not kept with the card's address");
    let b = by_id(&conn, "b").unwrap();
    assert_eq!((b.name.as_str(), b.company.as_str(), b.notes.as_str()), ("Bo B", "Berg AB", "Owes me a beer"), "only what b lacked");
    assert_eq!((b.is_favorite, b.contact_count), (true, 9));
    assert_eq!((b.phones.clone(), b.emails.clone()), (vec![Entry::from("+46 8 9")], vec![Entry::from("bo@home.example")]));
    let groups: i64 = conn.query_row("SELECT COUNT(*) FROM contact_group_members WHERE contact_id = 'b' AND group_id = 'g1'", [], |r| r.get(0)).unwrap();
    assert_eq!(groups, 1);
    // The card goes on with a contact of its own.
    assert!(contact_of_card(&conn, book, "c1").unwrap().is_some_and(|c| c.email == "evil@elsewhere.example"));
}

#[test]
fn a_google_person_whose_first_address_another_person_has_goes_by_its_next_one() {
    let (conn, book) = book_db(true, false);
    apply(&conn, book, "p1", &["shared@example.com"]);
    apply(&conn, book, "p2", &["shared@example.com", "second@example.com"]);
    let p2 = contact_of_card(&conn, book, "p2").unwrap().expect("a contact of its own");
    assert_eq!((p2.email.as_str(), crate::db::contacts::values(&p2.emails)), ("second@example.com", vec!["shared@example.com"]));
    // Read again: the same contact, the same address.
    apply(&conn, book, "p2", &["shared@example.com", "second@example.com"]);
    let again = contact_of_card(&conn, book, "p2").unwrap().unwrap();
    assert_eq!((again.id, again.email, again.emails.len()), (p2.id, "second@example.com".to_string(), 1));
    assert_eq!(contact_of_card(&conn, book, "p1").unwrap().unwrap().email, "shared@example.com");
    // A new person is refused before it is written when every address is a book contact's.
    let f = |m: &[&str]| Fields { emails: m.iter().map(|e| Entry::from(*e)).collect(), ..Fields::default() };
    assert!(!would_get_contact(&conn, book, &f(&["SHARED@example.com", "second@example.com"])).unwrap());
    assert!(would_get_contact(&conn, book, &f(&["shared@example.com", "third@example.com"])).unwrap());

    // CardDAV's go by their first address.
    let (conn, book) = book_db(false, false);
    apply(&conn, book, "c1", &["shared@example.com"]);
    apply(&conn, book, "c2", &["shared@example.com", "second@example.com"]);
    assert!(contact_of_card(&conn, book, "c2").unwrap().is_none());
    assert!(!would_get_contact(&conn, book, &f(&["shared@example.com", "third@example.com"])).unwrap());
    crate::db::contacts::upsert_contact(&conn, &own_at("own", "mine@example.com", "2020-01-01 00:00:00")).unwrap();
    assert!(would_get_contact(&conn, book, &f(&["Mine@example.com"])).unwrap(), "a contact of Rave's own is taken over");
}

fn phone_card(uid: &str, name: &str, emails: &[&str], phone: &str) -> String {
    let mails: String = emails.iter().map(|e| format!("EMAIL:{e}\r\n")).collect();
    format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\nFN:{name}\r\n{mails}TEL:{phone}\r\nEND:VCARD\r\n")
}

fn apply_raw(conn: &rusqlite::Connection, book: i64, uid: &str, raw: &str) {
    conn.execute(
        "INSERT INTO card_objects (book_id, href, url_path, raw) VALUES (?1, ?2, ?2, ?3) ON CONFLICT (book_id, href) DO UPDATE SET raw = excluded.raw",
        rusqlite::params![book, uid, raw],
    )
    .unwrap();
    apply_card(conn, book, uid, vcard::parse(raw).as_ref()).unwrap();
}

#[test]
fn a_card_without_an_address_never_takes_over_or_removes_a_contact() {
    for google in [false, true] {
        let (conn, book) = book_db(google, false);
        // Rave's own without an address, with the very name and phone of the card.
        let own = Contact { phones: vec!["+46 8 555".into()], ..local("own-plumber", "", "The Plumber") };
        crate::db::contacts::upsert_contact(&conn, &own).unwrap();
        crate::db::contacts::upsert_contact(&conn, &local("own-anna", "anna@example.com", "Anna")).unwrap();
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber", &[], "+46 8 555"));
        apply_raw(&conn, book, "p2", &phone_card("p2", "Painter", &[], "+46 8 666"));
        let mine = by_id(&conn, "own-plumber").unwrap();
        assert_eq!((mine.book_id, mine.is_favorite), (None, true), "not taken over");
        let card = contact_of_card(&conn, book, "p1").unwrap().unwrap();
        assert_ne!(card.id, "own-plumber");
        assert_eq!((card.email.as_str(), card.name.as_str()), ("", "The Plumber"));
        assert!(OwnFields::of_contact(&conn, &card.id).unwrap().is_none());
        // Read again: the same contact (found by its card), nothing doubled.
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber", &[], "+46 8 555"));
        assert_eq!(contact_of_card(&conn, book, "p1").unwrap().unwrap().id, card.id);
        assert_eq!(crate::db::contacts::count_contacts(&conn, None).unwrap(), 4);

        // A card that took over a contact of Rave's own and loses its
        // addresses lets go of it (its own fields back) and is a contact of its own.
        apply_raw(&conn, book, "a1", &phone_card("a1", "Anna Card", &["anna@example.com"], "070-1"));
        assert_eq!(by_id(&conn, "own-anna").unwrap().book_id, Some(book));
        apply_raw(&conn, book, "a1", &phone_card("a1", "Anna Card", &[], "070-1"));
        let anna = by_id(&conn, "own-anna").unwrap();
        assert_eq!((anna.book_id, anna.email.as_str(), anna.name.as_str()), (None, "anna@example.com", "Anna"));
        let card = contact_of_card(&conn, book, "a1").unwrap().unwrap();
        assert_eq!((card.email.as_str(), card.name.as_str()), ("", "Anna Card"));
        // The card gone: its contact goes; every other contact without an address stays.
        remove_card(&conn, book, "a1").unwrap();
        remove_card(&conn, book, "p2").unwrap();
        assert!(by_id(&conn, "own-plumber").is_some() && contact_of_card(&conn, book, "p1").unwrap().is_some());
        assert_eq!(crate::db::contacts::count_contacts(&conn, None).unwrap(), 3, "{google}");
    }
}

#[test]
fn groups_and_cards_with_nothing_to_know_them_by_are_no_contacts() {
    let (conn, book) = book_db(false, false);
    apply_raw(&conn, book, "g", "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Family\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:p1\r\nEND:VCARD\r\n");
    apply_raw(&conn, book, "n", "BEGIN:VCARD\r\nVERSION:3.0\r\nNOTE:only a note\r\nEND:VCARD\r\n");
    assert_eq!(crate::db::contacts::count_contacts(&conn, None).unwrap(), 0);
}

#[test]
fn stored_cards_without_a_contact_are_applied_once_per_book_google_too() {
    for google in [false, true] {
        let (conn, book) = book_db(google, false);
        for (href, raw) in [("p1", phone_card("p1", "The Plumber", &[], "+46 8 555")), ("g", "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Family\r\nKIND:group\r\nEND:VCARD\r\n".to_string())] {
            conn.execute("INSERT INTO card_objects (book_id, href, url_path, raw) VALUES (?1, ?2, ?2, ?3)", rusqlite::params![book, href, raw]).unwrap();
        }
        reread_book(&conn, book).unwrap();
        let c = contact_of_card(&conn, book, "p1").unwrap().expect("applied");
        assert_eq!((c.email.as_str(), c.name.as_str()), ("", "The Plumber"));
        assert!(contact_of_card(&conn, book, "g").unwrap().is_none());
        conn.execute("DELETE FROM contacts", []).unwrap();
        reread_book(&conn, book).unwrap();
        assert_eq!(crate::db::contacts::count_contacts(&conn, None).unwrap(), 0, "not applied again ({google})");
    }
}

#[test]
fn a_book_switched_off_and_on_keeps_its_contacts_ids_and_so_their_chat_links() {
    for google in [false, true] {
        let (conn, book) = book_db(google, false);
        apply(&conn, book, "c1", &["anna@example.com"]);
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber", &[], "+46 8 555"));
        let anna = contact_of_card(&conn, book, "c1").unwrap().unwrap();
        let plumber = contact_of_card(&conn, book, "p1").unwrap().unwrap();
        assert!(crate::db::chat_links::set(&conn, "@anna:example.org", &anna.id, 1).unwrap());
        assert!(crate::db::chat_links::set(&conn, "@plumber:example.org", &plumber.id, 1).unwrap());

        // Off: the contacts go, and their links are not listed meanwhile.
        forget_cards(&conn, book).unwrap();
        assert!(contact_of_card(&conn, book, "c1").unwrap().is_none());
        assert!(crate::db::chat_links::list(&conn).unwrap().is_empty());
        // On again (the next sync brings the cards back): the same ids, the links back.
        apply(&conn, book, "c1", &["anna@example.com"]);
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber", &[], "+46 8 555"));
        assert_eq!(contact_of_card(&conn, book, "c1").unwrap().unwrap().id, anna.id, "{google}");
        assert_eq!(contact_of_card(&conn, book, "p1").unwrap().unwrap().id, plumber.id);
        let links: Vec<(String, String)> = crate::db::chat_links::list(&conn).unwrap().into_iter().map(|l| (l.user_id, l.contact_id)).collect();
        assert_eq!(links, [("@anna:example.org".to_string(), anna.id.clone()), ("@plumber:example.org".to_string(), plumber.id.clone())]);

        // A card deleted at its server and made again (same href): the same id too.
        remove_card(&conn, book, "c1").unwrap();
        apply(&conn, book, "c1", &["anna@example.com"]);
        assert_eq!(contact_of_card(&conn, book, "c1").unwrap().unwrap().id, anna.id);
    }
}

#[test]
fn a_book_made_again_for_the_same_account_gives_its_cards_their_old_ids() {
    // Google's contacts switched off (the book row goes) and on (a new row).
    let (conn, book) = book_db(true, false);
    apply(&conn, book, "people/c1", &["bo@example.com"]);
    let bo = contact_of_card(&conn, book, "people/c1").unwrap().unwrap();
    detach_book(&conn, book, false, "google").unwrap();
    assert!(by_id(&conn, &bo.id).is_none());
    conn.execute("INSERT INTO card_books (google_id, remote_id, name, can_write) VALUES (1, 'book', 'Book', 1)", []).unwrap();
    let again = conn.last_insert_rowid();
    assert_ne!(again, book);
    apply(&conn, again, "people/c1", &["bo@example.com"]);
    assert_eq!(contact_of_card(&conn, again, "people/c1").unwrap().unwrap().id, bo.id);
    // Another account's card with that href is not that contact.
    conn.execute("INSERT INTO card_books (google_id, remote_id, name, can_write) VALUES (2, 'book', 'Other', 1)", []).unwrap();
    let other = conn.last_insert_rowid();
    detach_book(&conn, again, false, "google").unwrap();
    apply(&conn, other, "people/c1", &["bo@example.org"]);
    assert_ne!(contact_of_card(&conn, other, "people/c1").unwrap().unwrap().id, bo.id);
}

#[test]
fn a_star_in_rave_on_a_cards_contact_survives_syncs_and_the_book_off_and_on() {
    // CardDAV has no favourite of its own: the star is Rave's, read-only books too.
    for read_only in [false, true] {
        let (conn, book) = book_db(false, read_only);
        apply(&conn, book, "c1", &["anna@example.com"]);
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber", &[], "+46 8 555"));
        let star = |href: &str| conn.execute("UPDATE contacts SET is_favorite = 1 WHERE book_id = ?1 AND card_href = ?2", rusqlite::params![book, href]).unwrap();
        star("c1");
        star("p1");
        let starred = |href: &str| contact_of_card(&conn, book, href).unwrap().unwrap().is_favorite;
        // The card changed at its server and read again.
        let raw = card("c1", &["anna@example.com"]).replace("FN:Card c1", "FN:Anna");
        apply_raw(&conn, book, "c1", &raw);
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber AB", &[], "+46 8 555"));
        assert!(starred("c1") && starred("p1"), "read_only {read_only}");
        // Switched off and on: starred again.
        forget_cards(&conn, book).unwrap();
        apply_raw(&conn, book, "c1", &raw);
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber AB", &[], "+46 8 555"));
        assert!(starred("c1") && starred("p1"), "read_only {read_only}");
        // An unstarred one stays unstarred.
        conn.execute("UPDATE contacts SET is_favorite = 0 WHERE book_id = ?1 AND card_href = 'p1'", [book]).unwrap();
        remove_card(&conn, book, "p1").unwrap();
        apply_raw(&conn, book, "p1", &phone_card("p1", "The Plumber AB", &[], "+46 8 555"));
        assert!(!starred("p1"));
    }
}
