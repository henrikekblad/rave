//! Shared boards without a homeserver: the card format read from hostile
//! content, roles, and two users' projections fed by a stand-in for the
//! room (concurrent edits, a clash, moves, a gap, redaction, leaving).

use std::collections::HashMap;

use super::*;
use crate::db::pool::open_test_db;

const ROOM: &str = "!board:example.com";
const ANNA: &str = "@anna:example.com";
const BO: &str = "@bo:example.com";
const FAR: i64 = i64::MAX / 2;

#[test]
fn cards_are_read_from_untrusted_content() {
    let ok = read_card(&json!({"title": " Plan ", "notes": "a\n- [ ] b", "due": {"date": "2027-02-01"}, "priority": 5, "labels": ["docs"], "x-other": {"kept": true}}));
    let CardRead::Card(f) = ok else { panic!("{ok:?}") };
    assert_eq!((f.title.as_str(), f.priority, f.labels.as_slice()), ("Plan", 5, ["docs".to_string()].as_slice()));
    assert_eq!(f.due, Some(DueInput { value: "2027-02-01".into(), all_day: true, zone: None }));
    assert!(matches!(read_card(&json!({"title": "T", "due": {"at": "2027-02-01T14:00:00", "tz": "Europe/Stockholm"}})), CardRead::Card(c) if c.due.as_ref().unwrap().zone.as_deref() == Some("Europe/Stockholm")));
    // Deleted: {} (also what a redaction leaves).
    assert_eq!(read_card(&json!({})), CardRead::Deleted);
    // Wrong types, over the limits, control characters: not shown.
    for bad in [
        json!("text"),
        json!({"title": 5}),
        json!({"title": "x".repeat(MAX_TITLE_CHARS + 1)}),
        json!({"title": "a\u{0007}b"}),
        json!({"title": "T", "notes": "n".repeat(MAX_NOTES_CHARS + 1)}),
        json!({"title": "T", "due": {"date": "tomorrow"}}),
        json!({"title": "T", "priority": 12}),
        json!({"title": "T", "labels": (0..=MAX_CARD_ITEMS).map(|i| i.to_string()).collect::<Vec<_>>()}),
        json!({"title": "T", "assignees": [1]}),
        json!({"title": "T", "x": "y".repeat(MAX_CARD_BYTES)}),
    ] {
        assert_eq!(read_card(&bad), CardRead::Unreadable, "{bad}");
    }
}

#[test]
fn task_changes_become_card_fields_and_merge_per_field() {
    let p = Patch {
        title: Some(" New ".into()),
        notes: Some("".into()),
        due: Some(Some(DueInput { value: "2027-03-01T09:30".into(), all_day: false, zone: Some("Europe/Stockholm".into()) })),
        priority: Some(0),
        ..Patch::default()
    };
    let c = content_patch(&p);
    assert_eq!(Value::Object(c.clone()), json!({"title": "New", "notes": null, "due": {"at": "2027-03-01T09:30:00", "tz": "Europe/Stockholm"}, "priority": null}));
    let base = json!({"title": "Old", "notes": "n", "priority": 5, "x-future": 1, "via": "agent"}).as_object().cloned().unwrap();
    let after = apply_patch(&base, &c);
    assert_eq!(Value::Object(after), json!({"title": "New", "due": {"at": "2027-03-01T09:30:00", "tz": "Europe/Stockholm"}, "x-future": 1}), "unknown keys kept, the agent mark dropped");
    // Someone else changed the notes: no clash for a title change; a title they changed too: a clash.
    let fresh = json!({"title": "Old", "notes": "theirs"}).as_object().cloned().unwrap();
    let title = json!({"title": "Mine"}).as_object().cloned().unwrap();
    assert!(!clashes(&base, &fresh, &title));
    let fresh = json!({"title": "Theirs"}).as_object().cloned().unwrap();
    assert!(clashes(&base, &fresh, &title));
    assert!(!clashes(&base, &json!({"title": "Mine"}).as_object().cloned().unwrap(), &title), "the same change twice is no clash");
}

