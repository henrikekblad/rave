//! Document fields: the lists, a file's values checked by their kind, the
//! ASN, notes, the rules, and the date and rules on new files.

use rusqlite::Connection;

use super::auto;
use super::rules::{self, DocRuleAction, DocRuleBody, DocRuleCondition, Facts};
use super::store::{self as ds, DocChange, DocError, DocFieldChange, List};
use crate::files::db::{self as fdb, NewContent, OnExisting};
use crate::search::files::{DONE, FileDoc, NONE, PENDING};

fn conn() -> Connection {
    crate::db::pool::open_test_db()
}

fn content(sha: &str) -> NewContent {
    NewContent { sha256: sha.repeat(32), size: 3, mime: "application/pdf".into(), created_by: "web".into(), note: None, source: "upload".into() }
}

fn file(c: &Connection, parent: Option<i64>, name: &str) -> i64 {
    let sha = format!("{:02x}", name.len() % 256);
    fdb::add_file(c, parent, name, &content(&sha), OnExisting::Rename, None, crate::files::now()).unwrap().0.id
}

#[test]
fn lists_are_unique_whatever_the_case_and_deleting_keeps_the_files() {
    let c = conn();
    let t = ds::add_named(&c, List::Types, "  Invoice ", 1).unwrap();
    assert_eq!(ds::add_named(&c, List::Types, "invoice", 1), Err(DocError::Taken("invoice".into())));
    assert!(matches!(ds::add_named(&c, List::Types, " ", 1), Err(DocError::Invalid(_))));
    assert!(matches!(ds::add_named(&c, List::Types, &"x".repeat(200), 1), Err(DocError::Invalid(_))));
    assert_eq!(ds::find_or_add(&c, List::Types, "INVOICE", 1).unwrap(), t);
    let r = ds::add_named(&c, List::Types, "Receipt", 1).unwrap();
    assert_eq!(ds::rename_named(&c, List::Types, r, "invoice"), Err(DocError::Taken("invoice".into())));
    ds::rename_named(&c, List::Types, r, "Kvitto").unwrap();
    let f = file(&c, None, "a.pdf");
    ds::apply(&c, f, &DocChange { type_id: Some(Some(t)), correspondent: Some(Some("Example Energy".into())), ..Default::default() }, 2).unwrap();
    let l = ds::lists(&c).unwrap();
    assert_eq!(l.types.iter().map(|t| (t.name.as_str(), t.count)).collect::<Vec<_>>(), [("Invoice", 1), ("Kvitto", 0)]);
    assert_eq!(l.correspondents[0].name, "Example Energy");
    // Same name again: the same correspondent.
    let g = file(&c, None, "b.pdf");
    ds::apply(&c, g, &DocChange { correspondent: Some(Some("example energy".into())), ..Default::default() }, 2).unwrap();
    assert_eq!(ds::lists(&c).unwrap().correspondents.len(), 1);
    ds::delete_named(&c, List::Types, t).unwrap();
    let d = ds::document(&c, f).unwrap();
    assert_eq!((d.summary.type_id, d.summary.correspondent.as_deref()), (None, Some("Example Energy")));
    assert_eq!(ds::delete_named(&c, List::Types, t), Err(DocError::NotFound));
}

