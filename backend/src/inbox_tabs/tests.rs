use rusqlite::{Connection, params};

use super::classify::{MessageFacts, SenderFacts, classify, is_no_reply, is_social};
use super::signals::{self, HeaderSignals};
use super::*;
use crate::db::messages::{CategoryFilter, ListFilter, UpsertMessageParams};

// ---------------------------------------------------------------------------
// Header facts
// ---------------------------------------------------------------------------

#[test]
fn header_facts_are_read_from_a_header_block() {
    let raw = b"List-Id: The Example list\r\n <news.example.com>\r\nList-Unsubscribe: <mailto:u@example.com>\r\nPrecedence: bulk\r\nFeedback-ID: 1:2:example\r\n\r\nList-Post: <mailto:body@example.com>\r\n";
    let s = HeaderSignals::from_header_block(raw);
    assert_eq!(s.bits, signals::LIST_ID | signals::LIST_UNSUBSCRIBE | signals::PRECEDENCE_BULK | signals::ESP, "nothing after the blank line");
    assert_eq!(s.list_id.as_deref(), Some("news.example.com"), "the id inside the brackets, folded lines joined");

    let list = HeaderSignals::from_header_block(b"list-post: <mailto:dev@lists.example.org>\nprecedence: List\nList-Id: dev.lists.example.org\n");
    assert_eq!(list.bits, signals::LIST_POST | signals::PRECEDENCE_LIST | signals::LIST_ID);
    assert_eq!(list.list_id.as_deref(), Some("dev.lists.example.org"));

    assert_eq!(HeaderSignals::from_header_block(b"List-Post: NO (posting not allowed)\r\n").bits, 0, "an announcement list");
    assert_eq!(HeaderSignals::from_header_block(b"Auto-Submitted: auto-generated\r\n").bits, signals::AUTO_GENERATED);
    assert_eq!(HeaderSignals::from_header_block(b"Auto-Submitted: auto-replied\r\n").bits, signals::AUTO_REPLIED);
    assert_eq!(HeaderSignals::from_header_block(b"Auto-Submitted: no\r\n").bits, 0);
    assert_eq!(HeaderSignals::from_header_block(b"").bits, 0);

    let gmail = HeaderSignals::from_header_block(b"X-Rave-Gmail-Category: CATEGORY_FORUMS\r\n");
    assert_eq!(signals::gmail(gmail.bits), Some(Category::Forums));
    let personal = HeaderSignals::from_header_block(b"X-Rave-Gmail-Category: personal\r\n");
    assert_eq!(signals::gmail(personal.bits), Some(Category::Primary));
    assert_eq!(signals::gmail(HeaderSignals::from_header_block(b"X-Rave-Gmail-Category: junk\r\n").bits), None);
}

#[test]
fn the_sync_fetches_every_field_the_categories_read() {
    for items in [crate::imap::client::HEADER_FETCH_ITEMS, crate::imap::client::HEADER_FETCH_ITEMS_BASIC] {
        assert!(items.contains(signals::FETCH_FIELDS), "{items}");
    }
    for field in signals::ESP_FIELDS {
        assert!(signals::FETCH_FIELDS.split(' ').any(|f| f == *field), "{field}");
    }
}

// ---------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------

fn facts(known: &[&str], rules: &[(&str, Category)]) -> SenderFacts {
    SenderFacts {
        known: std::sync::Arc::new(known.iter().map(|a| a.to_string()).collect()),
        rules: rules.iter().map(|(a, c)| (a.to_string(), *c)).collect(),
    }
}