#[test]
fn roles_follow_power_levels() {
    let l = Levels { me: 0, card: 0, manage: 50, invite: 0, kick: 50, roles: 100, users_default: 0 };
    assert_eq!((role(100, &l), role(50, &l), role(0, &l)), ("owner", "manager", "member"));
    assert_eq!(role(i64::MAX, &l), "owner", "a creator in room version 12");
    // A viewer: the card events and members' default go up to 10, members stay members.
    let pl = json!({"users": {ANNA: 100, BO: 0}, "users_default": 0, "events": {CARD_EVENT: 0, PLACE_EVENT: 0}});
    let v = with_role(&pl, "@cy:example.com", "viewer").unwrap();
    assert_eq!(v["events"][CARD_EVENT], json!(10));
    assert_eq!(v["users_default"], json!(10));
    assert_eq!((v["users"][ANNA].clone(), v["users"][BO].clone(), v["users"]["@cy:example.com"].clone()), (json!(100), json!(10), json!(0)));
    let l = Levels { card: 10, users_default: 10, ..l };
    assert_eq!((role(0, &l), role(10, &l)), ("viewer", "member"));
    let m = with_role(&v, "@cy:example.com", "member").unwrap();
    assert!(m["users"].get("@cy:example.com").is_none(), "back to the default");
    let o = with_role(&m, BO, "manager").unwrap();
    assert_eq!(o["users"][BO], json!(50));
    assert!(with_role(&pl, BO, "admin").is_none());
    assert_eq!(initial_power_levels()["events"][BOARD_EVENT], json!(MANAGER));
}

#[test]
fn notices_group_changes_by_card() {
    let ch = |card: &str, action: &str, title: &str, from: Option<&str>, to: Option<&str>| Change {
        card: card.into(),
        action: action.into(),
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        title: title.into(),
        from_name: from.map(|f| f.to_uppercase()),
        to_name: to.map(|t| t.to_uppercase()),
    };
    let one = notice_content(&[ch("aaaaaaaaaaaaaaaa", "moved", "Plan <b>", Some("todo"), Some("doing"))]).unwrap();
    assert_eq!(one["msgtype"], "m.notice");
    assert_eq!(one["body"], "Moved \u{201c}Plan <b>\u{201d} from TODO to DOING");
    assert_eq!(one["formatted_body"], "Moved <b>Plan &lt;b&gt;</b> from TODO to DOING");
    assert_eq!(one[CHANGE_KEY], json!([{"card": "aaaaaaaaaaaaaaaa", "action": "moved", "from": "todo", "to": "doing"}]));
    // Made then moved: told as made, in its last column; moved back and forth: nothing; made and deleted: nothing.
    let many = notice_content(&[
        ch("aaaaaaaaaaaaaaaa", "created", "A", None, Some("todo")),
        ch("aaaaaaaaaaaaaaaa", "moved", "A", Some("todo"), Some("doing")),
        ch("bbbbbbbbbbbbbbbb", "moved", "B", Some("todo"), Some("doing")),
        ch("bbbbbbbbbbbbbbbb", "moved", "B", Some("doing"), Some("todo")),
        ch("cccccccccccccccc", "created", "C", None, Some("todo")),
        ch("cccccccccccccccc", "deleted", "C", None, None),
        ch("dddddddddddddddd", "done", "D", Some("doing"), Some("done")),
    ])
    .unwrap();
    assert_eq!(many["body"], "2 changes on the board:\n- Added \u{201c}A\u{201d} to DOING\n- Finished \u{201c}D\u{201d}");
    assert!(notice_content(&[ch("bbbbbbbbbbbbbbbb", "moved", "B", Some("todo"), Some("todo"))]).is_none());
}

/// A stand-in for the room: state by (type, key), events numbered.
#[derive(Default)]
struct Room {
    n: u32,
    state: HashMap<(String, String), (String, Value)>,
}

impl Room {
    fn put(&mut self, sender: &str, kind: &str, key: &str, content: Value) -> StateEvent {
        self.n += 1;
        let id = format!("$e{}", self.n);
        let replaces = self.state.get(&(kind.into(), key.into())).map(|x| x.0.clone());
        self.state.insert((kind.into(), key.into()), (id.clone(), content.clone()));
        StateEvent { kind: kind.into(), state_key: key.into(), event_id: id, sender: sender.into(), ts: 1_000 + i64::from(self.n), content, replaces }
    }

