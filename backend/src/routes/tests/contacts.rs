//! `/api/contacts` through the router: the contact form's save and another
//! contact with the same address.

use super::*;
use serde_json::json;

#[tokio::test]
async fn the_form_replaces_only_raves_own_contact_with_the_address() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    conn.execute("INSERT INTO cal_sources (kind, name, url_enc, contacts) VALUES ('caldav', 'Server', x'00', 1)", []).unwrap();
    let source = conn.last_insert_rowid();
    conn.execute("INSERT INTO card_books (source_id, remote_id, name, can_write) VALUES (?1, 'shared', 'Shared', 0)", [source]).unwrap();
    let book = conn.last_insert_rowid();
    let contact = |id: &str, email: &str, book_id: Option<i64>| crate::db::contacts::Contact {
        id: id.into(),
        email: email.into(),
        name: id.into(),
        book_id,
        ..Default::default()
    };
    crate::db::contacts::upsert_contact(&conn, &contact("own", "own@example.com", None)).unwrap();
    crate::db::contacts::upsert_contact(&conn, &contact("ro", "ro@example.com", Some(book))).unwrap();

    // A book's contact never gives way to the form.
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(json!({ "email": "ro@example.com", "name": "New" }).to_string()), auth).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"]["code"], "CONTACT_ADDRESS_TAKEN");
    assert_eq!(crate::db::contacts::get_contact(&conn, "ro").unwrap().unwrap().book_id, Some(book), "kept");
    // Rave's own does, as before (the user typed the address).
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(json!({ "email": "own@example.com", "name": "New" }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(crate::db::contacts::get_contact(&conn, "own").unwrap().is_none());
    assert_eq!(crate::db::contacts::get_contact_by_email(&conn, "own@example.com").unwrap().unwrap().name, "New");
    // Saving a contact with its own address is no clash.
    let id = v["id"].as_str().unwrap().to_string();
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(json!({ "id": id, "email": "own@example.com", "name": "Newer" }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    // New addresses: none with a line break, the ones after the first plausible.
    for body in [
        json!({ "email": "x@example.com\r\nX-EVIL:1", "name": "X" }),
        json!({ "email": "x@example.com", "name": "X", "emails": ["y@example.com\nX-EVIL:1"] }),
        json!({ "email": "x@example.com", "name": "X", "emails": ["not an address"] }),
    ] {
        let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {v}");
    }
    assert!(crate::db::contacts::get_contact_by_email(&conn, "x@example.com").unwrap().is_none());
}

#[tokio::test]
async fn a_read_only_books_contact_can_be_starred_but_not_changed() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    conn.execute("INSERT INTO cal_sources (kind, name, url_enc, contacts) VALUES ('caldav', 'Server', x'00', 1)", []).unwrap();
    let source = conn.last_insert_rowid();
    conn.execute("INSERT INTO card_books (source_id, remote_id, name, can_write) VALUES (?1, 'shared', 'Shared', 0)", [source]).unwrap();
    let book = conn.last_insert_rowid();
    let ro = crate::db::contacts::Contact { id: "ro".into(), email: "ro@example.com".into(), name: "Ro Shared".into(), book_id: Some(book), ..Default::default() };
    crate::db::contacts::upsert_contact(&conn, &ro).unwrap();
    // The card's star: the whole contact as it is, starred.
    let mut body = serde_json::to_value(&ro).unwrap();
    body["is_favorite"] = json!(true);
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(crate::db::contacts::get_contact(&conn, "ro").unwrap().unwrap().is_favorite);
    body["is_favorite"] = json!(false);
    let (status, _) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!crate::db::contacts::get_contact(&conn, "ro").unwrap().unwrap().is_favorite);
    // Another field: refused, the star as it was.
    body["is_favorite"] = json!(true);
    body["name"] = json!("Changed");
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
    assert_ne!(status, StatusCode::OK, "{v}");
    let after = crate::db::contacts::get_contact(&conn, "ro").unwrap().unwrap();
    assert_eq!((after.name.as_str(), after.is_favorite), ("Ro Shared", false));
}

#[tokio::test]
async fn an_edit_without_the_star_keeps_it_and_the_star_route_changes_only_the_star() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    conn.execute("INSERT INTO cal_sources (kind, name, url_enc, contacts) VALUES ('caldav', 'Server', x'00', 1)", []).unwrap();
    let source = conn.last_insert_rowid();
    conn.execute("INSERT INTO card_books (source_id, remote_id, name, can_write) VALUES (?1, 'shared', 'Shared', 0)", [source]).unwrap();
    let book = conn.last_insert_rowid();
    let own = crate::db::contacts::Contact { id: "own".into(), email: "anna@example.com".into(), name: "Anna".into(), is_favorite: true, ..Default::default() };
    crate::db::contacts::upsert_contact(&conn, &own).unwrap();
    // The edit form sends no star: the contact stays starred.
    let body = json!({ "id": "own", "email": "anna@example.com", "name": "Anna Andersson" });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let after = crate::db::contacts::get_contact(&conn, "own").unwrap().unwrap();
    assert_eq!((after.name.as_str(), after.is_favorite), ("Anna Andersson", true));
    // The star route: only the star, on a read-only book's contact too.
    let ro = crate::db::contacts::Contact { id: "ro".into(), email: "ro@example.com".into(), name: "Ro Shared".into(), book_id: Some(book), ..Default::default() };
    crate::db::contacts::upsert_contact(&conn, &ro).unwrap();
    let (status, v) = send_json(app.clone(), "PUT", "/api/contacts/ro/favorite", Some(json!({ "is_favorite": true }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let after = crate::db::contacts::get_contact(&conn, "ro").unwrap().unwrap();
    assert_eq!((after.name.as_str(), after.is_favorite), ("Ro Shared", true));
    let (status, _) = send_json(app.clone(), "PUT", "/api/contacts/nobody/favorite", Some(json!({ "is_favorite": true }).to_string()), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn duplicates_are_listed_merged_dismissed_and_undone_through_the_api() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    let contact = |id: &str, name: &str, email: &str, more: &[&str]| crate::db::contacts::Contact {
        id: id.into(),
        email: email.into(),
        name: name.into(),
        emails: more.iter().map(|e| crate::db::contacts::Entry::from(*e)).collect(),
        source: "manual".into(),
        ..Default::default()
    };
    for c in [
        contact("a", "Anna Berg", "anna@example.com", &[]),
        contact("b", "Berg, Anna", "", &["anna@example.com"]),
        contact("x", "Bo Ek", "bo@example.com", &[]),
        contact("y", "Bo Ek", "", &["bo@example.com"]),
    ] {
        crate::db::contacts::upsert_contact(&conn, &c).unwrap();
    }

    let (status, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates?count=1", None, auth).await;
    assert_eq!((status, v["likely"].as_u64(), v["possible"].as_u64()), (StatusCode::OK, Some(2), Some(0)), "{v}");
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    let groups = v["groups"].as_array().unwrap().clone();
    let anna = groups.iter().find(|g| g["members"][0]["name"].as_str().unwrap().contains("Anna")).unwrap().clone();
    assert_eq!((anna["likely"].as_bool(), anna["mergeable"].as_bool()), (Some(true), Some(true)));
    assert_eq!(anna["reasons"], json!(["same_email", "same_name"]));

    // A stale preview is refused.
    let body = json!({ "members": ["a", "b"], "survivor": "a", "token": "stale" });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/merge", Some(body.to_string()), auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_STALE")), "{v}");
    let body = json!({ "members": ["a", "b"], "survivor": "a", "token": anna["token"], "fields": anna["defaults"] });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/merge", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let merge_id = v["id"].as_i64().unwrap();
    assert!(crate::db::contacts::get_contact(&conn, "b").unwrap().is_none());

    // Bo: not duplicates, then undone.
    let (status, _) = send_json(app.clone(), "POST", "/api/contacts/duplicates/dismiss", Some(json!({ "members": ["x", "y"] }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    assert_eq!((v["groups"].as_array().unwrap().len(), v["dismissed"].as_array().unwrap().len()), (0, 1), "{v}");
    let (status, _) = send_json(app.clone(), "DELETE", "/api/contacts/duplicates/dismiss", Some(json!({ "members": ["x", "y"] }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    // Merge all likely: Bo, logged on its own.
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    let bo = v["groups"][0].clone();
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/merge/all", Some(json!({ "groups": [{ "members": bo["members"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect::<Vec<_>>(), "token": bo["token"] }] }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["results"][0]["id"].is_i64(), "{v}");

    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/merges", None, auth).await;
    assert_eq!(v["merges"].as_array().unwrap().len(), 2, "{v}");
    let (status, v) = send_json(app.clone(), "POST", &format!("/api/contacts/merges/{merge_id}/undo"), None, auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(crate::db::contacts::get_contact(&conn, "b").unwrap().is_some());
    let (status, v) = send_json(app.clone(), "POST", &format!("/api/contacts/merges/{merge_id}/undo"), Some(json!({ "mode": "restore" }).to_string()), auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_GONE")), "{v}");

    // The default country code.
    let (status, v) = send_json(app.clone(), "PUT", "/api/contacts/settings", Some(json!({ "phone_country": "+46" }).to_string()), auth).await;
    assert_eq!((status, v["phone_country"]["chosen"].as_str()), (StatusCode::OK, Some("46")), "{v}");
    let (status, _) = send_json(app.clone(), "PUT", "/api/contacts/settings", Some(json!({ "phone_country": "0461" }).to_string()), auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Possible groups the user selected: merged with the suggested values,
    // also where they disagree (Merge all likely leaves those).
    let mut p = contact("p", "Pia Holm", "pia@example.com", &[]);
    p.company = "Example AB".into();
    let mut q = contact("q", "Pia Holm", "pia@example.org", &[]);
    q.company = "Other AB".into();
    for c in [p, q] {
        crate::db::contacts::upsert_contact(&conn, &c).unwrap();
    }
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    let pia = v["groups"].as_array().unwrap().iter().find(|g| g["members"][0]["name"] == "Pia Holm").unwrap().clone();
    assert_eq!((pia["likely"].as_bool(), pia["conflicts"].clone()), (Some(false), json!(["company"])), "{pia}");
    let ids: Vec<_> = pia["members"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect();
    let run = |chosen: bool| json!({ "groups": [{ "members": ids, "token": pia["token"] }], "chosen": chosen }).to_string();
    let (_, v) = send_json(app.clone(), "POST", "/api/contacts/merge/all", Some(run(false)), auth).await;
    assert_eq!(v["results"][0]["error"], "CONTACT_MERGE_CONFLICT", "{v}");
    let (_, v) = send_json(app.clone(), "POST", "/api/contacts/merge/all", Some(run(true)), auth).await;
    assert!(v["results"][0]["id"].is_i64(), "{v}");
    // A token the user did not see is refused.
    let body = json!({ "groups": [{ "members": ["a", "x"], "token": "made-up" }], "chosen": true }).to_string();
    let (_, v) = send_json(app.clone(), "POST", "/api/contacts/merge/all", Some(body), auth).await;
    assert_eq!(v["results"][0]["error"], "CONTACT_MERGE_STALE", "{v}");
}

#[tokio::test]
async fn what_a_card_keeps_in_rave_only_is_never_written_to_it_and_can_be_taken_out() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    conn.execute("INSERT INTO card_books (source_id, remote_id, name, can_write) VALUES (1, 'https://dav.example.com/book/', 'Book', 1)", []).unwrap();
    let book = conn.last_insert_rowid();
    let raw = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:c1\r\nFN:Kim Lind\r\nEMAIL:kim@example.com\r\nEND:VCARD\r\n";
    conn.execute("INSERT INTO card_objects (book_id, href, url_path, raw) VALUES (?1, 'c1', '/book/c1.vcf', ?2)", rusqlite::params![book, raw]).unwrap();
    crate::contacts::address_books::apply_card(&conn, book, "c1", crate::contacts::vcard::parse(raw).as_ref()).unwrap();
    let kim = crate::contacts::address_books::contact_of_card(&conn, book, "c1").unwrap().unwrap();
    let extra = crate::db::contacts::LocalExtra {
        emails: vec!["kim@work.example.org".into(), "kim@example.net".into()],
        phones: vec!["+46 70 000 00 09".into()],
        addresses: vec![],
    };
    crate::contacts::address_books::set_local_extra(&conn, &kim.id, Some(&extra)).unwrap();
    let (_, v) = send_json(app.clone(), "GET", &format!("/api/contacts/{}", kim.id), None, auth).await;
    assert_eq!(v["emails"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["local_extra"]["emails"].as_array().unwrap().len(), 2, "{v}");

    // Taking one out of the form changes nothing on the card (no server is asked).
    let mut body = v.clone();
    body["emails"] = json!([{ "value": "kim@work.example.org" }]);
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let after = crate::db::contacts::get_contact(&conn, &kim.id).unwrap().unwrap();
    assert_eq!(after.emails.iter().map(|e| e.value.as_str()).collect::<Vec<_>>(), ["kim@work.example.org"]);
    assert_eq!(after.local_extra.unwrap().emails.len(), 1);
    let stored: String = conn.query_row("SELECT raw FROM card_objects WHERE book_id = ?1", [book], |r| r.get(0)).unwrap();
    assert_eq!(stored, raw);
}

#[tokio::test]
async fn chat_links_are_suggested_made_dismissed_and_undone_through_the_api() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    for (id, name) in [("anna", "Anna Berg"), ("sara", "Sara Holm")] {
        let c = crate::db::contacts::Contact { id: id.into(), name: name.into(), source: "manual".into(), ..Default::default() };
        crate::db::contacts::upsert_contact(&conn, &c).unwrap();
    }
    // No chat account here (and no chat at all without the matrix feature):
    // nothing to suggest, the rest works.
    let (status, v) = send_json(app.clone(), "GET", "/api/contacts/chat-suggestions", None, auth).await;
    assert_eq!((status, v["available"].as_bool()), (StatusCode::OK, Some(false)), "{v}");
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates?count=1", None, auth).await;
    assert_eq!(v["chat"].as_u64(), Some(0), "{v}");

    let (wa, slack) = ("@whatsapp_46700000001:chat.example.com", "@slack_t1-u1:chat.example.com");
    let body = json!({ "links": [
        { "user_id": wa, "contact_id": "anna", "name": "Mamma" },
        { "user_id": slack, "contact_id": "sara", "name": "Sara Holm" },
        { "user_id": "@x:example.org", "contact_id": "nobody" },
    ] });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/chat-suggestions/link", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["batch"].is_string(), "{v}");
    let first = v["results"][0]["id"].as_i64().unwrap();
    assert!(v["results"][1]["id"].is_i64());
    assert_eq!(v["results"][2]["error"], "NOT_FOUND");
    // Linked already.
    let body = json!({ "links": [{ "user_id": wa, "contact_id": "sara" }] });
    let (_, v) = send_json(app.clone(), "POST", "/api/contacts/chat-suggestions/link", Some(body.to_string()), auth).await;
    assert_eq!(v["results"][0]["error"], "CHAT_LINK_LINKED", "{v}");
    let bad = json!({ "links": [{ "user_id": "not an id", "contact_id": "anna" }] });
    let (status, _) = send_json(app.clone(), "POST", "/api/contacts/chat-suggestions/link", Some(bad.to_string()), auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/chat-suggestions", None, auth).await;
    assert_eq!(v["links"].as_array().unwrap().len(), 2, "{v}");

    // Undo one: the other stays.
    let (status, v) = send_json(app.clone(), "POST", &format!("/api/contacts/chat-links/{first}/undo"), None, auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let linked: Vec<String> = crate::db::chat_links::list(&conn).unwrap().into_iter().map(|l| l.user_id).collect();
    assert_eq!(linked, [slack]);
    let (status, v) = send_json(app.clone(), "POST", &format!("/api/contacts/chat-links/{first}/undo"), None, auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_GONE")), "{v}");

    // Not the same, then undone.
    let pair = json!({ "user_id": wa, "contact_id": "anna", "name": "Mamma" });
    let (status, _) = send_json(app.clone(), "POST", "/api/contacts/chat-suggestions/dismiss", Some(pair.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/chat-suggestions", None, auth).await;
    assert_eq!(v["dismissed"][0]["name"], "Mamma", "{v}");
    let (status, _) = send_json(app.clone(), "DELETE", "/api/contacts/chat-suggestions/dismiss", Some(pair.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/chat-suggestions", None, auth).await;
    assert!(v["dismissed"].as_array().unwrap().is_empty(), "{v}");

    // Any two contacts, suggested or not, previewed for a merge (Sara dragged onto Anna).
    let (status, v) = send_json(app.clone(), "GET", "/api/contacts/merge/preview?survivor=anna&other=sara", None, auth).await;
    assert_eq!((status, v["members"][0]["id"].as_str(), v["mergeable"].as_bool()), (StatusCode::OK, Some("anna"), Some(true)), "{v}");
    let body = json!({ "members": ["anna", "sara"], "survivor": "anna", "token": v["token"], "fields": v["defaults"] });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/merge", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, _) = send_json(app.clone(), "GET", "/api/contacts/merge/preview?survivor=anna&other=sara", None, auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn contacts_of_two_books_are_linked_listed_once_unlinked_and_undone_through_the_api() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    conn.execute("INSERT INTO card_books (google_id, remote_id, name, can_write) VALUES (1, 'g', 'Google', 1)", []).unwrap();
    let google = conn.last_insert_rowid();
    conn.execute("INSERT INTO card_books (source_id, remote_id, name, can_write) VALUES (1, 'c', 'Shared', 0)", []).unwrap();
    let shared = conn.last_insert_rowid();
    let card = |book: i64, href: &str, name: &str, email: &str| {
        let raw = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{href}\r\nFN:{name}\r\nEMAIL:{email}\r\nTEL:+46 70 000 00 02\r\nEND:VCARD\r\n");
        conn.execute("INSERT INTO card_objects (book_id, href, url_path, raw) VALUES (?1, ?2, ?2, ?3)", rusqlite::params![book, href, raw]).unwrap();
        crate::contacts::address_books::apply_card(&conn, book, href, crate::contacts::vcard::parse(&raw).as_ref()).unwrap();
        crate::contacts::address_books::contact_of_card(&conn, book, href).unwrap().unwrap()
    };
    let g = card(google, "people/c1", "Bertil Ek", "bertil@example.com");
    let s = card(shared, "b.vcf", "Bertil Ek", "bertil@example.org");
    let stored = |book: i64| -> String { conn.query_row("SELECT raw FROM card_objects WHERE book_id = ?1", [book], |r| r.get(0)).unwrap() };
    let before = (stored(google), stored(shared));

    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    let group = v["groups"][0].clone();
    assert_eq!((group["linkable"].as_bool(), group["mergeable"].as_bool()), (Some(true), Some(false)), "{v}");
    let members: Vec<_> = group["members"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect();
    // Merging them is still refused; linking is not.
    let body = json!({ "members": members, "survivor": g.id, "token": group["token"] });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/merge", Some(body.to_string()), auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_NOT_OWN")), "{v}");
    let body = json!({ "members": members, "primary": s.id, "token": "stale" });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/link", Some(body.to_string()), auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_STALE")), "{v}");
    let body = json!({ "members": members, "primary": s.id, "token": group["token"] });
    let (status, v) = send_json(app.clone(), "POST", "/api/contacts/link", Some(body.to_string()), auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (link_id, person) = (v["id"].as_i64().unwrap(), v["person"].as_str().unwrap().to_string());
    assert_eq!(v["primary"]["id"].as_str(), Some(s.id.as_str()));
    assert_eq!((stored(google), stored(shared)), before, "nothing written to either book");

    // Both listed, each with the person; the read-only one shown.
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts?limit=50", None, auth).await;
    let of = |id: &str| v["contacts"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["person"].clone();
    assert_eq!(of(&s.id), json!({ "id": person, "primary": true }), "{v}");
    assert_eq!(of(&g.id), json!({ "id": person, "primary": false }));
    let (_, v) = send_json(app.clone(), "GET", &format!("/api/contacts/{}", g.id), None, auth).await;
    assert_eq!(v["person"]["primary"], false, "{v}");
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates?count=1", None, auth).await;
    assert_eq!(v["likely"].as_u64(), Some(0), "{v}");

    // Shown as the other one, then unlinked.
    let (status, _) = send_json(app.clone(), "PUT", &format!("/api/contacts/people/{person}/primary"), Some(json!({ "member": g.id }).to_string()), auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", &format!("/api/contacts/{}", g.id), None, auth).await;
    assert_eq!(v["person"]["primary"], true, "{v}");
    let (status, _) = send_json(app.clone(), "PUT", &format!("/api/contacts/people/{person}/primary"), Some(json!({ "member": "nobody" }).to_string()), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send_json(app.clone(), "DELETE", &format!("/api/contacts/people/{person}"), None, auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", &format!("/api/contacts/{}", g.id), None, auth).await;
    assert!(v.get("person").is_none(), "{v}");
    let (status, v) = send_json(app.clone(), "POST", &format!("/api/contacts/merges/{link_id}/undo"), None, auth).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("CONTACT_MERGE_GONE")), "{v}");

    // Merge selected links them again, logged as a link with its own undo.
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/duplicates", None, auth).await;
    let group = v["groups"][0].clone();
    let body = json!({ "groups": [{ "members": members, "token": group["token"] }], "chosen": true });
    let (_, v) = send_json(app.clone(), "POST", "/api/contacts/merge/all", Some(body.to_string()), auth).await;
    assert_eq!(v["results"][0]["linked"], true, "{v}");
    let id = v["results"][0]["id"].as_i64().unwrap();
    let (_, v) = send_json(app.clone(), "GET", "/api/contacts/merges", None, auth).await;
    assert_eq!((v["merges"][0]["kind"].as_str(), v["merges"][0]["can_undo"].as_bool()), (Some("link"), Some(true)), "{v}");
    let (status, _) = send_json(app.clone(), "POST", &format!("/api/contacts/merges/{id}/undo"), None, auth).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = send_json(app.clone(), "GET", &format!("/api/contacts/{}", g.id), None, auth).await;
    assert!(v.get("person").is_none(), "{v}");
    assert_eq!((stored(google), stored(shared)), before);
}
