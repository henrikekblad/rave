//! `/api/chat/state` when this server offers no chat: `mode: null`, so the
//! web app shows neither the Chat tab nor Settings → Chat.

use super::*;

#[tokio::test]
async fn no_chat_set_up_answers_mode_null() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, _user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    let (status, v) = send_json(app, "GET", "/api/chat/state", None, auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["mode"].is_null(), "{v}");
    assert_eq!(v["connected"], false);
}

#[tokio::test]
async fn the_debug_route_is_gone() {
    let data_dir = TempDir::new().unwrap();
    let (app, _folder_id, browser_id, account_id, token, _user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (browser_id.as_str(), account_id.as_str(), token.as_str());
    // Unknown paths fall through to the web app; never the spike's numbers.
    let (_, v) = send_json(app, "GET", "/api/chat/debug", None, auth).await;
    assert!(v.get("running_clients").is_none(), "{v}");
}

#[test]
fn chat_mode_needs_internal_or_external_accounts() {
    use rave_chat::routes::chat::chat_mode;
    assert_eq!(chat_mode(true, false, false), Some("internal"));
    assert_eq!(chat_mode(true, true, true), Some("internal"));
    assert_eq!(chat_mode(false, true, false), Some("external"));
    // Turned off, but an account connected before stays until disconnected.
    assert_eq!(chat_mode(false, false, true), Some("external"));
    assert_eq!(chat_mode(false, false, false), None);
}