    /// Everything a user's writer would send now; their events in order.
    fn flush(&mut self, u: &User) -> (Vec<StateEvent>, Vec<Value>, Vec<String>) {
        let (jobs, conflicts) = due_jobs(&u.conn, u.list, FAR).unwrap();
        let (mut evs, mut notices) = (Vec::new(), Vec::new());
        for j in jobs {
            match j {
                Job::State { entry, event_type, state_key, content, sent_on, base } => {
                    let ev = self.put(u.me, event_type, &state_key, content);
                    state_sent(&u.conn, entry, &ev.event_id, sent_on.as_deref(), &base, 0).unwrap();
                    evs.push(ev);
                }
                Job::Notice { entries, content } => {
                    notice_sent(&u.conn, u.list, &entries, 0).unwrap();
                    notices.push(content);
                }
            }
        }
        (evs, notices, conflicts)
    }

    fn full(&self) -> Vec<StateEvent> {
        self.state
            .iter()
            .map(|((k, s), (id, c))| StateEvent { kind: k.clone(), state_key: s.clone(), event_id: id.clone(), sender: ANNA.into(), ts: 1, content: c.clone(), replaces: None })
            .collect()
    }
}

struct User {
    conn: rusqlite::Connection,
    list: i64,
    me: &'static str,
}

impl User {
    fn new(me: &'static str, level: i64) -> User {
        let conn = open_test_db();
        let list = create_list(&conn, "main", ROOM, me, "Board").unwrap().unwrap();
        set_levels(&conn, list, &Levels { me: level, ..Levels::default() }, Some(2)).unwrap();
        User { conn, list, me }
    }

    fn see(&self, evs: &[StateEvent]) -> Outcome {
        let mut all = Outcome::default();
        for e in evs {
            let o = apply_live(&self.conn, self.list, e).unwrap();
            all.gap |= o.gap;
            all.send |= o.send;
            all.conflicts.extend(o.conflicts);
        }
        all
    }

    fn board(&self) -> board::BoardView {
        board::load(&self.conn, self.list).unwrap().unwrap()
    }

    fn card(&self, title: &str) -> board::Card {
        self.board().cards.into_iter().find(|c| c.task.title == title).unwrap_or_else(|| panic!("no card {title}"))
    }

    fn outbox(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM board_outbox WHERE kind != 'notice'", [], |r| r.get(0)).unwrap()
    }
}

fn both(a: &User, b: &User, evs: &[StateEvent]) -> (Outcome, Outcome) {
    (a.see(evs), b.see(evs))
}

fn title(t: &str) -> Patch {
    Patch { title: Some(t.into()), ..Patch::default() }
}

/// Anna makes the board; Bo joins and reads its state.
fn board_of_two() -> (Room, User, User) {
    let mut room = Room::default();
    let (anna, bo) = (User::new(ANNA, 100), User::new(BO, 0));
    let ev = room.put(ANNA, BOARD_EVENT, "", initial_board("Release", None));
    anna.see(&[ev]);
    apply_full(&bo.conn, bo.list, &room.full(), 5).unwrap();
    (room, anna, bo)
}