#[test]
fn categories_follow_the_rules_in_order() {
    use Category::*;
    let gmail_promo = (Promotions.code() + 1) << signals::GMAIL_SHIFT;
    let gmail_personal = 1 << signals::GMAIL_SHIFT;
    let list = signals::LIST_ID | signals::LIST_UNSUBSCRIBE;
    let s = facts(&["alice@example.com"], &[("deals@shop.example", Primary), ("bob@example.org", Updates)]);
    // (from, bits, fetched, reply to the user, expected, why)
    let cases: &[(&str, i64, bool, bool, Category, &str)] = &[
        ("bob@example.org", 0, false, true, Updates, "a sender rule comes first"),
        ("deals@shop.example", list, false, false, Primary, "a rule beats the list headers"),
        ("stranger@example.net", list, false, true, Primary, "a reply to the user"),
        ("Alice@Example.com", 0, false, false, Primary, "a known person, any case"),
        ("alice@example.com", list | signals::LIST_POST, false, false, Forums, "a known person posting to a list goes with the list"),
        ("alice@example.com", list, false, false, Promotions, "a known person's newsletter"),
        ("news@shop.example", list | gmail_promo, true, false, Promotions, "Gmail's category on fetched mail"),
        ("news@shop.example", list | gmail_personal, true, false, Promotions, "Gmail's Primary never promotes (the header may be the sender's)"),
        ("carol@example.net", gmail_personal | signals::ESP, true, false, Updates, "nor beats a mail service's marker"),
        ("news@shop.example", gmail_personal | list, false, false, Promotions, "Gmail's category only counts on fetched mail"),
        ("notification@facebookmail.com", list, false, false, Social, "a social network"),
        ("jobs@mail.linkedin.com", 0, false, false, Social, "a social network's subdomain"),
        ("server@example.net", signals::AUTO_GENERATED, false, false, Updates, "auto-generated"),
        ("bob@example.net", signals::AUTO_REPLIED, false, false, Primary, "an out-of-office reply is a person's"),
        ("dev@lists.example.org", signals::LIST_ID | signals::LIST_POST, false, false, Forums, "a discussion list"),
        ("owner@lists.example.org", signals::PRECEDENCE_LIST, false, false, Forums, "Precedence: list"),
        ("notifications@code.example", signals::LIST_ID | signals::LIST_POST, false, false, Updates, "list mail from a no-reply sender"),
        ("news@shop.example", signals::LIST_UNSUBSCRIBE, false, false, Promotions, "a newsletter"),
        ("offers@shop.example", signals::PRECEDENCE_BULK, false, false, Promotions, "bulk mail"),
        ("orders@shop.example", signals::ESP, false, false, Updates, "transactional mail from a mail service"),
        ("no-reply@bank.example", 0, false, false, Updates, "a no-reply sender"),
        ("carol@example.net", 0, false, false, Primary, "everything else"),
        ("", 0, false, false, Primary, "no sender"),
    ];
    for (from, bits, fetched, reply, want, why) in cases {
        let got = classify(&MessageFacts { from_address: from, signals: *bits, fetched: *fetched, reply_to_user: *reply }, &s);
        assert_eq!(got, *want, "{why}: {from}");
    }
}

#[test]
fn no_reply_and_social_senders() {
    for a in ["noreply@example.com", "no-reply+abc@example.com", "Do_Not_Reply@example.com", "notifications@example.com", "alerts@bank.example", "MAILER-DAEMON@example.com"] {
        assert!(is_no_reply(a), "{a}");
    }
    for a in ["alice@example.com", "info@example.com", "noreply", "replies@example.com"] {
        assert!(!is_no_reply(a), "{a}");
    }
    for a in ["a@facebookmail.com", "a@e.linkedin.com", "a@x.com"] {
        assert!(is_social(a), "{a}");
    }
    for a in ["a@notlinkedin.com", "a@x.com.example", "a@example.com", "x.com"] {
        assert!(!is_social(a), "{a}");
    }
}

#[test]
fn category_names_and_codes_round_trip() {
    for c in Category::ALL {
        assert_eq!(Category::from_code(c.code()), Some(c));
        assert_eq!(Category::parse(c.name()), Some(c));
    }
    assert_eq!(Category::parse("Promotions"), Some(Category::Promotions));
    assert_eq!(Category::parse("spam"), None);
    assert_eq!(Category::from_code(9), None);
}

