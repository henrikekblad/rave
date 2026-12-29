//! Settings → Reading → Remote images through the router: the setting and
//! its allow list, and what an opened message says about its images.

use super::*;
use serde_json::json;

const HTML: &str = r#"<p>Hi</p><img src="https://img.example/logo.png" width="200" height="80"><img src="https://u1.list-manage.com/track/open.php?u=1">"#;

/// INBOX uid 1 (from a@b.com) with a remote image and a tracker, its body cached.
fn app() -> TagTestApp {
    let t = TagTestApp::new();
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    crate::db::messages::cache_message_body(
        &conn,
        "INBOX",
        1,
        crate::db::messages::CacheMessageBodyParams {
            html: Some(HTML),
            text: Some("Hi"),
            attachments_json: Some("[]"),
            raw_headers: Some("From: a@b.com\r\n"),
            email_theme: None,
            inline_key: Some(""),
            inline_parts: &[],
            opened_at: None,
        },
    )
    .unwrap();
    t
}

fn with_proxy(t: &TagTestApp) {
    crate::image_proxy::install_for_this_thread(Arc::new(
        crate::image_proxy::ImageProxy::new(t.data_dir.path().to_str().unwrap(), 14).unwrap(),
    ));
}

async fn open(t: &TagTestApp) -> serde_json::Value {
    let (status, msg) = t
        .call("GET", &format!("/api/messages/{}/1", t.folder_id), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{msg}");
    msg
}

#[tokio::test]
async fn without_the_proxy_images_wait_for_show_images() {
    let t = app();
    let (status, s) = t.call("GET", "/api/settings/remote-images", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        s,
        json!({ "mode": "never", "proxy_available": false, "senders": [] })
    );
    let msg = open(&t).await;
    assert_eq!(msg["remote_images"], "ask");
    assert!(msg.get("blocked_trackers").is_none(), "nothing is removed without the proxy: {msg}");
    assert!(msg["html"].as_str().unwrap().contains("list-manage.com"));

    // "proxy" chosen (say while the server had it): still blocked.
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "mode": "proxy" })),
    )
    .await;
    assert_eq!(open(&t).await["remote_images"], "ask");

    // An allowed sender loads, straight from the sender: the user's choice.
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "mode": "known", "senders": ["a@b.com"] })),
    )
    .await;
    assert_eq!(open(&t).await["remote_images"], "load");
}

#[tokio::test]
async fn with_the_proxy_each_mode_decides_and_show_images_still_uses_it() {
    let t = app();
    with_proxy(&t);
    let (_, s) = t.call("GET", "/api/settings/remote-images", None).await;
    assert_eq!(
        (s["mode"].as_str(), s["proxy_available"].as_bool()),
        (Some("proxy"), Some(true))
    );
    let msg = open(&t).await;
    assert_eq!(msg["remote_images"], "load", "today's behaviour by default");
    assert!(msg["html"].as_str().unwrap().contains("/api/img/"));
    let image = msg["blocked_trackers"][0]["image"].as_str().unwrap();
    assert!(image.starts_with(&format!("/api/img/{}/", t.user_hash)), "{image}");
    assert_eq!(
        msg["blocked_trackers"],
        json!([{
            "url": "https://u1.list-manage.com/track/open.php?u=1",
            "host": "u1.list-manage.com",
            "service": "Mailchimp",
            "kind": "address",
            "image": image,
            "shown": false,
            "width": null,
            "height": null,
        }])
    );
    assert!(!msg["html"].as_str().unwrap().contains(image), "only shown when asked for");

    // Only contacts and allowed senders: a@b.com is neither.
    let (status, s) = t
        .call(
            "PUT",
            "/api/settings/remote-images",
            Some(json!({ "mode": "known" })),
        )
        .await;
    assert_eq!(
        (status, s["mode"].as_str()),
        (StatusCode::OK, Some("known"))
    );
    let msg = open(&t).await;
    assert_eq!(msg["remote_images"], "ask");
    // The images still point at the proxy, so "Show images" loads them through it.
    let html = msg["html"].as_str().unwrap();
    assert!(
        html.contains("/api/img/") && !html.contains("https://img.example"),
        "{html}"
    );

    // "Always show images from this sender".
    let (status, s) = t
        .call(
            "POST",
            "/api/settings/remote-images/senders",
            Some(json!({ "entry": "A@B.com" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["senders"], json!(["a@b.com"]));
    assert_eq!(open(&t).await["remote_images"], "load");

    // A whole domain does it too.
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "senders": ["@b.com"] })),
    )
    .await;
    assert_eq!(open(&t).await["remote_images"], "load");

    // A contact does it too.
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "senders": [] })),
    )
    .await;
    assert_eq!(open(&t).await["remote_images"], "ask");
    test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash)
        .execute(
            "INSERT INTO contacts (id, email, name) VALUES ('c1', 'a@b.com', 'A')",
            [],
        )
        .unwrap();
    assert_eq!(open(&t).await["remote_images"], "load");

    // Never: even a contact waits.
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "mode": "never" })),
    )
    .await;
    assert_eq!(open(&t).await["remote_images"], "ask");
}