#[test]
fn two_users_share_cards_moves_and_edits() {
    let (mut room, anna, bo) = board_of_two();
    assert_eq!(store::list(&bo.conn, bo.list).unwrap().unwrap().name, "Release", "the board's title names the list");

    // Anna adds a card: shown at once (pending), in the room after the writer ran.
    let id = create_card(&anna.conn, anna.list, &Patch { reminder_minutes: Some(Some(30)), due: Some(Some(DueInput { value: "2027-02-01".into(), all_day: true, zone: None })), ..title("Plan") }, None).unwrap().unwrap();
    assert!(anna.card("Plan").pending);
    let (evs, notices, _) = room.flush(&anna);
    assert_eq!(evs.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), [CARD_EVENT, PLACE_EVENT]);
    assert_eq!(evs[0].content["created_by"], ANNA);
    assert!(evs[0].content.as_object().unwrap().keys().all(|k| ["title", "due", "created_by", "created_ts"].contains(&k.as_str())), "the reminder stays with Anna: {}", evs[0].content);
    assert_eq!(notices[0]["body"], "Added \u{201c}Plan\u{201d} to To do");
    both(&anna, &bo, &evs);
    assert_eq!(anna.outbox(), 0, "the echo confirmed it");
    assert!(!anna.card("Plan").pending);
    assert_eq!(anna.card("Plan").task.id, id);
    assert_eq!(anna.card("Plan").task.reminder_minutes, Some(30));
    let on_bo = bo.card("Plan");
    assert_eq!((on_bo.column.as_str(), on_bo.task.due.as_deref(), on_bo.task.reminder_minutes), ("todo", Some("2027-02-01"), None));

    // Bo moves it to Done: done for Anna too.
    move_card(&bo.conn, &on_bo.task.id, "done", &Spot::default()).unwrap().unwrap();
    let (evs, notices, _) = room.flush(&bo);
    assert_eq!(notices[0]["body"], "Finished \u{201c}Plan\u{201d}");
    both(&anna, &bo, &evs);
    let c = anna.card("Plan");
    assert!(c.task.completed && c.column == "done");

    // At the same time Anna changes the title and Bo the notes: both stay.
    let bo_id = bo.card("Plan").task.id;
    crate::tasks::shared::update_card(&anna.conn, &id, &title("Plan v2")).unwrap().unwrap();
    crate::tasks::shared::update_card(&bo.conn, &bo_id, &Patch { notes: Some("Details".into()), ..Patch::default() }).unwrap().unwrap();
    let (a_evs, _, _) = room.flush(&anna);
    let (b_evs, _, _) = room.flush(&bo);
    both(&anna, &bo, &a_evs);
    let (_, ob) = both(&anna, &bo, &b_evs);
    assert!(ob.send && ob.conflicts.is_empty(), "{ob:?}");
    let (b_evs, _, _) = room.flush(&bo);
    assert_eq!(b_evs.len(), 1);
    both(&anna, &bo, &b_evs);
    for u in [&anna, &bo] {
        let c = u.card("Plan v2");
        assert_eq!(c.task.notes, "Details");
        assert_eq!(u.outbox(), 0);
    }

    // Both change the title: Anna's came first and stays; Bo is told.
    crate::tasks::shared::update_card(&anna.conn, &id, &title("Anna's")).unwrap().unwrap();
    crate::tasks::shared::update_card(&bo.conn, &bo_id, &title("Bo's")).unwrap().unwrap();
    let (a_evs, _, _) = room.flush(&anna);
    let (b_evs, _, _) = room.flush(&bo);
    both(&anna, &bo, &a_evs);
    let (_, ob) = both(&anna, &bo, &b_evs);
    assert_eq!(ob.conflicts.len(), 1);
    let (b_evs, _, _) = room.flush(&bo);
    both(&anna, &bo, &b_evs);
    assert_eq!(anna.card("Anna's").task.notes, "Details");
    assert_eq!(bo.card("Anna's").task.id, bo_id);

    // A change Bo made on a card Anna changed meanwhile, both on the title,
    // found before sending: dropped and reported.
    crate::tasks::shared::update_card(&anna.conn, &id, &title("A3")).unwrap().unwrap();
    let (a_evs, _, _) = room.flush(&anna);
    crate::tasks::shared::update_card(&bo.conn, &bo_id, &title("B3")).unwrap().unwrap();
    both(&anna, &bo, &a_evs);
    let (b_evs, _, conflicts) = room.flush(&bo);
    assert!(b_evs.is_empty() && conflicts.len() == 1);
    assert_eq!(bo.card("A3").task.id, bo_id);
}