// ---------------------------------------------------------------------------
// The cache
// ---------------------------------------------------------------------------

fn folder(conn: &Connection, name: &str, flags: &str) {
    conn.execute("INSERT OR IGNORE INTO folders (name, flags) VALUES (?1, ?2)", params![name, flags]).unwrap();
}

fn message(conn: &Connection, folder: &str, uid: u32, from: &str, seen: bool) {
    let mid = format!("<{folder}-{uid}@example.com>");
    crate::db::messages::upsert_message(conn, folder, uid, UpsertMessageParams { message_id: Some(&mid), in_reply_to: None, references_header: None, subject: "S", from_address: from, from_name: "", to_json: "[]", cc_json: "[]", date: "", date_epoch: i64::from(uid) * 100, flags_csv: if seen { "\\Seen" } else { "" }, size: 1, has_attachments: false, snippet: "", reaction: None })
        .unwrap();
}

fn category(conn: &Connection, folder: &str, uid: u32) -> Category {
    let code: i64 = conn.query_row("SELECT category FROM messages WHERE folder = ?1 AND uid = ?2", params![folder, uid], |r| r.get(0)).unwrap();
    Category::from_code(code).unwrap()
}

fn header(uid: u32, from: &str, raw: &[u8]) -> crate::imap::types::ImapMessageHeader {
    crate::imap::types::ImapMessageHeader {
        uid,
        subject: Some("S".into()),
        from: vec![crate::imap::types::EmailAddress { name: None, address: from.into() }],
        to: vec![],
        date: None,
        date_epoch: i64::from(uid),
        flags: vec![],
        has_attachments: false,
        size: 1,
        message_id: None,
        in_reply_to: None,
        references: None,
        cc: vec![],
        reaction: None,
        fetched_from: Some(String::new()),
        delivered_to: vec![],
        arrived: None,
        signals: Some(HeaderSignals::from_header_block(raw)),
    }
}

fn split_inbox(conn: &Connection, tabs: &str) {
    crate::db::display_preferences::update_preferences(
        conn,
        &crate::db::display_preferences::UpdateDisplayPreferences { split_inbox: Some(true), inbox_tabs: Some(tabs.into()), ..Default::default() },
    )
    .unwrap();
}

#[test]
fn the_sync_classifies_with_the_users_own_data() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    folder(&conn, "Sent", "\\Sent");
    message(&conn, "Sent", 1, "me@example.com", true);
    conn.execute(r#"UPDATE messages SET to_addresses = '[{"name":null,"address":"Stranger@Example.net"}]' WHERE folder = 'Sent'"#, []).unwrap();
    conn.execute("INSERT INTO contacts (id, email, name) VALUES ('c1', 'alice@example.com', 'Alice')", []).unwrap();
    conn.execute("INSERT INTO known_addresses (email, last_sent) VALUES ('bob@example.org', 5)", []).unwrap();
    conn.execute("INSERT INTO identities (email) VALUES ('me@example.com')", []).unwrap();

    let list = b"List-Id: <news.shop.example>\r\nList-Unsubscribe: <https://shop.example/u>\r\n";
    let mut reply = header(5, "stranger@example.net", list);
    reply.in_reply_to = Some("<Sent-1@example.com>".into());
    // Bulk mail quoting the same Message-ID: the user never wrote to it.
    let mut forged = header(10, "offers@bulk.example", list);
    forged.references = Some("<other@example.com> <Sent-1@example.com>".into());
    let headers = vec![
        forged,
        header(1, "alice@example.com", b""),
        header(2, "bob@example.org", b""),
        header(3, "news@shop.example", list),
        header(4, "alice@example.com", list),
        reply,
        header(6, "carol@example.net", b""),
        header(8, "me@example.com", list),
        header(9, "me@example.com", b""),
    ];
    let facts = sender_facts(&conn).unwrap();
    for h in &headers {
        message(&conn, "INBOX", h.uid, &h.from[0].address, false);
        store_for_header(&conn, &facts, "INBOX", h, Some("")).unwrap();
    }
    let got: Vec<Category> = [1, 2, 3, 4, 5, 6, 8, 9, 10].into_iter().map(|u| category(&conn, "INBOX", u)).collect();
    use Category::*;
    assert_eq!(got, vec![Primary, Primary, Promotions, Promotions, Primary, Primary, Promotions, Primary, Promotions]);
    assert!(!reply_to_user(&conn, "stranger@example.net", Some("<nothing@example.com>"), None).unwrap());
    assert!(reply_to_user(&conn, "<STRANGER@example.net>", None, Some("<Sent-1@example.com>")).unwrap(), "the last References entry, any case");
    let list_id: Option<String> = conn.query_row("SELECT list_id FROM messages WHERE uid = 3 AND folder = 'INBOX'", [], |r| r.get(0)).unwrap();
    assert_eq!(list_id.as_deref(), Some("news.shop.example"));

    // A header without the field list is left for the backfill.
    message(&conn, "INBOX", 7, "dana@example.net", false);
    store_for_header(&conn, &facts, "INBOX", &crate::imap::types::ImapMessageHeader { signals: None, ..header(7, "dana@example.net", b"") }, None).unwrap();
    let unread = unread_by_category(&conn, "INBOX", None).unwrap();
    assert_eq!(unread.1, 1, "one not classified yet");
    assert_eq!(unread.0.get(&Promotions), Some(&4));
    assert_eq!(unread.0.get(&Primary), Some(&6), "unclassified mail counts as Primary");
}

