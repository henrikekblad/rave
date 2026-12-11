//! Merging contacts of Rave's own and undoing it: fields, groups, photos,
//! chat links, the favourite mark and counts follow the survivor and come
//! back with an undo; a stale preview, address-book contacts and taken
//! addresses are refused; each merge of a bulk run is undone on its own.

use super::*;
use crate::contacts::duplicates::{default_fields, token};

const NOW: i64 = 1_800_000_000;

fn own(id: &str, name: &str, email: &str) -> Contact {
    Contact {
        id: id.into(),
        name: name.into(),
        email: email.into(),
        source: "manual".into(),
        created_at: "2026-01-01 00:00:00".into(),
        updated_at: "2026-01-01 00:00:00".into(),
        ..Contact::default()
    }
}

fn save(conn: &Connection, c: &Contact) {
    db::contacts::upsert_contact(conn, c).unwrap();
}

fn get(conn: &Connection, id: &str) -> Option<Contact> {
    db::contacts::get_contact(conn, id).unwrap()
}

fn photo(conn: &Connection, id: &str, version: &str) {
    conn.execute("INSERT OR REPLACE INTO contact_photos (contact_id, mime, data, version) VALUES (?1, 'image/png', x'89504e47', ?2)", params![id, version]).unwrap();
    conn.execute("UPDATE contacts SET photo = ?2 WHERE id = ?1", params![id, version]).unwrap();
}

fn photo_of(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row("SELECT version FROM contact_photos WHERE contact_id = ?1", [id], |r| r.get(0)).optional().unwrap()
}

fn groups(conn: &Connection, id: &str) -> Vec<String> {
    groups_of(conn, id).unwrap()
}

fn links(conn: &Connection) -> Vec<(String, String)> {
    db::chat_links::list(conn).unwrap().into_iter().map(|l| (l.user_id, l.contact_id)).collect()
}

fn input(conn: &Connection, members: &[&str], survivor: &str, fields: Option<MergeFields>) -> MergeInput {
    let loaded: Vec<Contact> = members.iter().map(|m| get(conn, m).unwrap()).collect();
    MergeInput { members: members.iter().map(|m| m.to_string()).collect(), survivor: survivor.into(), token: token(&loaded), fields }
}

/// Anna twice: one with groups, a favourite, a photo and a chat link; the
/// other with another address, a phone, more mail and a later date.
fn two_annas(conn: &Connection) {
    let mut a = own("a", "Anna Berg", "anna@example.com");
    a.is_favorite = true;
    a.notes = "Met at the fair".into();
    a.contact_count = 2;
    save(conn, &a);
    let mut b = own("b", "Berg, Anna", "anna@example.org");
    b.phones = vec![Entry::from("+46 70 000 00 01")];
    b.emails = vec![Entry::from("anna@example.com")];
    b.contact_count = 9;
    b.last_contacted = Some("2026-03-01 10:00:00".into());
    save(conn, &b);
    photo(conn, "b", "pb");
    db::contact_groups::create_group(conn, "g1", "Friends").unwrap();
    db::contact_groups::create_group(conn, "g2", "Chess").unwrap();
    db::contact_groups::add_member(conn, "g1", "a").unwrap();
    db::contact_groups::add_member(conn, "g2", "b").unwrap();
    db::chat_links::set(conn, "@anna:example.org", "b", 7).unwrap();
    db::chat_links::set(conn, "@bob:example.org", "a", 8).unwrap();
}