#[test]
fn deletes_redactions_gaps_and_hostile_cards() {
    let (mut room, anna, bo) = board_of_two();
    create_card(&anna.conn, anna.list, &title("Keep"), None).unwrap().unwrap();
    let gone = create_card(&anna.conn, anna.list, &title("Gone"), Some("doing")).unwrap().unwrap();
    let (evs, _, _) = room.flush(&anna);
    both(&anna, &bo, &evs);
    assert_eq!(bo.card("Gone").column, "doing");

    // Deleted by Anna: {} in the room, gone for both.
    delete_card(&anna.conn, &gone).unwrap().unwrap();
    assert!(anna.board().cards.iter().all(|c| c.task.title != "Gone"), "gone at once");
    let (evs, notices, _) = room.flush(&anna);
    assert_eq!((evs.len(), evs[0].content.clone()), (1, json!({})));
    assert_eq!(notices[0]["body"], "Deleted \u{201c}Gone\u{201d}");
    both(&anna, &bo, &evs);
    assert_eq!(bo.board().cards.len(), 1);

    // A redacted card (same event, content emptied by the server) read with the state.
    let keep_id = room.state.keys().find(|(k, s)| k == CARD_EVENT && room.state[&(k.clone(), s.clone())].1 != json!({})).unwrap().1.clone();
    apply_full(&bo.conn, bo.list, &room.full(), 10).unwrap();
    assert_eq!(bo.board().cards.len(), 1, "read again: nothing changes");
    room.state.get_mut(&(CARD_EVENT.to_string(), keep_id.clone())).unwrap().1 = json!({});
    apply_full(&bo.conn, bo.list, &room.full(), 11).unwrap();
    assert!(bo.board().cards.is_empty(), "a redacted card counts as deleted");

    // A change replacing one Bo never saw: a gap, read the state again.
    let ev = StateEvent { kind: PLACE_EVENT.into(), state_key: keep_id.clone(), event_id: "$x".into(), sender: ANNA.into(), ts: 9_999, content: json!({"column": "done"}), replaces: Some("$unseen".into()) };
    assert!(bo.see(&[ev]).gap);

    // Hostile content from another member: not shown, nothing breaks.
    let evil = room.put("@mallory:example.com", CARD_EVENT, "mmmmmmmmmmmmmmmm", json!({"title": {"html": "<script>"}, "notes": 5}));
    let bad_key = room.put("@mallory:example.com", CARD_EVENT, "../../etc", json!({"title": "Sneaky"}));
    bo.see(&[evil, bad_key]);
    assert!(bo.board().cards.iter().all(|c| c.task.title != "Sneaky"));
}

#[test]
fn viewers_cannot_change_cards_and_managers_set_columns() {
    let (mut room, anna, bo) = board_of_two();
    create_card(&anna.conn, anna.list, &title("Look"), None).unwrap().unwrap();
    let (evs, _, _) = room.flush(&anna);
    both(&anna, &bo, &evs);
    set_levels(&bo.conn, bo.list, &Levels { me: 0, card: 10, users_default: 10, ..Levels::default() }, None).unwrap();
    let c = bo.card("Look");
    assert!(!c.task.can_write);
    assert_eq!(crate::tasks::shared::update_card(&bo.conn, &c.task.id, &title("No")).unwrap(), Err(TaskError::ReadOnly));
    assert_eq!(move_card(&bo.conn, &c.task.id, "done", &Spot::default()).unwrap(), Err(TaskError::ReadOnly));
    assert_eq!(create_card(&bo.conn, bo.list, &title("No"), None).unwrap(), Err(TaskError::ReadOnly));
    let view = shared_view(&bo.conn, bo.list).unwrap().unwrap();
    assert_eq!((view.role.as_str(), view.can_manage), ("viewer", false));
    let mut cols = Board::default();
    cols.columns.push(board::Column { id: "review".into(), name: "Review".into(), role: None, extra: Map::new() });
    assert_eq!(set_layout(&bo.conn, bo.list, &cols).unwrap(), Err(TaskError::ReadOnly));

    // Anna (owner) adds a column and turns notices off; Bo sees both.
    set_layout(&anna.conn, anna.list, &cols).unwrap().unwrap();
    set_board_fields(&anna.conn, anna.list, json!({"notices": "off"}).as_object().cloned().unwrap()).unwrap().unwrap();
    let (evs, _, _) = room.flush(&anna);
    assert_eq!(evs.len(), 1, "one board event for both changes");
    assert_eq!(evs[0].content["title"], "Release", "the rest of the board is kept");
    both(&anna, &bo, &evs);
    assert_eq!(bo.board().columns.len(), 4);
    assert!(!shared_view(&bo.conn, bo.list).unwrap().unwrap().notices);
    let id = anna.card("Look").task.id;
    move_card(&anna.conn, &id, "review", &Spot::default()).unwrap().unwrap();
    let (evs, notices, _) = room.flush(&anna);
    assert!(notices.is_empty(), "notices are off");
    both(&anna, &bo, &evs);
    assert_eq!(bo.card("Look").column, "review");

    // A board from a newer Rave: read-only.
    let newer = room.put(ANNA, BOARD_EVENT, "", json!({"format": 2, "columns": [{"id": "todo", "name": "", "role": "todo"}]}));
    anna.see(&[newer]);
    assert!(shared_view(&anna.conn, anna.list).unwrap().unwrap().newer_format);
    assert_eq!(move_card(&anna.conn, &id, "todo", &Spot::default()).unwrap(), Err(TaskError::ReadOnly));
}

