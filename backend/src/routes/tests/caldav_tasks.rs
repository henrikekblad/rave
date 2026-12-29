//! Task lists over the CalDAV server (#319) as Thunderbird, DAVx⁵ (with
//! Tasks.org) and Apple Reminders reach them: listed next to the calendars,
//! to-dos put, changed with If-Match, deleted, found by calendar-query and
//! sync-collection after a change in the web app, what Rave does not model
//! kept, a shared board read-only for a viewer, and no task list made as a
//! calendar.

use super::*;

fn vtodo(uid: &str, lines: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Tasks//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20270101T080000Z\r\n{lines}END:VTODO\r\nEND:VCALENDAR\r\n")
}

async fn default_list(e: &Env) -> i64 {
    let (status, v) = e.call(&e.alice, "GET", "/api/tasks/lists", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["lists"].as_array().unwrap().iter().find(|l| l["kind"] == "local").and_then(|l| l["id"].as_i64()).expect("a list of Rave's own")
}

async fn titles(e: &Env, list: i64) -> Vec<(String, String)> {
    let (status, v) = e.call(&e.alice, "GET", &format!("/api/tasks?list_id={list}&status=all"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["tasks"].as_array().unwrap().iter().map(|t| (t["id"].as_str().unwrap().to_string(), t["title"].as_str().unwrap().to_string())).collect()
}

const QUERY_TODO: &str = r#"<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:getetag/><C:calendar-data/></D:prop><C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VTODO"/></C:comp-filter></C:filter></C:calendar-query>"#;

fn sync(token: &str) -> String {
    format!(r#"<D:sync-collection xmlns:D="DAV:"><D:sync-token>{token}</D:sync-token><D:sync-level>1</D:sync-level><D:prop><D:getetag/></D:prop></D:sync-collection>"#)
}

#[tokio::test]
async fn task_lists_are_vtodo_collections_next_to_the_calendars() {
    let e = env().await;
    let a = e.token(&e.alice, ALICE, "calendar:dav").await;
    let list = default_list(&e).await;
    let home = "/dav/calendars/alice@example.com/";
    let coll = format!("{home}tasks~{list}/");

    // Thunderbird and DAVx⁵ list the home: the calendar (events) and the task list (to-dos).
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", home, &[("depth", "1")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    let (ok, _) = hrefs(&body);
    assert!(ok.contains(&coll), "{body}");
    assert!(body.contains(r#"<C:comp name="VTODO"/>"#) && body.contains(r#"<C:comp name="VEVENT"/>"#), "{body}");
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", &coll, &[("depth", "0")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(body.contains("<D:displayname>Tasks</D:displayname>") && body.contains("<D:write/>") && !body.contains("read-free-busy"), "{body}");

    // A to-do from the phone, with what Rave does not model.
    let res = format!("{coll}phone-1.ics");
    let body = vtodo("todo-1@example.com", "SUMMARY:Buy paint\r\nDUE;VALUE=DATE:20270305\r\nPRIORITY:1\r\nX-EXAMPLE-KEEP:yes\r\n");
    let (status, h, _) = e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*"), ("content-type", "text/calendar")], &body).await;
    assert_eq!(status, StatusCode::CREATED);
    let tag = etag(&h).expect("stored as sent: a strong ETag");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*")], &body).await.0, StatusCode::PRECONDITION_FAILED);
    let (status, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!((status, got.as_str(), etag(&h)), (StatusCode::OK, body.as_str(), Some(tag.clone())));
    let tasks = titles(&e, list).await;
    let (id, _) = tasks.iter().find(|(_, t)| t == "Buy paint").cloned().expect("the web app shows it");

    // Found by a VTODO query and Apple Reminders' open tasks; an event query finds nothing here.
    let (status, _, found) = e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], QUERY_TODO).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(hrefs(&found).0.contains(&res) && found.contains("SUMMARY:Buy paint"), "{found}");
    let open = QUERY_TODO.replace(r#"<C:comp-filter name="VTODO"/>"#, r#"<C:comp-filter name="VTODO"><C:prop-filter name="COMPLETED"><C:is-not-defined/></C:prop-filter></C:comp-filter>"#);
    assert!(hrefs(&e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], &open).await.2).0.contains(&res));
    let in_march = QUERY_TODO.replace(r#"<C:comp-filter name="VTODO"/>"#, r#"<C:comp-filter name="VTODO"><C:time-range start="20270301T000000Z" end="20270401T000000Z"/></C:comp-filter>"#);
    assert!(hrefs(&e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], &in_march).await.2).0.contains(&res));
    let in_may = in_march.replace("20270301", "20270501").replace("20270401", "20270601");
    assert!(hrefs(&e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], &in_may).await.2).0.is_empty());
    let events = QUERY_TODO.replace("VTODO", "VEVENT");
    assert!(hrefs(&e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], &events).await.2).0.is_empty());
    let multiget = format!(r#"<C:calendar-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:getetag/><C:calendar-data/></D:prop><D:href>{res}</D:href><D:href>{coll}missing.ics</D:href></C:calendar-multiget>"#);
    let (_, _, got) = e.dav(Some(&a), "REPORT", &coll, &[], &multiget).await;
    assert_eq!(hrefs(&got), (vec![res.clone()], vec![format!("{coll}missing.ics")]), "{got}");

    // Sync, then a change in the web app: the phone gets it, with its own properties kept.
    let (_, _, first) = e.dav(Some(&a), "REPORT", &coll, &[], &sync("")).await;
    assert_eq!(hrefs(&first).0, vec![res.clone()], "{first}");
    let t1 = sync_token(&first);
    let (status, v) = e.call(&e.alice, "PATCH", &format!("/api/tasks/{id}"), Some(json!({ "title": "Buy white paint" }))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (_, _, changed) = e.dav(Some(&a), "REPORT", &coll, &[], &sync(&t1)).await;
    assert_eq!(hrefs(&changed), (vec![res.clone()], vec![]), "{changed}");
    let t2 = sync_token(&changed);
    let (_, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("SUMMARY:Buy white paint") && got.contains("X-EXAMPLE-KEEP:yes") && got.contains("PRIORITY:1"), "{got}");
    let tag2 = etag(&h).unwrap();
    assert_ne!(tag, tag2);

    // Changed on the phone: If-Match must be the current ETag.
    let done = got.replace("SUMMARY:Buy white paint", "SUMMARY:Buy white paint\r\nSTATUS:COMPLETED\r\nCOMPLETED:20270302T100000Z");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &tag)], &done).await.0, StatusCode::PRECONDITION_FAILED);
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &tag2)], &done).await.0, StatusCode::NO_CONTENT);
    let (status, v) = e.call(&e.alice, "GET", &format!("/api/tasks?list_id={list}&status=completed"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(v["tasks"].as_array().unwrap().iter().any(|t| t["id"] == id.as_str()), "done in Rave: {v}");
    let (_, _, open_now) = e.dav(Some(&a), "REPORT", &coll, &[("depth", "1")], &open).await;
    assert!(hrefs(&open_now).0.is_empty(), "no longer open: {open_now}");

    // The UID rule; not a task; an event calendar takes no task.
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{coll}other.ics"), &[], &body).await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("no-uid-conflict") && b.contains("phone-1.ics"), "{status} {b}");
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{coll}e.ics"), &[], &event("e@example.com", "20270301T090000Z", "Event")).await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("supported-calendar-component"), "{status} {b}");
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{coll}x.ics"), &[], "not a calendar").await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("valid-calendar-data"), "{status} {b}");
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{home}tasks~999999/x.ics"), &[], &body).await.0, StatusCode::NOT_FOUND);

    // Deleted with the current ETag only; the next sync says it is gone; the list stays.
    let (_, h, _) = e.dav(Some(&a), "GET", &res, &[], "").await;
    let tag3 = etag(&h).unwrap();
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[("if-match", &tag2)], "").await.0, StatusCode::PRECONDITION_FAILED);
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[("if-match", &tag3)], "").await.0, StatusCode::NO_CONTENT);
    assert!(titles(&e, list).await.iter().all(|(i, _)| *i != id));
    let (_, _, gone) = e.dav(Some(&a), "REPORT", &coll, &[], &sync(&t2)).await;
    assert_eq!(hrefs(&gone), (vec![], vec![res.clone()]), "{gone}");
    assert_eq!(e.dav(Some(&a), "DELETE", &coll, &[], "").await.0, StatusCode::FORBIDDEN);

    // Renamed and recoloured from the client.
    let patch = r##"<D:propertyupdate xmlns:D="DAV:" xmlns:A="http://apple.com/ns/ical/"><D:set><D:prop><D:displayname>Errands</D:displayname><A:calendar-color>#EF4444FF</A:calendar-color></D:prop></D:set></D:propertyupdate>"##;
    let (status, _, b) = e.dav(Some(&a), "PROPPATCH", &coll, &[], patch).await;
    assert!(status == StatusCode::MULTI_STATUS && b.contains("200 OK"), "{b}");
    let (_, v) = e.call(&e.alice, "GET", "/api/tasks/lists", None).await;
    let l = v["lists"].as_array().unwrap().iter().find(|l| l["id"] == list).cloned().unwrap();
    assert_eq!((l["name"].as_str(), l["color"].as_str()), (Some("Errands"), Some("red")));

    // A task list is not made as a calendar (Apple Reminders' new list).
    let mk = r#"<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:set><D:prop><D:displayname>Shopping</D:displayname><C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set></D:prop></D:set></C:mkcalendar>"#;
    let (status, _, b) = e.dav(Some(&a), "MKCALENDAR", &format!("{home}F00D-LIST/"), &[], mk).await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("supported-calendar-component"), "{status} {b}");
}