/// Primary and the tabs share out the folder whatever tabs are shown, and
/// changing them changes no row.
#[test]
fn tabs_page_and_count_for_any_choice_of_tabs() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    // uid % 5 is the category.
    for uid in 1..=60u32 {
        message(&conn, "INBOX", uid, "a@example.com", uid % 2 == 0);
        conn.execute("UPDATE messages SET category = ?1, mail_signals = 0 WHERE uid = ?2", params![i64::from(uid % 5), uid]).unwrap();
    }
    let uids = |filter: ListFilter| -> Vec<u32> { crate::db::messages::get_messages_in(&conn, "INBOX", filter, 0, 100).unwrap().into_iter().map(|m| m.uid).collect() };
    let expect = |f: &dyn Fn(u32) -> bool| -> Vec<u32> { (1..=60u32).rev().filter(|u| f(*u)).collect() };
    let tab = |c: CategoryFilter| ListFilter { category: Some(c), ..Default::default() };

    assert_eq!(uids(tab(CategoryFilter::Only(2))), expect(&|u| u % 5 == 2));
    assert_eq!(uids(tab(CategoryFilter::AnyOf(vec![0, 3, 4]))), expect(&|u| ![1, 2].contains(&(u % 5))));
    assert_eq!(uids(tab(CategoryFilter::AnyOf(vec![0]))), expect(&|u| u % 5 == 0));
    let unread_forums = ListFilter { category: Some(CategoryFilter::Only(4)), unread: true, ..Default::default() };
    assert_eq!(uids(unread_forums.clone()), expect(&|u| u % 5 == 4 && u % 2 == 1));
    assert_eq!(crate::db::messages::count_messages_in(&conn, "INBOX", unread_forums).unwrap(), 6);
    assert_eq!(crate::db::messages::count_threads_in(&conn, "INBOX", tab(CategoryFilter::AnyOf(vec![0, 2, 3, 4]))).unwrap(), 48);

    // The settings pick the filter; nothing is classified again.
    let rows = || -> String { conn.query_row("SELECT group_concat(uid || ':' || category || ':' || mail_signals) FROM messages", [], |r| r.get(0)).unwrap() };
    let before = rows();
    assert_eq!(list_filter(&conn, "INBOX", Some(Category::Primary)).unwrap(), None, "split inbox off: the whole folder");
    split_inbox(&conn, "promotions,social");
    assert_eq!(list_filter(&conn, "INBOX", Some(Category::Primary)).unwrap(), Some(CategoryFilter::AnyOf(vec![0, 3, 4])));
    assert_eq!(list_filter(&conn, "INBOX", Some(Category::Forums)).unwrap(), Some(CategoryFilter::Only(4)));
    assert_eq!(list_filter(&conn, "INBOX", None).unwrap(), None, "no tab: the whole folder");
    assert_eq!(list_filter(&conn, "Archive", Some(Category::Promotions)).unwrap(), None, "no tabs outside the inbox");
    split_inbox(&conn, "");
    assert_eq!(list_filter(&conn, "INBOX", Some(Category::Primary)).unwrap(), None, "only Primary: all of it");
    assert_eq!(rows(), before, "no message row changes with the tabs");
}