#[test]
fn values_are_checked_by_their_kind() {
    let c = conn();
    let def = |kind: &str, options: &[&str], currency: &str| {
        let opts: Vec<String> = options.iter().map(|s| s.to_string()).collect();
        let id = ds::add_field(&c, &format!("F {kind}"), kind, &opts, currency, 1).unwrap();
        ds::field_def(&c, id).unwrap()
    };
    let (s, n, m, d, b, u, sel) = (
        def("string", &[], ""),
        def("number", &[], ""),
        def("monetary", &[], "sek"),
        def("date", &[], ""),
        def("boolean", &[], ""),
        def("url", &[], ""),
        def("select", &["Open", "Paid", "open"], ""),
    );
    assert_eq!(sel.options, ["Open", "Paid"], "duplicates go");
    assert_eq!(m.currency, "SEK");
    assert!(matches!(ds::add_field(&c, "x", "colour", &[], "", 1), Err(DocError::Invalid(_))));
    assert!(matches!(ds::add_field(&c, "y", "select", &[], "", 1), Err(DocError::Invalid(_))));
    assert!(matches!(ds::add_field(&c, "z", "monetary", &[], "kronor", 1), Err(DocError::Invalid(_))));
    assert_eq!(ds::add_field(&c, "f string", "string", &[], "", 1), Err(DocError::Taken("f string".into())));

    let ok = |def: &ds::DocFieldDef, v: &str| ds::clean_value(def, v, None).map(|(t, _, c)| (t, c));
    assert_eq!(ok(&s, " INV-1 ").unwrap().0, "INV-1");
    assert_eq!(ok(&n, "1 250,5").unwrap().0, "1250.5");
    assert_eq!(ok(&n, "1,250.50").unwrap().0, "1250.5");
    assert!(ok(&n, "twelve").is_err());
    assert_eq!(ok(&m, "1 250,50 kr").unwrap(), ("1250.50".into(), "SEK".into()));
    assert_eq!(ok(&m, "EUR12.5").unwrap(), ("12.50".into(), "EUR".into()));
    assert_eq!(ok(&m, "€ 9,99").unwrap(), ("9.99".into(), "EUR".into()));
    assert_eq!(ok(&m, "100").unwrap(), ("100.00".into(), "SEK".into()), "the field's currency");
    assert_eq!(ds::clean_value(&m, "100", Some("usd")).unwrap().2, "USD");
    assert!(ok(&m, "lots").is_err());
    assert_eq!(ok(&d, "2026-12-22").unwrap().0, "2026-12-22");
    assert!(ok(&d, "22/12/2026").is_err() && ok(&d, "2026-02-30").is_err());
    assert_eq!(ok(&b, "Ja").unwrap().0, "true");
    assert_eq!(ok(&b, "no").unwrap().0, "false");
    assert!(ok(&b, "maybe").is_err());
    assert!(ok(&u, "https://example.com/x").is_ok() && ok(&u, "javascript:alert(1)").is_err() && ok(&u, "example.com").is_err());
    assert_eq!(ok(&sel, "paid").unwrap().0, "Paid");
    assert!(ok(&sel, "Closed").is_err());

    // Values on a file; an option taken away goes from the files.
    let f = file(&c, None, "a.pdf");
    let set = |field: i64, v: Option<&str>| DocFieldChange { field_id: field, value: v.map(str::to_string), currency: None };
    ds::apply(&c, f, &DocChange { fields: Some(vec![set(m.id, Some("1250,50")), set(sel.id, Some("open")), set(s.id, Some("x"))]), ..Default::default() }, 2).unwrap();
    let vals = ds::values(&c, f).unwrap();
    assert_eq!(vals.len(), 3);
    // An option written otherwise: the files have it as it is written now.
    ds::update_field(&c, sel.id, None, Some(&["OPEN".to_string(), "Paid".to_string()]), None).unwrap();
    assert_eq!(ds::values(&c, f).unwrap().iter().find(|v| v.field_id == sel.id).map(|v| v.value.as_str()), Some("OPEN"));
    ds::update_field(&c, sel.id, Some("Status"), Some(&["Paid".to_string()]), None).unwrap();
    let vals = ds::values(&c, f).unwrap();
    assert!(!vals.iter().any(|v| v.field_id == sel.id), "{vals:?}");
    assert_eq!(ds::field_def(&c, sel.id).unwrap().name, "Status");
    // Cleared by null or an empty value.
    ds::apply(&c, f, &DocChange { fields: Some(vec![set(m.id, None), set(s.id, Some(" "))]), ..Default::default() }, 3).unwrap();
    assert!(ds::values(&c, f).unwrap().is_empty());
    // A bad value changes nothing of the others in the same change? The
    // caller's transaction is rolled back; here: the error names the field.
    let e = ds::apply(&c, f, &DocChange { fields: Some(vec![set(n.id, Some("abc"))]), ..Default::default() }, 3).unwrap_err();
    assert!(matches!(e, DocError::Invalid(ref why) if why.starts_with("F number")), "{e:?}");
    ds::delete_field(&c, n.id).unwrap();
    assert!(ds::field_def(&c, n.id).is_err());
}