#[tokio::test]
async fn a_shared_board_is_read_only_for_a_viewer_and_writable_for_a_member() {
    let e = env().await;
    let a = e.token(&e.alice, ALICE, "calendar:dav").await;
    let hash = e.alice.1.clone();
    let board = crate::db::pool::with_user_db(&e.services.db_pool_manager, &hash, |c| {
        crate::tasks::shared::create_list(c, "main", "!board:example.com", "@alice:example.com", "Garden")
    })
    .await
    .unwrap()
    .unwrap();
    let coll = format!("/dav/calendars/alice@example.com/tasks~{board}/");
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", &coll, &[("depth", "0")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(body.contains("<D:displayname>Garden</D:displayname>") && !body.contains("<D:write/>"), "a viewer reads only: {body}");
    let card = vtodo("card@example.com", "SUMMARY:Seed\r\n");
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{coll}seed.ics"), &[], &card).await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("need-privileges"), "{status} {b}");

    // A member: the phone's to-do becomes a card (to the room), changed and deleted there too.
    crate::db::pool::with_user_db(&e.services.db_pool_manager, &hash, move |c| {
        crate::tasks::shared::set_levels(c, board, &crate::tasks::shared::Levels { me: 100, ..Default::default() }, Some(2))
    })
    .await
    .unwrap();
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{coll}seed.ics"), &[], &card).await.0, StatusCode::CREATED);
    let (_, h, got) = e.dav(Some(&a), "GET", &format!("{coll}seed.ics"), &[], "").await;
    assert!(got.contains("SUMMARY:Seed"), "{got}");
    let changed = got.replace("SUMMARY:Seed", "SUMMARY:Seed carrots");
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{coll}seed.ics"), &[("if-match", &etag(&h).unwrap())], &changed).await.0, StatusCode::NO_CONTENT);
    let (_, _, got) = e.dav(Some(&a), "GET", &format!("{coll}seed.ics"), &[], "").await;
    assert!(got.contains("SUMMARY:Seed carrots"), "{got}");
    let (_, v) = e.call(&e.alice, "GET", &format!("/api/tasks?list_id={board}&status=all"), None).await;
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(e.dav(Some(&a), "DELETE", &format!("{coll}seed.ics"), &[], "").await.0, StatusCode::NO_CONTENT);
    assert_eq!(e.dav(Some(&a), "GET", &format!("{coll}seed.ics"), &[], "").await.0, StatusCode::NOT_FOUND);
}