/// The plans behind "a tab page is an indexed walk": a tab is one range of
/// its index, in list order; Primary walks the folder in list order and counts
/// a range per category; the unread counts read the unread rows only. No
/// sorting of a whole tab, and queries without a category term keep their
/// older indexes.
#[test]
fn tab_queries_walk_indexes_in_list_order() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    let plan = |sql: &str| -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(3)).unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>().join("; ")
    };
    let page = |cond: &str| plan(&format!("SELECT uid FROM messages WHERE folder = 'INBOX'{cond} ORDER BY date_epoch DESC, uid DESC LIMIT 50"));
    let tab = page(" AND category = 2");
    assert!(tab.contains("COVERING INDEX idx_messages_category_folder_date") && !tab.contains("TEMP B-TREE"), "{tab}");
    let primary = page(" AND category IN (0,3,4)");
    assert!(primary.contains("idx_messages_folder_date_thread") && !primary.contains("TEMP B-TREE"), "{primary}");
    let count = plan("SELECT COUNT(*) FROM messages WHERE folder = 'INBOX' AND category IN (0,3,4)");
    assert!(count.contains("COVERING INDEX idx_messages_category_folder_date"), "{count}");
    // INDEXED BY fails to prepare if the index cannot serve the query.
    unread_by_category(&conn, "INBOX", None).unwrap();
    unread_by_category(&conn, "INBOX", Some("")).unwrap();
    let counts = plan("SELECT category, COUNT(*) FROM messages INDEXED BY idx_messages_folder_unread_date WHERE folder = 'INBOX' AND flags NOT LIKE '%\\Seen%' GROUP BY category");
    assert!(counts.contains("idx_messages_folder_unread_date"), "{counts}");
    // The inbox's unclassified mail has its index; other folders' rows are
    // not in it.
    let bound_plan = |sql: &str, folder: &str| -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows = stmt.query_map([folder], |r| r.get::<_, String>(3)).unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>().join("; ")
    };
    let left = bound_plan(&format!("SELECT COUNT(*) FROM messages WHERE {}", unclassified_in("INBOX")), "INBOX");
    assert!(left.contains("idx_messages_folder_unclassified"), "{left}");
    let batch = bound_plan(&format!("SELECT uid FROM messages WHERE {} AND uid < 9 ORDER BY uid DESC LIMIT 5", unclassified_in("INBOX")), "INBOX");
    assert!(batch.contains("idx_messages_folder_unclassified") && !batch.contains("TEMP B-TREE"), "{batch}");
    let elsewhere = bound_plan(&format!("SELECT COUNT(*) FROM messages WHERE {}", unclassified_in("Archive")), "Archive");
    assert!(!elsewhere.contains("idx_messages_folder_unclassified"), "{elsewhere}");
    for other in [
        "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX'",
        "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX' AND fetched_from IS NULL",
        "SELECT uid FROM messages WHERE folder = 'INBOX' ORDER BY date_epoch DESC, uid DESC LIMIT 50",
    ] {
        let p = plan(other);
        assert!(!p.contains("category"), "{other}: {p}");
    }
}

