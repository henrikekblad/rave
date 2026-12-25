//! An S/MIME message opened: its signature checked from the message as the
//! server has it (`crate::smime`), every time, cached body or not. The
//! messages are `backend/testdata/smime` (a self-signed certificate, so
//! no trusted root); the verdicts themselves are tested in `rave-smime`.

use super::*;
use crate::imap::types::{ImapAttachment, ImapMessageBody};

const DETACHED: &[u8] = include_bytes!("../../../testdata/smime/detached.eml");
const OPAQUE: &[u8] = include_bytes!("../../../testdata/smime/opaque.eml");
const ENCRYPTED: &[u8] = include_bytes!("../../../testdata/smime/encrypted.eml");

fn headers(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    text.split_once("\r\n\r\n").or_else(|| text.split_once("\n\n")).map(|(h, _)| h.to_string()).unwrap()
}

/// The body `fetch_body` gives for `raw` (as uid 1), with these attachments.
fn body(raw: &[u8], text: Option<&str>, attachments: Vec<ImapAttachment>) -> ImapMessageBody {
    ImapMessageBody {
        uid: 1,
        text_plain: text.map(str::to_string),
        text_html: None,
        attachments,
        raw_headers: headers(raw),
        pgp_status: None,
    }
}

fn attachment(name: &str, content_type: &str) -> ImapAttachment {
    ImapAttachment { filename: Some(name.into()), content_type: content_type.into(), size: 3, data: vec![1, 2, 3], content_id: None }
}

fn app(body: ImapMessageBody, raw: Option<&[u8]>) -> TagTestApp {
    let mock = MockImapClient::new().with_bodies(vec![body]);
    // Without the message, another one only: reading it whole fails.
    let mock = mock.with_raw_messages(vec![("INBOX", raw.map_or(99, |_| 1), raw.unwrap_or(b"x").to_vec())]);
    TagTestApp::with_mock(mock)
}

async fn open(t: &TagTestApp) -> serde_json::Value {
    let (status, msg) = t.call("GET", &format!("/api/messages/{}/1", t.folder_id), None).await;
    assert_eq!(status, StatusCode::OK, "{msg}");
    msg
}

