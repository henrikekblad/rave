//! Task lists as CalDAV collections without the HTTP side: which lists,
//! names, the change log, whole objects stored with what a client dropped
//! kept, the UID rule and preconditions, shared boards' cards and their
//! roles.

use super::*;
use crate::db::pool::open_test_db;
use crate::shared::{create_list, set_levels, Levels};

const UTC: Tz = chrono_tz::UTC;

fn todo(uid: &str, lines: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Tasks//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20270101T080000Z\r\n{lines}END:VTODO\r\nEND:VCALENDAR\r\n")
}

fn any(_: Option<&str>) -> bool {
    true
}

fn local(conn: &Connection) -> DavList {
    let id = store::ensure_default_list(conn).unwrap();
    list(conn, id).unwrap().unwrap()
}

fn changes(conn: &Connection, list: i64) -> Vec<(String, i64)> {
    let mut st = conn.prepare("SELECT href, removed FROM calendar_changes WHERE calendar_id = ?1 ORDER BY seq").unwrap();
    st.query_map([log_key(list)], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

#[test]
fn rave_lists_and_shared_boards_are_offered_synced_ones_not() {
    let conn = open_test_db();
    let own = local(&conn);
    assert_eq!((own.name.as_str(), own.shared, own.can_write), ("Tasks", false, true));
    conn.execute("INSERT INTO task_lists (kind, source_id, remote_id, name) VALUES ('caldav', 1, '/c/', 'Synced')", []).unwrap();
    let board = create_list(&conn, "main", "!b:example.com", "@alice:example.com", "Board").unwrap().unwrap();
    let names: Vec<(String, bool)> = lists(&conn).unwrap().into_iter().map(|l| (l.name, l.shared)).collect();
    assert_eq!(names, vec![("Tasks".to_string(), false), ("Board".to_string(), true)]);
    assert!(list(&conn, board).unwrap().is_some_and(|l| !l.can_write), "a viewer's board is read-only");
    let synced: i64 = conn.query_row("SELECT id FROM task_lists WHERE kind = 'caldav'", [], |r| r.get(0)).unwrap();
    assert_eq!(list(&conn, synced).unwrap(), None);
}

#[test]
fn a_clients_object_is_stored_whole_under_its_name_and_logged() {
    let conn = open_test_db();
    let l = local(&conn);
    let sent = todo("t1@example.com", "SUMMARY:Buy milk\r\nCATEGORIES:Home\r\nX-EXAMPLE-KEEP:yes\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n");
    let w = put(&conn, &l, "phone-1.ics", &sent, UTC, &|cur| cur.is_none()).unwrap().unwrap();
    assert!(w.created && !w.wake);
    assert_eq!(w.raw, sent, "byte for byte");
    let o = find(&conn, l.id, "phone-1.ics").unwrap().unwrap();
    assert_eq!((o.task_id.as_str(), o.uid.as_str(), o.raw.as_str()), (w.task_id.as_str(), "t1@example.com", sent.as_str()));
    let t = store::task(&conn, &w.task_id).unwrap().unwrap();
    assert_eq!(t.title, "Buy milk");
    assert_eq!(changes(&conn, l.id).last(), Some(&("phone-1.ics".to_string(), 0)));

    // The same resource again with If-None-Match: refused; another name for the UID too.
    assert_eq!(put(&conn, &l, "phone-1.ics", &sent, UTC, &|cur| cur.is_none()).unwrap(), Err(Refused::Precondition));
    assert_eq!(put(&conn, &l, "other.ics", &sent, UTC, &any).unwrap(), Err(Refused::UidConflict("phone-1.ics".into())));
    assert_eq!(put(&conn, &l, "phone-1.ics", &todo("t2@example.com", "SUMMARY:x\r\n"), UTC, &any).unwrap(), Err(Refused::UidConflict("phone-1.ics".into())));
    // Not a task, or events with it.
    assert_eq!(put(&conn, &l, "e.ics", "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", UTC, &any).unwrap(), Err(Refused::NotTodo));
    let both = sent.replace("END:VCALENDAR", "BEGIN:VEVENT\r\nUID:e\r\nEND:VEVENT\r\nEND:VCALENDAR");
    assert_eq!(put(&conn, &l, "b.ics", &both.replace("t1@", "t9@"), UTC, &any).unwrap(), Err(Refused::NotTodo));

    // A change from the web is logged and served; an untouched redraw is not.
    let before = changes(&conn, l.id).len();
    let raw = vtodo::apply(&o.raw, &Patch { title: Some("Buy oat milk".into()), ..Patch::default() }, chrono::Utc::now()).unwrap();
    let todo2 = vtodo::parse(&raw, UTC).unwrap();
    store::put_task(&conn, &o.task_id, l.id, &RemoteRef::default(), &raw, &todo2, "").unwrap();
    store::put_task(&conn, &o.task_id, l.id, &RemoteRef::default(), &raw, &todo2, "").unwrap();
    assert_eq!(changes(&conn, l.id).len(), before + 1);
    assert!(find(&conn, l.id, "phone-1.ics").unwrap().unwrap().raw.contains("X-EXAMPLE-KEEP:yes"));

    // Deleted: logged as removed.
    assert_eq!(delete(&conn, &l, "phone-1.ics", &|cur| cur.is_some_and(|c| c.contains("Buy oat milk"))).unwrap(), Ok(false));
    assert_eq!(changes(&conn, l.id).last(), Some(&("phone-1.ics".to_string(), 1)));
    assert_eq!(delete(&conn, &l, "phone-1.ics", &any).unwrap(), Err(Refused::NotFound));
}

#[test]
fn what_a_client_dropped_rave_keeps() {
    let conn = open_test_db();
    let l = local(&conn);
    let mine = todo("m@example.com", "SUMMARY:Reply\r\nX-RAVE-MESSAGE;X-RAVE-FOLDER=INBOX;X-RAVE-UID=7:<m1@example.com>\r\nX-RAVE-COLUMN:waiting\r\n");
    let w = put(&conn, &l, "m.ics", &mine, UTC, &any).unwrap().unwrap();
    // The client writes it back without Rave's properties, same status: both stay.
    let theirs = todo("m@example.com", "SUMMARY:Reply soon\r\n");
    let w2 = put(&conn, &l, "m.ics", &theirs, UTC, &any).unwrap().unwrap();
    assert!(!w2.created);
    let t = store::task(&conn, &w.task_id).unwrap().unwrap();
    assert_eq!(t.title, "Reply soon");
    assert_eq!(t.mail.as_ref().and_then(|m| m.uid), Some(7));
    assert!(w2.raw.contains("X-RAVE-COLUMN:waiting"), "{}", w2.raw);
    // Done on the phone with the old column still in it: the column goes, the mail link stays.
    let done = todo("m@example.com", "SUMMARY:Reply soon\r\nSTATUS:COMPLETED\r\nX-RAVE-COLUMN:waiting\r\n");
    let w3 = put(&conn, &l, "m.ics", &done, UTC, &any).unwrap().unwrap();
    assert!(w3.completed && !w3.raw.contains("X-RAVE-COLUMN") && w3.raw.contains("X-RAVE-MESSAGE"), "{}", w3.raw);
}

#[test]
fn a_list_has_a_budget_and_a_limit() {
    let conn = open_test_db();
    let l = local(&conn);
    let big = format!("DESCRIPTION:{}\r\n", "x".repeat(400_000));
    let filler = "y".repeat((MAX_LIST_BYTES - 100_000) as usize);
    let t = vtodo::parse(&todo("f@example.com", "SUMMARY:f\r\n"), UTC).unwrap();
    store::put_task(&conn, "filler", l.id, &RemoteRef::default(), &filler, &t, "").unwrap();
    assert_eq!(put(&conn, &l, "big.ics", &todo("big@example.com", &big), UTC, &any).unwrap(), Err(Refused::Quota));
    assert!(put(&conn, &l, "small.ics", &todo("small@example.com", "SUMMARY:s\r\n"), UTC, &any).unwrap().is_ok());
}

#[test]
fn a_shared_boards_cards_change_by_role() {
    let conn = open_test_db();
    let board = create_list(&conn, "main", "!b:example.com", "@alice:example.com", "Board").unwrap().unwrap();
    let viewer = list(&conn, board).unwrap().unwrap();
    assert_eq!(put(&conn, &viewer, "c.ics", &todo("c@example.com", "SUMMARY:Card\r\n"), UTC, &any).unwrap(), Err(Refused::ReadOnly));
    set_levels(&conn, board, &Levels { me: 100, ..Levels::default() }, Some(2)).unwrap();
    let l = list(&conn, board).unwrap().unwrap();
    assert!(l.can_write && l.shared);

    let w = put(&conn, &l, "c.ics", &todo("c@example.com", "SUMMARY:Card\r\nPRIORITY:3\r\n"), UTC, &any).unwrap().unwrap();
    assert!(w.created && w.wake);
    let o = find(&conn, board, "c.ics").unwrap().unwrap();
    assert_ne!(o.uid, "c@example.com", "a card has a UID of its own");
    let pending: i64 = conn.query_row("SELECT COUNT(*) FROM board_outbox WHERE list_id = ?1 AND kind != 'notice'", [board], |r| r.get(0)).unwrap();
    assert!(pending > 0, "the new card goes to the room");

    // A change: the fields a card carries become a change of it.
    let changed = o.raw.replace("SUMMARY:Card", "SUMMARY:Card 2");
    let w2 = put(&conn, &l, "c.ics", &changed, UTC, &|cur| cur == Some(o.raw.as_str())).unwrap().unwrap();
    assert!(!w2.created && w2.raw.contains("SUMMARY:Card 2"), "{}", w2.raw);
    assert_eq!(store::task(&conn, &o.task_id).unwrap().unwrap().title, "Card 2");
    assert_eq!(put(&conn, &l, "c.ics", &changed, UTC, &|cur| cur == Some(o.raw.as_str())).unwrap(), Err(Refused::Precondition));
    assert_eq!(delete(&conn, &l, "c.ics", &any).unwrap(), Ok(true));
    assert_eq!(find(&conn, board, "c.ics").unwrap(), None);
}

#[test]
fn a_local_list_is_renamed_a_boards_name_is_the_rooms() {
    let conn = open_test_db();
    let l = local(&conn);
    assert!(set_list(&conn, &l, Some(" Errands "), Some("red")).unwrap());
    assert_eq!(list(&conn, l.id).unwrap().map(|l| (l.name, l.color)), Some(("Errands".to_string(), "red".to_string())));
    let board = create_list(&conn, "main", "!b:example.com", "@alice:example.com", "Board").unwrap().unwrap();
    let b = list(&conn, board).unwrap().unwrap();
    assert!(set_list(&conn, &b, Some("Mine"), Some("green")).unwrap());
    assert_eq!(list(&conn, board).unwrap().map(|l| (l.name, l.color)), Some(("Board".to_string(), "green".to_string())));
}