#[tokio::test]
async fn addresses_and_domains_are_checked() {
    let t = app();
    t.call(
        "PUT",
        "/api/settings/remote-images",
        Some(json!({ "senders": ["a@b.com"] })),
    )
    .await;
    for bad in [
        json!({ "senders": ["a@b.com", "not an address"] }),
        json!({ "mode": "sometimes" }),
    ] {
        let (status, err) = t
            .call("PUT", "/api/settings/remote-images", Some(bad.clone()))
            .await;
        assert!(status.is_client_error(), "{bad}: {status} {err}");
    }
    let (status, err) = t
        .call(
            "POST",
            "/api/settings/remote-images/senders",
            Some(json!({ "entry": "@localhost" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "INVALID_SETTING", "{err}");
    let (_, s) = t.call("GET", "/api/settings/remote-images", None).await;
    assert_eq!(s["senders"], json!(["a@b.com"]), "nothing stored");
    assert_eq!(
        s["mode"], "never",
        "the bad request did not change the choice"
    );
}

#[tokio::test]
async fn junk_and_deleted_mail_never_loads_images_by_itself() {
    let t = app();
    with_proxy(&t);
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    for folder in ["Junk", "Trash"] {
        conn.execute("INSERT OR IGNORE INTO folders (name) VALUES (?1)", [folder]).unwrap();
        crate::db::messages::upsert_message(&conn, folder, 9, crate::db::messages::UpsertMessageParams { message_id: None, in_reply_to: None, references_header: None, subject: "Hi", from_address: "a@b.com", from_name: "A", to_json: "[]", cc_json: "[]", date: "2024-01-01", date_epoch: 9, flags_csv: "\\Seen", size: 0, has_attachments: false, snippet: "", reaction: None }).unwrap();
        crate::db::messages::cache_message_body(&conn, folder, 9, crate::db::messages::CacheMessageBodyParams { html: Some(HTML), text: Some("Hi"), attachments_json: Some("[]"), raw_headers: Some("From: a@b.com\r\n"), email_theme: None, inline_key: Some(""), inline_parts: &[], opened_at: None }).unwrap();
    }
    drop(conn);
    // Allowed by every rule: the proxy mode and the sender on the list.
    t.call("PUT", "/api/settings/remote-images", Some(json!({ "mode": "proxy", "senders": ["a@b.com"] }))).await;
    assert_eq!(open(&t).await["remote_images"], "load");
    let cipher = crate::folder_cipher::FolderCipher::from_session_token(&t.token);
    for folder in ["Junk", "Trash"] {
        let (status, msg) = t.call("GET", &format!("/api/messages/{}/9", cipher.encrypt(folder)), None).await;
        assert_eq!(status, StatusCode::OK, "{folder}: {msg}");
        assert_eq!(msg["remote_images"], "ask", "{folder}");
    }
}