#[test]
fn a_merge_keeps_one_contact_with_everything_and_an_undo_puts_both_back() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    let before_a = get(&conn, "a").unwrap();
    let before_b = get(&conn, "b").unwrap();
    let done = merge(&conn, &input(&conn, &["a", "b"], "a", None), None, NOW, false).unwrap();
    assert_eq!(done.removed, ["b"]);
    assert!(get(&conn, "b").is_none());
    let a = get(&conn, "a").unwrap();
    assert_eq!(a.name, "Anna Berg");
    assert_eq!((a.email.as_str(), db::contacts::values(&a.emails)), ("anna@example.com", vec!["anna@example.org"]));
    assert_eq!(db::contacts::values(&a.phones), ["+46 70 000 00 01"]);
    assert_eq!((a.is_favorite, a.contact_count, a.last_contacted.as_deref()), (true, 9, Some("2026-03-01 10:00:00")));
    assert_eq!((a.photo.as_str(), photo_of(&conn, "a").as_deref()), ("pb", Some("pb")), "the only photo comes along");
    assert_eq!(groups(&conn, "a"), ["g1", "g2"]);
    assert_eq!(links(&conn), [("@anna:example.org".into(), "a".into()), ("@bob:example.org".into(), "a".into())]);
    // Sender photos: all of the merged addresses show the survivor's photo.
    let photos = db::contacts::photos_by_address(&conn).unwrap();
    assert!(photos.iter().any(|(addr, id, _)| addr == "anna@example.org" && id == "a"));
    // An AI agent asking for the merged-away one hears where it went.
    assert_eq!(merged_into(&conn, "b").unwrap().as_deref(), Some("a"));
    // Listed under Recent merges.
    let listed = recent(&conn, NOW + 60).unwrap();
    assert_eq!((listed.len(), listed[0].survivor.id.as_str(), listed[0].removed[0].name.as_str(), listed[0].can_undo), (1, "a", "Berg, Anna", true));

    let back = undo(&conn, done.id, UndoMode::Ask, NOW + 60).unwrap();
    assert_eq!(back.restored, ["b"]);
    let (a, b) = (get(&conn, "a").unwrap(), get(&conn, "b").unwrap());
    assert_eq!((a.email.as_str(), a.emails.len(), a.phones.len(), a.contact_count, a.photo.as_str()), ("anna@example.com", 0, 0, 2, ""));
    assert_eq!(serde_json::to_value(&b).unwrap(), serde_json::to_value(&before_b).unwrap(), "the same contact, the same id");
    assert_eq!(serde_json::to_value(&a).unwrap(), serde_json::to_value(&before_a).unwrap());
    assert_eq!((photo_of(&conn, "a"), photo_of(&conn, "b").as_deref()), (None, Some("pb")));
    assert_eq!((groups(&conn, "a"), groups(&conn, "b")), (vec!["g1".to_string()], vec!["g2".to_string()]));
    assert_eq!(links(&conn), [("@anna:example.org".into(), "b".into()), ("@bob:example.org".into(), "a".into())]);
    assert_eq!(merged_into(&conn, "b").unwrap(), None);
    // Once only.
    assert_eq!(undo(&conn, done.id, UndoMode::Ask, NOW + 60).unwrap_err(), UndoError::Gone);
    assert_eq!(recent(&conn, NOW + 60).unwrap()[0].state, "undone");
}

#[test]
fn the_fields_chosen_are_taken_and_checked() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    let members = [get(&conn, "a").unwrap(), get(&conn, "b").unwrap()];
    let mut f = default_fields(&members, "b");
    f.name = "Anna Berg".into();
    f.photo_from = String::new();
    f.notes = "Both".into();
    let done = merge(&conn, &input(&conn, &["a", "b"], "b", Some(f.clone())), None, NOW, false).unwrap();
    let b = get(&conn, "b").unwrap();
    assert_eq!((b.name.as_str(), b.email.as_str(), b.notes.as_str(), b.photo.as_str()), ("Anna Berg", "anna@example.org", "Both", ""));
    assert_eq!(photo_of(&conn, "b"), None, "no photo chosen");
    undo(&conn, done.id, UndoMode::Ask, NOW).unwrap();
    assert_eq!(photo_of(&conn, "b").as_deref(), Some("pb"), "its photo back");

    // An address neither has, too many phones, a photo neither has: refused.
    let mut bad = f.clone();
    bad.emails.push(Entry::from("other@example.net"));
    assert!(matches!(merge(&conn, &input(&conn, &["a", "b"], "a", Some(bad)), None, NOW, false), Err(MergeError::Invalid(_))));
    let mut bad = f.clone();
    bad.phones = (0..60).map(|i| Entry::from(format!("+46 70 000 00 {i:02}").as_str())).collect();
    assert!(matches!(merge(&conn, &input(&conn, &["a", "b"], "a", Some(bad)), None, NOW, false), Err(MergeError::Invalid(_))));
    let mut bad = f;
    bad.photo_from = "a".into();
    assert!(matches!(merge(&conn, &input(&conn, &["a", "b"], "a", Some(bad)), None, NOW, false), Err(MergeError::Invalid(_))));
    assert!(get(&conn, "a").is_some() && get(&conn, "b").is_some(), "nothing changed");
}

#[test]
fn a_stale_preview_an_address_book_contact_and_a_taken_address_are_refused() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    let seen = input(&conn, &["a", "b"], "a", None);
    let mut a = get(&conn, "a").unwrap();
    a.notes = "Changed meanwhile".into();
    save(&conn, &a);
    assert_eq!(merge(&conn, &seen, None, NOW, false).unwrap_err(), MergeError::Stale);
    let mut gone = input(&conn, &["a", "b"], "a", None);
    gone.members.push("nobody".into());
    assert_eq!(merge(&conn, &gone, None, NOW, false).unwrap_err(), MergeError::Stale);

    // A contact of an address book: later phases.
    conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    conn.execute("INSERT INTO card_books (id, source_id, remote_id, name, can_write) VALUES (3, 1, 'book', 'Book', 1)", []).unwrap();
    let mut card = own("card", "Anna Berg", "anna.berg@example.net");
    card.book_id = Some(3);
    card.card_href = Some("c1".into());
    card.source = "carddav".into();
    save(&conn, &card);
    assert_eq!(merge(&conn, &input(&conn, &["a", "card"], "a", None), None, NOW, false).unwrap_err(), MergeError::NotOwn);

    // The main address chosen is another contact's.
    save(&conn, &own("c", "Cecilia", "cecilia@example.com"));
    let mut b = get(&conn, "b").unwrap();
    b.emails.push(Entry::from("cecilia@example.com"));
    save(&conn, &b);
    let members = [get(&conn, "a").unwrap(), get(&conn, "b").unwrap()];
    let mut f = default_fields(&members, "a");
    f.emails.retain(|e| e.value == "cecilia@example.com");
    assert_eq!(merge(&conn, &input(&conn, &["a", "b"], "a", Some(f)), None, NOW, false).unwrap_err(), MergeError::AddressTaken);
    // Too few members.
    assert!(matches!(merge(&conn, &input(&conn, &["a"], "a", None), None, NOW, false), Err(MergeError::Invalid(_))));
    // Merge all likely leaves groups with a choice to make.
    let mut x = own("x", "Bo Ek", "bo@example.com");
    x.company = "Example AB".into();
    let mut y = own("y", "Bo Ek", "bo@example.org");
    y.company = "Other AB".into();
    save(&conn, &x);
    save(&conn, &y);
    assert_eq!(merge(&conn, &input(&conn, &["x", "y"], "x", None), Some("run"), NOW, true).unwrap_err(), MergeError::Conflict);
}