#[test]
fn moving_teaches_the_sender_and_undo_puts_it_back() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    folder(&conn, "Archive", "");
    for uid in 1..=3 {
        message(&conn, "INBOX", uid, "News@Shop.example", false);
    }
    message(&conn, "INBOX", 4, "carol@example.net", false);
    message(&conn, "Archive", 1, "news@shop.example", true);
    let list = HeaderSignals::from_header_block(b"List-Unsubscribe: <https://shop.example/u>\r\n");
    let facts = sender_facts(&conn).unwrap();
    for uid in 1..=3 {
        store(&conn, "INBOX", uid, &list, classify(&MessageFacts { from_address: "news@shop.example", signals: list.bits, ..Default::default() }, &facts)).unwrap();
    }
    assert_eq!(category(&conn, "INBOX", 1), Category::Promotions);
    let folders = vec!["INBOX".to_string()];

    // One message on its own first: the rule later leaves it alone.
    let one = move_to(&conn, &folders, &[("INBOX".into(), 3)], Category::Updates, true, 10).unwrap();
    assert!(one.rules.is_empty());
    assert_eq!(category(&conn, "INBOX", 3), Category::Updates);

    let undo_rule = move_to(&conn, &folders, &[("INBOX".into(), 1)], Category::Primary, false, 20).unwrap();
    assert_eq!(undo_rule.rules, vec![RuleBefore { sender: "news@shop.example".into(), category: None }]);
    assert_eq!(category(&conn, "INBOX", 1), Category::Primary);
    assert_eq!(category(&conn, "INBOX", 2), Category::Primary, "the sender's other mail follows");
    assert_eq!(category(&conn, "INBOX", 3), Category::Updates, "a one-message choice stays");
    assert_eq!(category(&conn, "Archive", 1), Category::Primary, "only the folders with tabs change");
    assert_eq!(sender_rules(&conn).unwrap().get("news@shop.example"), Some(&Category::Primary));
    // Later mail from the sender follows the rule.
    message(&conn, "INBOX", 5, "news@shop.example", false);
    let facts = sender_facts(&conn).unwrap();
    store_for_header(&conn, &facts, "INBOX", &header(5, "news@shop.example", b"List-Unsubscribe: <https://shop.example/u>\r\n"), Some("")).unwrap();
    assert_eq!(category(&conn, "INBOX", 5), Category::Primary);

    undo(&conn, &folders, &undo_rule).unwrap();
    assert!(sender_rules(&conn).unwrap().is_empty());
    for uid in [1, 2, 5] {
        assert_eq!(category(&conn, "INBOX", uid), Category::Promotions, "{uid} back by its headers");
    }
    assert_eq!(category(&conn, "INBOX", 3), Category::Updates);
    undo(&conn, &folders, &one).unwrap();
    assert_eq!(category(&conn, "INBOX", 3), Category::Promotions, "the one message back as it was");
    let manual: bool = conn.query_row("SELECT category_manual FROM messages WHERE folder = 'INBOX' AND uid = 3", [], |r| r.get(0)).unwrap();
    assert!(!manual);
    assert_eq!(category(&conn, "INBOX", 4), Category::Primary, "other senders untouched");
}

#[test]
fn the_backfill_stores_only_rows_still_unclassified() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    for uid in 1..=4 {
        message(&conn, "INBOX", uid, "offers@shop.example", false);
    }
    // 4 was classified by the sync meanwhile.
    store(&conn, "INBOX", 4, &HeaderSignals::default(), Category::Social).unwrap();
    let batch = unclassified_batch(&conn, "INBOX", u32::MAX, 2).unwrap();
    assert_eq!(batch.iter().map(|m| m.uid).collect::<Vec<_>>(), vec![3, 2], "newest first, a bounded batch");
    let bulk = HeaderSignals::from_header_block(b"Precedence: bulk\r\n");
    let found: Vec<(u32, HeaderSignals)> = [1, 2, 3, 4].into_iter().map(|u| (u, bulk.clone())).collect();
    assert_eq!(store_backfill(&conn, "INBOX", &found).unwrap(), 3);
    assert_eq!(category(&conn, "INBOX", 1), Category::Promotions);
    assert_eq!(category(&conn, "INBOX", 4), Category::Social, "not read again");
    assert!(unclassified_batch(&conn, "INBOX", u32::MAX, 10).unwrap().is_empty());
}