#[test]
fn refused_changes_go_back_and_leaving_keeps_the_cards() {
    let (mut room, anna, bo) = board_of_two();
    create_card(&anna.conn, anna.list, &title("Mine"), None).unwrap().unwrap();
    let (evs, _, _) = room.flush(&anna);
    both(&anna, &bo, &evs);
    let id = bo.card("Mine").task.id;
    // Refused for good (no permission after all): dropped, the card as the room has it.
    crate::tasks::shared::update_card(&bo.conn, &id, &title("Changed")).unwrap().unwrap();
    assert_eq!(bo.card("Changed").task.id, id);
    let (jobs, _) = due_jobs(&bo.conn, bo.list, FAR).unwrap();
    let entries: Vec<i64> = jobs.iter().filter_map(|j| if let Job::State { entry, .. } = j { Some(*entry) } else { None }).collect();
    send_failed(&bo.conn, bo.list, &entries, None, 0).unwrap();
    assert_eq!(bo.card("Mine").task.id, id);
    // Network trouble: kept for later.
    crate::tasks::shared::update_card(&bo.conn, &id, &title("Later")).unwrap().unwrap();
    let (jobs, _) = due_jobs(&bo.conn, bo.list, FAR).unwrap();
    let entries: Vec<i64> = jobs.iter().filter_map(|j| if let Job::State { entry, .. } = j { Some(*entry) } else { None }).collect();
    send_failed(&bo.conn, bo.list, &entries, Some(FAR + 1), now_ms()).unwrap();
    assert_eq!(due_jobs(&bo.conn, bo.list, FAR).unwrap().0.iter().filter(|j| matches!(j, Job::State { .. })).count(), 0);
    assert_eq!(bo.card("Later").task.id, id);

    // Leaving: the cards and columns stay as a list of Rave's own.
    let kept = detach(&anna.conn, anna.list).unwrap().unwrap();
    let l = store::list(&anna.conn, kept).unwrap().unwrap();
    assert_eq!((l.kind.as_str(), l.name.as_str(), l.view.as_str()), ("local", "Release (from @anna:example.com)", "board"));
    let v = board::load(&anna.conn, kept).unwrap().unwrap();
    assert_eq!(v.cards.iter().map(|c| c.task.title.as_str()).collect::<Vec<_>>(), ["Mine"]);
    assert!(super::room(&anna.conn, anna.list).unwrap().is_none());
    assert!(store::list(&anna.conn, anna.list).unwrap().is_none());
}

#[test]
fn limits_hold() {
    let (_room, anna, _bo) = board_of_two();
    assert!(matches!(create_card(&anna.conn, anna.list, &title(&"x".repeat(MAX_TITLE_CHARS + 1)), None).unwrap(), Err(TaskError::Invalid(_))));
    for i in 0..(MAX_SHARED_BOARDS - 1) {
        create_list(&anna.conn, "external", &format!("!r{i}:example.org"), ANNA, "B").unwrap().unwrap();
    }
    assert_eq!(create_list(&anna.conn, "external", "!one-more:example.org", ANNA, "B").unwrap(), None);
    assert_eq!(create_list(&anna.conn, "main", ROOM, ANNA, "B").unwrap(), Some(anna.list), "the same room is the same list");
    assert!(is_card_id(&new_card_id()) && !is_card_id("ABCDEFGHIJKLMNOP"));
}