#[test]
fn an_undo_asks_when_the_survivor_changed_after_the_merge() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    let done = merge(&conn, &input(&conn, &["a", "b"], "a", None), None, NOW, false).unwrap();
    let mut a = get(&conn, "a").unwrap();
    a.notes = "Moved to Lund".into();
    save(&conn, &a);
    assert_eq!(undo(&conn, done.id, UndoMode::Ask, NOW).unwrap_err(), UndoError::Changed);
    assert!(get(&conn, "b").is_none(), "nothing done");

    // Keep the changes: b is back with its addresses, a keeps its note.
    undo(&conn, done.id, UndoMode::Keep, NOW).unwrap();
    let (a, b) = (get(&conn, "a").unwrap(), get(&conn, "b").unwrap());
    assert_eq!((a.notes.as_str(), a.email.as_str(), a.emails.len(), a.phones.len()), ("Moved to Lund", "anna@example.com", 0, 1));
    assert_eq!((b.email.as_str(), b.contact_count), ("anna@example.org", 9));

    // Restore as before: the change goes too.
    let done = merge(&conn, &input(&conn, &["a", "b"], "a", None), None, NOW, false).unwrap();
    let mut a = get(&conn, "a").unwrap();
    a.name = "Anna B".into();
    save(&conn, &a);
    undo(&conn, done.id, UndoMode::Restore, NOW).unwrap();
    assert_eq!(get(&conn, "a").unwrap().name, "Anna Berg");
    assert!(get(&conn, "b").is_some());
}

#[test]
fn each_merge_of_a_bulk_run_is_undone_on_its_own_even_later() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    save(&conn, &own("x", "Bo Ek", "bo@example.com"));
    let mut y = own("y", "Bo Ek", "bo@example.org");
    y.emails = vec![Entry::from("bo@example.com")];
    save(&conn, &y);
    let first = merge(&conn, &input(&conn, &["a", "b"], "a", None), Some("run"), NOW, true).unwrap();
    let second = merge(&conn, &input(&conn, &["x", "y"], "y", None), Some("run"), NOW, true).unwrap();
    assert_ne!(first.id, second.id);
    // Weeks later the first turns out wrong: only it is undone.
    undo(&conn, first.id, UndoMode::Ask, NOW + 20 * 86_400).unwrap();
    assert!(get(&conn, "b").is_some() && get(&conn, "x").is_none());
    let r = recent(&conn, NOW + 20 * 86_400).unwrap();
    assert_eq!(r.iter().map(|m| (m.id, m.state.as_str(), m.batch.as_deref())).collect::<Vec<_>>(), [(second.id, "done", Some("run")), (first.id, "undone", Some("run"))]);
    // After the undo window: gone.
    assert_eq!(undo(&conn, second.id, UndoMode::Ask, NOW + 31 * 86_400).unwrap_err(), UndoError::Gone);
}

#[test]
fn a_merge_merged_again_is_undone_after_the_later_one() {
    let conn = db::pool::open_test_db();
    two_annas(&conn);
    save(&conn, &own("c", "Anna Berg", "anna@example.net"));
    let first = merge(&conn, &input(&conn, &["a", "b"], "a", None), None, NOW, false).unwrap();
    let second = merge(&conn, &input(&conn, &["a", "c"], "c", None), None, NOW, false).unwrap();
    assert_eq!(merged_into(&conn, "b").unwrap().as_deref(), Some("c"), "followed to the one that is there");
    assert_eq!(undo(&conn, first.id, UndoMode::Ask, NOW).unwrap_err(), UndoError::SurvivorGone(Some("c".into())));
    undo(&conn, second.id, UndoMode::Ask, NOW).unwrap();
    undo(&conn, first.id, UndoMode::Ask, NOW).unwrap();
    assert!(["a", "b", "c"].iter().all(|id| get(&conn, id).is_some()));
    assert_eq!(links(&conn), [("@anna:example.org".into(), "b".into()), ("@bob:example.org".into(), "a".into())]);
}
