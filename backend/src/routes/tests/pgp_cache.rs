//! An OpenPGP/MIME message opened again: its status comes along each time.
//! The body cache has no place for it, and an encrypted message opened a
//! second time (or after the sync cached it) showed as an empty one, with
//! nothing to decrypt.

use super::*;
use crate::imap::types::{ImapMessageBody, PgpMessageStatus, PgpStatusKind};

const HEADERS: &str = "From: anna@example.com\r\nContent-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\"; boundary=\"b\"";

fn encrypted() -> MockImapClient {
    MockImapClient::new().with_bodies(vec![ImapMessageBody {
        uid: 1,
        text_plain: None,
        text_html: None,
        attachments: vec![],
        raw_headers: HEADERS.into(),
        pgp_status: Some(PgpMessageStatus {
            kind: PgpStatusKind::Encrypted,
            ciphertext: Some("-----BEGIN PGP MESSAGE-----\n...\n-----END PGP MESSAGE-----".into()),
            signature: None,
            micalg: None,
            signed_content: None,
            outside: false,
        }),
    }])
}

async fn open(t: &TagTestApp) -> serde_json::Value {
    let (status, msg) = t.call("GET", &format!("/api/messages/{}/1", t.folder_id), None).await;
    assert_eq!(status, StatusCode::OK, "{msg}");
    msg
}

#[tokio::test]
async fn an_encrypted_message_opened_again_can_still_be_decrypted() {
    let t = TagTestApp::with_mock(encrypted());
    for time in ["first", "second"] {
        let msg = open(&t).await;
        assert_eq!(msg["pgp_status"]["kind"], "encrypted", "{time} time: {msg}");
        assert!(msg["pgp_status"]["ciphertext"].as_str().is_some_and(|c| c.contains("PGP MESSAGE")), "{time} time");
    }
}

#[tokio::test]
async fn an_encrypted_message_the_sync_cached_can_be_decrypted() {
    let t = TagTestApp::with_mock(encrypted());
    // As the sync's deep index caches a body: no status in it.
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    crate::db::messages::cache_message_body(
        &conn,
        "INBOX",
        1,
        crate::db::messages::CacheMessageBodyParams {
            html: None,
            text: None,
            attachments_json: Some("[]"),
            raw_headers: Some(HEADERS),
            email_theme: None,
            inline_key: Some(""),
            inline_parts: &[],
            opened_at: None,
        },
    )
    .unwrap();
    drop(conn);
    assert_eq!(open(&t).await["pgp_status"]["kind"], "encrypted");
}