/// "Only this message" on mail whose headers were not read yet keeps it for
/// the backfill: the facts are read, the user's choice stays. Undo puts the
/// tab back and leaves the facts as they are by then.
#[test]
fn a_one_message_choice_before_the_headers_were_read_keeps_them_for_the_backfill() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    message(&conn, "INBOX", 1, "news@shop.example", false);
    let folders = vec!["INBOX".to_string()];
    let one = move_to(&conn, &folders, &[("INBOX".into(), 1)], Category::Forums, true, 10).unwrap();
    assert_eq!(one.messages, vec![MessageBefore { folder: "INBOX".into(), uid: 1, category: Category::Primary, manual: false }]);
    assert_eq!(unclassified_batch(&conn, "INBOX", u32::MAX, 10).unwrap().len(), 1, "still to be read");

    let bulk = HeaderSignals::from_header_block(b"Precedence: bulk\r\n");
    assert_eq!(store_backfill(&conn, "INBOX", &[(1, bulk.clone())]).unwrap(), 1);
    assert_eq!(category(&conn, "INBOX", 1), Category::Forums, "the user's choice stays");
    let bits = || -> Option<i64> { conn.query_row("SELECT mail_signals FROM messages WHERE folder = 'INBOX' AND uid = 1", [], |r| r.get(0)).unwrap() };
    assert_eq!(bits(), Some(bulk.bits), "the facts are read");
    // The sync storing the header again keeps the choice too.
    store(&conn, "INBOX", 1, &bulk, Category::Promotions).unwrap();
    assert_eq!(category(&conn, "INBOX", 1), Category::Forums);

    undo(&conn, &folders, &one).unwrap();
    assert_eq!(category(&conn, "INBOX", 1), Category::Primary);
    assert_eq!(bits(), Some(bulk.bits), "undo keeps the facts read since: the row is not left unclassified");
    assert_eq!(unread_by_category(&conn, "INBOX", None).unwrap().1, 0);
}

/// A move teaches at most `MAX_SENDERS` senders; past that nothing changes.
#[test]
fn a_move_with_too_many_senders_changes_nothing() {
    let conn = crate::db::pool::open_test_db();
    folder(&conn, "INBOX", "");
    let n = MAX_SENDERS as u32 + 1;
    for uid in 1..=n {
        message(&conn, "INBOX", uid, &format!("sender{uid}@example.com"), false);
    }
    let folders = vec!["INBOX".to_string()];
    let all: Vec<(String, u32)> = (1..=n).map(|u| ("INBOX".to_string(), u)).collect();
    assert_eq!(move_to(&conn, &folders, &all, Category::Updates, false, 10), Err(MoveError::TooManySenders(n as usize)));
    assert!(sender_rules(&conn).unwrap().is_empty());
    assert_eq!(category(&conn, "INBOX", 1), Category::Primary);
    // One by one is not a sender move: no limit but the request's.
    move_to(&conn, &folders, &all, Category::Updates, true, 10).unwrap();
    assert_eq!(category(&conn, "INBOX", n), Category::Updates);
    // At the limit, every sender's mail moves in one pass per folder.
    let some = &all[..MAX_SENDERS];
    let undo_some = move_to(&conn, &folders, some, Category::Social, false, 20).unwrap();
    assert_eq!(undo_some.rules.len(), MAX_SENDERS);
    assert_eq!(category(&conn, "INBOX", 1), Category::Social);
    undo(&conn, &folders, &undo_some).unwrap();
    assert_eq!(category(&conn, "INBOX", 1), Category::Updates, "back to the one-message choice");
}