#[test]
fn dates_asns_notes_and_what_has_none() {
    let c = conn();
    let f = file(&c, None, "a.pdf");
    let g = file(&c, None, "b.pdf");
    assert!(ds::document(&c, f).unwrap().summary.is_empty());
    assert!(matches!(ds::apply(&c, f, &DocChange { date: Some(Some("22.12.2026".into())), ..Default::default() }, 1), Err(DocError::Invalid(_))));
    ds::apply(&c, f, &DocChange { date: Some(Some("2026-12-22".into())), asn: Some(Some(5)), ..Default::default() }, 1).unwrap();
    assert_eq!(ds::next_asn(&c).unwrap(), 6);
    assert_eq!(ds::apply(&c, g, &DocChange { asn: Some(Some(5)), ..Default::default() }, 1), Err(DocError::AsnTaken("a.pdf".into())));
    assert!(matches!(ds::apply(&c, g, &DocChange { asn: Some(Some(0)), ..Default::default() }, 1), Err(DocError::Invalid(_))));
    // A date set by hand is not replaced by one read from the text.
    assert!(!ds::set_auto_date(&c, f, "2020-01-01", 2).unwrap());
    assert!(ds::set_auto_date(&c, g, "2020-01-01", 2).unwrap());
    let sums = ds::summaries(&c, &[f, g]).unwrap();
    assert_eq!((sums[&f].date.as_deref(), sums[&f].date_auto), (Some("2026-12-22"), false));
    assert_eq!((sums[&g].date.as_deref(), sums[&g].date_auto), (Some("2020-01-01"), true));
    ds::apply(&c, f, &DocChange { date: Some(None), asn: Some(None), ..Default::default() }, 3).unwrap();
    assert!(!ds::summaries(&c, &[f]).unwrap().contains_key(&f), "nothing set: no summary");

    let n = ds::add_note(&c, f, "  Paid by card  ", "alice@example.com", 4).unwrap();
    assert_eq!(n.body, "Paid by card");
    assert!(matches!(ds::add_note(&c, f, "   ", "a", 4), Err(DocError::Invalid(_))));
    ds::add_note(&c, f, "Second", "mcp:t1", 5).unwrap();
    assert_eq!(ds::notes(&c, f).unwrap().iter().map(|n| n.body.as_str()).collect::<Vec<_>>(), ["Paid by card", "Second"]);
    assert_eq!(ds::delete_note(&c, g, n.id), Err(DocError::NotFound), "only on its own file");
    ds::delete_note(&c, f, n.id).unwrap();
    assert_eq!(ds::notes(&c, f).unwrap().len(), 1);

    // Folders and the trash have none.
    let folder = fdb::create_folder(&c, None, "Bills", 1).unwrap().id;
    assert!(matches!(ds::apply(&c, folder, &DocChange { asn: Some(Some(9)), ..Default::default() }, 1), Err(DocError::Invalid(_))));
    fdb::trash(&c, g, 9).unwrap();
    assert_eq!(ds::apply(&c, g, &DocChange { asn: Some(Some(9)), ..Default::default() }, 1), Err(DocError::NotFound));
    // Deleting a file takes its fields with it.
    fdb::purge(&c, &[g]).unwrap();
    assert!(ds::all_summaries(&c).unwrap().is_empty());
}

fn rule(conditions: Vec<DocRuleCondition>, actions: Vec<DocRuleAction>) -> DocRuleBody {
    DocRuleBody { name: "Rule".into(), enabled: true, match_all: true, stop: false, conditions, actions }
}

fn cond(kind: &str, value: &str) -> DocRuleCondition {
    DocRuleCondition { kind: kind.into(), value: value.into(), folder_id: None }
}

fn act(kind: &str, id: Option<i64>) -> DocRuleAction {
    DocRuleAction { kind: kind.into(), id, tag_id: None, value: None }
}

