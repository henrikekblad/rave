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