#[tokio::test]
async fn a_signed_message_is_checked_each_time_it_is_opened() {
    let t = app(body(DETACHED, Some("Hello Bob, this is signed."), vec![attachment("smime.p7s", "application/pkcs7-signature")]), Some(DETACHED));
    for time in ["first", "second (cached)"] {
        let msg = open(&t).await;
        let s = &msg["smime_status"];
        assert_eq!(s["kind"], "signed", "{time}: {msg}");
        assert_eq!(s["verdict"], "unknown_issuer", "{time}: {s}");
        assert_eq!(s["opaque"], false);
        assert_eq!(s["signer"]["emails"], serde_json::json!(["alice@example.com"]));
        assert!(s["signer"]["subject"].as_str().unwrap().starts_with("CN=Alice Example"));
        assert!(s.get("signer_der").is_none(), "the certificate itself stays on the server");
        // The signature part stays in the list (ids keep their order); the client hides it.
        assert_eq!(msg["attachments"][0]["filename"], "smime.p7s");
    }
    assert_eq!(t.mock.body_fetches.lock().unwrap().len(), 1, "the body is cached as usual");
    assert_eq!(t.mock.raw_fetches.lock().unwrap().len(), 2, "the signature is checked each time");
    // Self-signed: neither kept for encrypting later nor a sign of the sender.
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    let kept: i64 = conn.query_row("SELECT COUNT(*) FROM smime_certs", [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 0);
    let msg = open(&t).await;
    assert!(msg["sender_trust"]["smime_signer"].is_null(), "{}", msg["sender_trust"]);
}

#[tokio::test]
async fn an_opaque_signed_message_is_checked() {
    let t = app(body(OPAQUE, Some("Hello Bob, this is signed."), vec![]), Some(OPAQUE));
    let msg = open(&t).await;
    assert_eq!(msg["smime_status"]["verdict"], "unknown_issuer", "{msg}");
    assert_eq!(msg["smime_status"]["opaque"], true);
}

#[tokio::test]
async fn an_opaque_message_cached_as_its_blob_is_fetched_again() {
    let t = app(body(OPAQUE, Some("Hello Bob, this is signed."), vec![]), Some(OPAQUE));
    // As cached before fetch_body took the content out: the blob as attachment.
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    let blob = r#"[{"id":"0","filename":"smime.p7m","content_type":"application/pkcs7-mime","size":3,"content_id":null,"inline":false}]"#;
    let opaque_headers = headers(OPAQUE);
    crate::db::messages::cache_message_body(
        &conn,
        "INBOX",
        1,
        crate::db::messages::CacheMessageBodyParams {
            html: None,
            text: None,
            attachments_json: Some(blob),
            raw_headers: Some(&opaque_headers),
            email_theme: None,
            inline_key: Some(""),
            inline_parts: &[],
            opened_at: None,
        },
    )
    .unwrap();
    drop(conn);
    let msg = open(&t).await;
    assert_eq!(msg["text"], "Hello Bob, this is signed.");
    assert_eq!(msg["attachments"], serde_json::json!([]));
    assert_eq!(t.mock.body_fetches.lock().unwrap().len(), 1);
    // Cached again with its content: read from the cache from now on.
    open(&t).await;
    assert_eq!(t.mock.body_fetches.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_encrypted_message_says_so_without_reading_it_whole() {
    let t = app(body(ENCRYPTED, None, vec![attachment("smime.p7m", "application/pkcs7-mime")]), Some(ENCRYPTED));
    let msg = open(&t).await;
    assert_eq!(msg["smime_status"]["kind"], "encrypted", "{msg}");
    assert!(msg["smime_status"]["verdict"].is_null());
    assert!(t.mock.raw_fetches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_message_that_cannot_be_read_whole_is_not_checked() {
    let t = app(body(DETACHED, Some("Hello"), vec![]), None);
    let msg = open(&t).await;
    assert_eq!(msg["smime_status"]["verdict"], "not_checked", "{msg}");
    assert_eq!(msg["text"], "Hello", "the message still shows");
}

#[tokio::test]
async fn pgp_and_plain_mail_have_no_smime_status() {
    let pgp = b"From: alice@example.com\r\nContent-Type: multipart/signed; micalg=pgp-sha256;\r\n protocol=\"application/pgp-signature\"; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHi\r\n--b\r\nContent-Type: application/pgp-signature\r\n\r\n-----BEGIN PGP SIGNATURE-----\r\nabc\r\n-----END PGP SIGNATURE-----\r\n--b--\r\n";
    for raw in [&pgp[..], b"From: alice@example.com\r\nSubject: Hi\r\n\r\nHello\r\n"] {
        let t = app(body(raw, Some("Hi"), vec![]), Some(raw));
        let msg = open(&t).await;
        assert!(msg.get("smime_status").is_none(), "{msg}");
        assert!(t.mock.raw_fetches.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_signed_message_synced_with_an_attachment_mark_loses_it_when_opened() {
    // Synced before signature parts stopped counting as attachments.
    let t = app(body(DETACHED, Some("Hello Bob, this is signed."), vec![attachment("smime.p7s", "application/pkcs7-signature")]), Some(DETACHED));
    let mark = |set: Option<i64>| {
        let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
        if let Some(v) = set {
            conn.execute("UPDATE messages SET has_attachments = ?1 WHERE uid = 1", [v]).unwrap();
        }
        conn.query_row("SELECT has_attachments FROM messages WHERE uid = 1", [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(mark(Some(1)), 1);
    let msg = open(&t).await;
    assert_eq!(msg["has_attachments"], false, "{msg}");
    assert_eq!(mark(None), 0);
}

#[tokio::test]
async fn a_signed_message_with_a_real_attachment_keeps_its_mark() {
    let atts = vec![attachment("a.pdf", "application/pdf"), attachment("smime.p7s", "application/pkcs7-signature")];
    let t = app(body(DETACHED, Some("Hello Bob, this is signed."), atts), Some(DETACHED));
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    conn.execute("UPDATE messages SET has_attachments = 1 WHERE uid = 1", []).unwrap();
    let msg = open(&t).await;
    assert_eq!(msg["has_attachments"], true, "{msg}");
}

/// A request with raw bytes (or none), the response whole.
async fn send(t: &TagTestApp, method: &str, uri: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/octet-stream");
    for (name, value) in &t.auth {
        req = req.header(*name, value);
    }
    let response = t.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = response.status();
    (status, response.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// The test messages' certificate (DER, base64).
fn alice_cert_b64() -> String {
    use base64::Engine;
    let none = rave_smime::TrustStore::from_certs(&[]).unwrap();
    let der = rave_smime::verify(DETACHED, "alice@example.com", &none).unwrap().signer_der.unwrap();
    base64::engine::general_purpose::STANDARD.encode(der)
}

const SEALED: &str = r#"{"v":1,"kdf":"PBKDF2-SHA-256","iter":600000,"salt":"c2FsdA==","iv":"aXY=","ct":"Y3Q="}"#;

#[tokio::test]
async fn own_certificates_are_stored_with_their_sealed_key_and_deleted() {
    let t = app(body(DETACHED, Some("Hello"), vec![]), Some(DETACHED));
    let cert = alice_cert_b64();
    let store = |key: &str, chain: Vec<String>| serde_json::json!({ "id": "4f9c2d1e-0000-4000-8000-000000000001", "certificate": cert, "chain": chain, "private_key_enc": key });

    // A key in clear, a broken certificate, no id: refused.
    let (status, _) = t.call("POST", "/api/smime/identities", Some(store("-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----", vec![]))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t.call("POST", "/api/smime/identities", Some(serde_json::json!({ "id": "x", "certificate": "AAAA", "private_key_enc": SEALED }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t.call("POST", "/api/smime/identities", Some(serde_json::json!({ "id": "", "certificate": cert, "private_key_enc": SEALED }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, stored) = t.call("POST", "/api/smime/identities", Some(store(SEALED, vec![cert.clone()]))).await;
    assert_eq!(status, StatusCode::CREATED, "{stored}");
    // The server read the certificate itself.
    assert_eq!(stored["emails"], serde_json::json!(["alice@example.com"]));
    assert!(stored["subject"].as_str().unwrap().starts_with("CN=Alice Example"));
    assert!(stored.get("private_key_enc").is_none());

    let (_, list) = t.call("GET", "/api/smime/identities", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(list[0].get("private_key_enc").is_none(), "the list has no keys");
    let id = list[0]["id"].as_str().unwrap().to_string();
    let (status, rec) = t.call("GET", &format!("/api/smime/identities/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rec["private_key_enc"], SEALED);
    assert_eq!(rec["certificate"], cert);
    assert_eq!(rec["chain"], serde_json::json!([cert]));
    assert_eq!(rec["fingerprint"], stored["fingerprint"]);

    let (status, _) = t.call("DELETE", &format!("/api/smime/identities/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t.call("GET", &format!("/api/smime/identities/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_encrypted_message_gives_its_envelope_when_asked() {
    let t = app(body(ENCRYPTED, None, vec![attachment("smime.p7m", "application/pkcs7-mime")]), Some(ENCRYPTED));
    let (status, der) = send(&t, "GET", &format!("/api/messages/{}/1/smime-envelope", t.folder_id), vec![]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(der[0], 0x30);
    // ContentInfo with the envelopedData type (1.2.840.113549.1.7.3).
    const ENVELOPED: &[u8] = &[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x03];
    assert!(der.windows(ENVELOPED.len()).take(8).any(|w| w == ENVELOPED), "{:02x?}", &der[..16]);
    assert_eq!(t.mock.raw_fetches.lock().unwrap().len(), 1);
    // A signed message has none.
    let t = app(body(DETACHED, Some("Hello"), vec![]), Some(DETACHED));
    let (status, _) = send(&t, "GET", &format!("/api/messages/{}/1/smime-envelope", t.folder_id), vec![]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_decrypted_message_has_its_signature_checked_against_the_cached_from() {
    let t = app(body(ENCRYPTED, None, vec![]), Some(ENCRYPTED));
    let uri = format!("/api/messages/{}/1/smime-inner", t.folder_id);
    // Signed inside (as Outlook signs, then encrypts): checked.
    let (status, out) = send(&t, "POST", &uri, DETACHED.to_vec()).await;
    assert_eq!(status, StatusCode::OK);
    let out: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(out["status"]["kind"], "signed", "{out}");
    assert_eq!(out["status"]["verdict"], "unknown_issuer");
    assert!(out["content"].is_null());
    // Opaque inside: its content comes back to show.
    let (_, out) = send(&t, "POST", &uri, OPAQUE.to_vec()).await;
    let out: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(out["status"]["opaque"], true);
    use base64::Engine;
    let content = base64::engine::general_purpose::STANDARD.decode(out["content"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8_lossy(&content).contains("Hello Bob, this is signed."));
    // Not signed: nothing.
    let (_, out) = send(&t, "POST", &uri, b"Content-Type: text/plain\r\n\r\nHi\r\n".to_vec()).await;
    let out: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(out["status"].is_null(), "{out}");
    // Another message than the cached one: not found.
    let (status, _) = send(&t, "POST", &format!("/api/messages/{}/77/smime-inner", t.folder_id), DETACHED.to_vec()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