#[test]
fn rules_are_checked_when_saved() {
    let c = conn();
    let t = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    let bad = [
        rule(vec![], vec![act("type", Some(t))]),
        rule(vec![cond("text", "x")], vec![]),
        rule(vec![cond("text", "")], vec![act("type", Some(t))]),
        rule(vec![cond("regex", "(unclosed")], vec![act("type", Some(t))]),
        rule(vec![cond("colour", "red")], vec![act("type", Some(t))]),
        rule(vec![DocRuleCondition { kind: "folder".into(), value: String::new(), folder_id: Some(999) }], vec![act("type", Some(t))]),
        rule(vec![cond("text", "x")], vec![act("type", Some(999))]),
        rule(vec![cond("text", "x")], vec![act("move", Some(999))]),
        rule(vec![cond("text", "x")], vec![DocRuleAction { kind: "tag".into(), id: None, tag_id: Some("nope".into()), value: None }]),
        rule(vec![cond("text", "x")], vec![act("delete", None)]),
    ];
    for b in &bad {
        assert!(matches!(rules::create(&c, b, 1), Err(DocError::Invalid(_) | DocError::Regex(_))), "{b:?}");
    }
    let r = rules::create(&c, &rule(vec![cond("text", "  faktura ")], vec![act("type", Some(t)), act("move", Some(0))]), 1).unwrap();
    assert_eq!(r.conditions[0].value, "faktura");
    let r2 = rules::create(&c, &DocRuleBody { name: "Second".into(), ..rule(vec![cond("name", "x")], vec![act("type", Some(t))]) }, 1).unwrap();
    rules::reorder(&c, &[r2.id, r.id]).unwrap();
    assert_eq!(rules::list(&c).unwrap().iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Second", "Rule"]);
    let changed = rules::update(&c, r.id, &DocRuleBody { enabled: false, ..rule(vec![cond("sender", "@example.com")], vec![act("type", Some(t))]) }, 2).unwrap();
    assert!(!changed.enabled && changed.conditions[0].kind == "sender");
    rules::delete(&c, r2.id).unwrap();
    assert_eq!(rules::list(&c).unwrap().len(), 1);
}

#[test]
fn a_rule_naming_something_deleted_is_marked_and_can_still_be_switched_off_or_deleted() {
    let c = conn();
    let t = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    let inbox = fdb::create_folder(&c, None, "Inbox", 1).unwrap().id;
    let in_inbox = DocRuleCondition { kind: "folder".into(), value: String::new(), folder_id: Some(inbox) };
    let r = rules::create(&c, &rule(vec![cond("text", "faktura")], vec![act("type", Some(t))]), 1).unwrap();
    let f = rules::create(&c, &rule(vec![in_inbox], vec![act("type", Some(t))]), 1).unwrap();
    assert!(!r.missing && !f.missing);
    ds::delete_named(&c, List::Types, t).unwrap();
    fdb::trash(&c, inbox, 2).unwrap();
    assert!(rules::list(&c).unwrap().iter().all(|r| r.missing));
    // Switched off and renamed as it is: not checked again.
    let body = DocRuleBody { name: "Old invoices".into(), enabled: false, match_all: r.match_all, stop: r.stop, conditions: r.conditions.clone(), actions: r.actions.clone() };
    let off = rules::update(&c, r.id, &body, 3).unwrap();
    assert!(!off.enabled && off.missing && off.name == "Old invoices");
    assert!(rules::update(&c, r.id, &DocRuleBody { name: " ".into(), ..body.clone() }, 3).is_err(), "the name is still checked");
    // Changing what it does checks it all.
    let t2 = ds::add_named(&c, List::Types, "Receipt", 3).unwrap();
    let still_gone = DocRuleBody { actions: vec![act("type", Some(t)), act("type", Some(t2))], ..body.clone() };
    assert!(matches!(rules::update(&c, r.id, &still_gone, 4), Err(DocError::Invalid(_))));
    let fixed = rules::update(&c, r.id, &DocRuleBody { actions: vec![act("type", Some(t2))], ..body }, 4).unwrap();
    assert!(!fixed.missing);
    rules::delete(&c, f.id).unwrap();
    assert_eq!(rules::list(&c).unwrap().len(), 1);
}

#[test]
fn rules_set_fields_tag_and_move_in_order() {
    let c = conn();
    crate::db::tags::create_tag(&c, "t-bills", "Bills", "#ff0000").unwrap();
    let tag = "t-bills".to_string();
    let inbox = fdb::create_folder(&c, None, "Inbox", 1).unwrap().id;
    let bills = fdb::create_folder(&c, None, "Bills", 1).unwrap().id;
    let invoice = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    let receipt = ds::add_named(&c, List::Types, "Receipt", 1).unwrap();
    let energy = ds::add_named(&c, List::Correspondents, "Example Energy", 1).unwrap();
    let amount = ds::add_field(&c, "Paid", "boolean", &[], "", 1).unwrap();
    let in_inbox = DocRuleCondition { kind: "folder".into(), value: String::new(), folder_id: Some(inbox) };
    rules::create(
        &c,
        &rule(
            vec![in_inbox, cond("regex", r"faktura\s*nr")],
            vec![
                act("type", Some(invoice)),
                act("correspondent", Some(energy)),
                DocRuleAction { kind: "tag".into(), id: None, tag_id: Some(tag.clone()), value: None },
                DocRuleAction { kind: "field".into(), id: Some(amount), tag_id: None, value: Some("no".into()) },
                act("move", Some(bills)),
            ],
        ),
        1,
    )
    .unwrap();
    // Any one condition; it comes after and wins on the type, then stops.
    rules::create(&c, &DocRuleBody { match_all: false, stop: true, ..rule(vec![cond("sender", "shop@example.com"), cond("name", "kvitto")], vec![act("type", Some(receipt))]) }, 1).unwrap();
    rules::create(&c, &rule(vec![cond("name", "kvitto")], vec![act("correspondent", Some(energy))]), 1).unwrap();

    // A file already called a.pdf in Bills: the moved one gets a new name.
    file(&c, Some(bills), "a.pdf");
    let a = file(&c, Some(inbox), "a.pdf");
    let folders = [inbox];
    let applied = rules::run(&c, a, &Facts { name: "a.pdf", folders: &folders, text: "Faktura nr 123", sender: None }, 5).unwrap();
    assert_eq!(applied.moved_from, Some(inbox));
    let f = fdb::get(&c, a).unwrap();
    assert_eq!((f.parent_id, f.name.as_str()), (Some(bills), "a (2).pdf"));
    let d = ds::document(&c, a).unwrap();
    assert_eq!((d.summary.doc_type.as_deref(), d.summary.correspondent.as_deref()), (Some("Invoice"), Some("Example Energy")));
    assert_eq!(d.fields[0].value, "false");
    assert_eq!(fdb::tags_of(&c, &[a]).unwrap()[&a][0].name, "Bills");

    // Not in Inbox: the first rule does not hold; the second (any) does and stops the third.
    let k = file(&c, None, "kvitto.jpg");
    let applied = rules::run(&c, k, &Facts { name: "kvitto.jpg", folders: &[], text: "", sender: Some("Shop <shop@example.com>") }, 5).unwrap();
    assert_eq!(applied.rules.len(), 1);
    let d = ds::document(&c, k).unwrap();
    assert_eq!((d.summary.doc_type.as_deref(), d.summary.correspondent), (Some("Receipt"), None));

    // A deleted folder and correspondent: the move and the correspondent
    // are skipped, the rest still done.
    let x = file(&c, Some(inbox), "x.pdf");
    fdb::trash(&c, bills, 6).unwrap();
    ds::delete_named(&c, List::Correspondents, energy).unwrap();
    let applied = rules::run(&c, x, &Facts { name: "x.pdf", folders: &folders, text: "FAKTURA NR 9", sender: None }, 7).unwrap();
    assert_eq!(applied.skipped.iter().map(|s| (s.action.as_str(), s.why.as_str())).collect::<Vec<_>>(), [("correspondent", "No such correspondent"), ("move", "No such folder")]);
    assert_eq!(fdb::get(&c, x).unwrap().parent_id, Some(inbox));
    let d = ds::document(&c, x).unwrap();
    assert_eq!((d.summary.doc_type.as_deref(), d.summary.correspondent), (Some("Invoice"), None));
    assert_eq!(fdb::tags_of(&c, &[x]).unwrap()[&x][0].name, "Bills");
}

#[test]
fn text_conditions_match_whatever_the_case_with_the_text_lowered_once() {
    let c = conn();
    let t = ds::add_named(&c, List::Types, "Receipt", 1).unwrap();
    let k = ds::add_named(&c, List::Correspondents, "Example Shop", 1).unwrap();
    // Two rules on the text, one on the name, one on the sender.
    rules::create(&c, &rule(vec![cond("text", "ÅRSBESKED")], vec![act("type", Some(t))]), 1).unwrap();
    rules::create(&c, &DocRuleBody { match_all: false, ..rule(vec![cond("text", "nothing here"), cond("sender", "SHOP.EXAMPLE")], vec![act("correspondent", Some(k))]) }, 1).unwrap();
    let f = file(&c, None, "scan.pdf");
    let text = format!("{}Årsbesked 2026", "x ".repeat(100_000));
    let applied = rules::run(&c, f, &Facts { name: "SCAN.pdf", folders: &[], text: &text, sender: Some("Orders <orders@shop.example>") }, 2).unwrap();
    assert_eq!(applied.rules.len(), 2);
    let d = ds::document(&c, f).unwrap();
    assert_eq!((d.summary.doc_type.as_deref(), d.summary.correspondent.as_deref()), (Some("Receipt"), Some("Example Shop")));
}

fn doc(id: i64, state: u64, text: &str) -> FileDoc {
    FileDoc { file_id: id, state, text: text.into(), ..Default::default() }
}

#[test]
fn new_files_get_their_date_and_rules_once_after_their_text_is_read() {
    let c = conn();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let invoice = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    rules::create(&c, &rule(vec![cond("text", "faktura")], vec![act("type", Some(invoice))]), 1).unwrap();
    // A file from before the document fields: never touched.
    let old = file(&c, None, "old.pdf");
    c.execute("UPDATE files SET created_at = 1000 WHERE id = ?1", [old]).unwrap();
    let a = file(&c, None, "a.pdf");
    let b = file(&c, None, "b.pdf");
    let hand = file(&c, None, "hand.pdf");
    ds::apply(&c, hand, &DocChange { date: Some(Some("2025-01-01".into())), ..Default::default() }, 1).unwrap();
    let texts = |id: i64| match id {
        x if x == a => Some(doc(a, DONE, "Faktura\nFakturadatum 2026-11-28\nFörfallodatum 2026-12-28")),
        x if x == b => Some(doc(b, PENDING, "")),
        x if x == hand => Some(doc(hand, DONE, "Faktura 2026-12-01")),
        x if x == old => Some(doc(old, DONE, "Faktura 2020-01-01")),
        _ => None,
    };
    let p = auto::process_ready(&c, &texts, true, today, 10).unwrap();
    assert_eq!(p.files, [a, hand]);
    assert_eq!(p.folders, [0]);
    let d = ds::document(&c, a).unwrap();
    assert_eq!((d.summary.date.as_deref(), d.summary.date_auto, d.summary.doc_type.as_deref()), (Some("2026-11-28"), true, Some("Invoice")));
    let d = ds::document(&c, hand).unwrap();
    assert_eq!((d.summary.date.as_deref(), d.summary.date_auto), (Some("2025-01-01"), false), "a date set by hand stays");
    assert!(ds::document(&c, old).unwrap().summary.is_empty(), "files from before are left alone");
    // Once: changing the type by hand is not undone.
    ds::apply(&c, a, &DocChange { type_id: Some(None), ..Default::default() }, 11).unwrap();
    assert!(auto::process_ready(&c, &texts, true, today, 12).unwrap().files.is_empty());
    assert_eq!(ds::document(&c, a).unwrap().summary.doc_type, None);
    // Without a text reader, waiting files go without text.
    let p = auto::process_ready(&c, &texts, false, today, 13).unwrap();
    assert_eq!(p.files, [b]);
    assert_eq!(ds::document(&c, b).unwrap().summary.date, None);
}

#[test]
fn files_read_out_of_order_are_not_held_back_by_older_waiting_ones() {
    let c = conn();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let invoice = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    rules::create(&c, &rule(vec![cond("text", "faktura")], vec![act("type", Some(invoice))]), 1).unwrap();
    // More files still waiting for their text than one batch, all older
    // than the one the reader (going by priority) has read already.
    for i in 0..60 {
        file(&c, None, &format!("waiting-{i}.pdf"));
    }
    let read = file(&c, None, "read.pdf");
    let texts = |id: i64| Some(if id == read { doc(id, DONE, "Faktura") } else { doc(id, PENDING, "") });
    let p = auto::process_ready(&c, &texts, true, today, 10).unwrap();
    assert_eq!(p.files, [read]);
    assert_eq!(ds::document(&c, read).unwrap().summary.doc_type.as_deref(), Some("Invoice"));
}

#[test]
fn a_file_processed_by_another_pass_meanwhile_is_not_processed_again() {
    let c = conn();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let invoice = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    rules::create(&c, &rule(vec![cond("text", "faktura")], vec![act("type", Some(invoice))]), 1).unwrap();
    let a = file(&c, None, "a.pdf");
    // The reader and a reconcile process at once: the other one finishes
    // the file (and the user changes it) between this pass's look and its write.
    let texts = |id: i64| {
        ds::mark_processed(&c, id, 9).unwrap();
        Some(doc(id, DONE, "Faktura"))
    };
    let p = auto::process_ready(&c, &texts, true, today, 10).unwrap();
    assert!(p.files.is_empty());
    assert_eq!(ds::document(&c, a).unwrap().summary.doc_type, None, "the rules ran once");
}

#[test]
fn skipped_rule_actions_are_in_the_activity_log() {
    let c = conn();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let t = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    let gone = ds::add_named(&c, List::Types, "Old", 1).unwrap();
    let r = rules::create(&c, &DocRuleBody { name: "Bills".into(), ..rule(vec![cond("name", "bill")], vec![act("type", Some(gone)), act("type", Some(t))]) }, 1).unwrap();
    ds::delete_named(&c, List::Types, gone).unwrap();
    let docs = fdb::create_folder(&c, None, "Docs", 1).unwrap().id;
    let f = file(&c, Some(docs), "bill.pdf");
    let ok = file(&c, Some(docs), "letter.pdf");
    auto::process_one(&c, f, "", today, 5).unwrap();
    auto::process_one(&c, ok, "", today, 5).unwrap();
    assert_eq!(ds::document(&c, f).unwrap().summary.doc_type.as_deref(), Some("Invoice"), "the other action is done");
    let page = crate::db::activity_log::list(&c, &crate::db::activity_log::Filter { limit: 10, ..Default::default() }).unwrap();
    assert_eq!(page.entries.len(), 1, "only the file with a skipped action");
    let e = &page.entries[0];
    assert_eq!((e.source.as_str(), e.kind.as_str(), e.outcome.as_str(), e.folder.as_deref()), ("files", "doc_rules", "blocked", Some("Docs/bill.pdf")));
    assert_eq!(e.details["doc_rules"]["file_id"], f);
    assert_eq!(e.details["doc_rules"]["skipped"][0]["rule_id"], r.id);
    assert_eq!(e.details["doc_rules"]["skipped"][0]["action"], "type");
    assert!(e.summary.contains("Bills"), "{}", e.summary);
}

#[test]
fn a_file_done_without_text_gets_its_date_and_text_rules_once_when_its_text_comes() {
    let c = conn();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    crate::db::tags::create_tag(&c, "t-scans", "Scans", "#00ff00").unwrap();
    let invoice = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    let energy = ds::add_named(&c, List::Correspondents, "Example Energy", 1).unwrap();
    let tag = DocRuleAction { kind: "tag".into(), id: None, tag_id: Some("t-scans".into()), value: None };
    // On the name only; on the text only; on either (it held without the text).
    rules::create(&c, &rule(vec![cond("name", "scan")], vec![tag]), 1).unwrap();
    rules::create(&c, &rule(vec![cond("text", "faktura")], vec![act("type", Some(invoice))]), 1).unwrap();
    rules::create(&c, &DocRuleBody { match_all: false, ..rule(vec![cond("name", "scan"), cond("text", "faktura")], vec![act("correspondent", Some(energy))]) }, 1).unwrap();
    let f = file(&c, None, "scan.jpg");
    let other = file(&c, None, "photo.jpg");
    let text = std::cell::RefCell::new(String::new());
    let state = std::cell::Cell::new(NONE);
    let texts = |id: i64| Some(doc(id, if id == f { state.get() } else { NONE }, &if id == f { text.borrow().clone() } else { String::new() }));
    // No text (OCR off): the name rules run, the file waits for its text.
    let p = auto::process_ready(&c, &texts, true, today, 10).unwrap();
    assert_eq!(p.files, [f, other]);
    assert!(ds::is_processed(&c, f).unwrap() && ds::is_awaiting_text(&c, f).unwrap());
    let d = ds::document(&c, f).unwrap();
    assert_eq!((d.summary.doc_type, d.summary.correspondent.as_deref()), (None, Some("Example Energy")));
    // The user clears what a rule set.
    ds::apply(&c, f, &DocChange { correspondent_id: Some(None), ..Default::default() }, 11).unwrap();
    // Still no text: nothing.
    assert!(auto::process_arrived(&c, &texts, None, today, 12).unwrap().files.is_empty());
    // OCR turned on: its text is read.
    *text.borrow_mut() = "FAKTURA\nFakturadatum 2026-11-28".into();
    state.set(DONE);
    let sha = "08".repeat(32);
    assert_eq!(fdb::live_contents(&c).unwrap().iter().find(|l| l.id == f).unwrap().sha, sha, "the test file's content");
    assert!(auto::process_arrived(&c, &texts, Some(&"ff".repeat(32)), today, 13).unwrap().files.is_empty(), "other bytes");
    let p = auto::process_arrived(&c, &texts, Some(&sha), today, 13).unwrap();
    assert_eq!(p.files, [f]);
    let d = ds::document(&c, f).unwrap();
    assert_eq!((d.summary.date.as_deref(), d.summary.doc_type.as_deref()), (Some("2026-11-28"), Some("Invoice")));
    assert_eq!(d.summary.correspondent, None, "a rule that held without the text is not run again");
    assert_eq!(fdb::tags_of(&c, &[f]).unwrap()[&f].len(), 1);
    assert!(!ds::is_awaiting_text(&c, f).unwrap());
    // Once.
    ds::apply(&c, f, &DocChange { type_id: Some(None), ..Default::default() }, 14).unwrap();
    assert!(auto::process_arrived(&c, &texts, None, today, 15).unwrap().files.is_empty());
    assert!(auto::process_ready(&c, &texts, true, today, 15).unwrap().files.is_empty());
    assert_eq!(ds::document(&c, f).unwrap().summary.doc_type, None);
    // A file done with its text never waits.
    let g = file(&c, None, "letter.pdf");
    auto::process_one(&c, g, "Hello", today, 16).unwrap();
    assert!(ds::is_processed(&c, g).unwrap() && !ds::is_awaiting_text(&c, g).unwrap());
}

#[test]
fn rules_see_the_sender_of_the_mail_a_file_came_from() {
    let c = conn();
    c.execute("INSERT INTO folders (name) VALUES ('INBOX')", []).unwrap();
    c.execute(
        "INSERT INTO messages (folder, uid, subject, from_name, from_address, date) VALUES ('INBOX', 7, 'Bill', 'Example Energy', 'billing@energy.example.com', '2026-12-01')",
        [],
    )
    .unwrap();
    let t = ds::add_named(&c, List::Types, "Invoice", 1).unwrap();
    rules::create(&c, &rule(vec![cond("sender", "energy.example.com")], vec![act("type", Some(t))]), 1).unwrap();
    let mut nc = content("ab");
    nc.source = "attachment:INBOX/7/2".into();
    let f = fdb::add_file(&c, None, "bill.pdf", &nc, OnExisting::Rename, None, crate::files::now()).unwrap().0.id;
    auto::process_one(&c, f, "", chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(), 5).unwrap();
    assert_eq!(ds::document(&c, f).unwrap().summary.doc_type.as_deref(), Some("Invoice"));
}

#[test]
fn search_sees_document_fields() {
    let c = conn();
    let f = file(&c, None, "a.pdf");
    let amount = ds::add_field(&c, "Amount", "monetary", &[], "SEK", 1).unwrap();
    ds::apply(
        &c,
        f,
        &DocChange {
            date: Some(Some("2026-11-28".into())),
            correspondent: Some(Some("Example Energy".into())),
            fields: Some(vec![DocFieldChange { field_id: amount, value: Some("1250,50".into()), currency: None }]),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    let docs = super::all_docs(&c).unwrap();
    let d = &docs[&f];
    assert_eq!(d.date, ds::date_epoch("2026-11-28"));
    assert_eq!(d.correspondent.as_deref(), Some("example energy"));
    assert_eq!(d.fields, [("amount".to_string(), "monetary".to_string(), "1250.50".to_string(), Some(1250.5))]);
    // Sorting by date: the document date, else when it last changed (not
    // when it was added).
    let g = file(&c, None, "b.pdf");
    c.execute("UPDATE files SET modified_at = ?2, created_at = 0 WHERE id = ?1", rusqlite::params![g, ds::date_epoch("2026-12-01").unwrap()]).unwrap();
    let h = file(&c, None, "c.pdf");
    c.execute("UPDATE files SET modified_at = ?2, created_at = 2000000000 WHERE id = ?1", rusqlite::params![h, ds::date_epoch("2026-01-01").unwrap()]).unwrap();
    let (rows, _) = fdb::list_children(&c, None, fdb::Sort::Date, false, 0, 10).unwrap();
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [h, f, g]);
}
