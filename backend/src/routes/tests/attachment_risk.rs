//! A message opened: why each attachment may be dangerous
//! (`messages::attachment_risk`), worked out from the data when the body is
//! fetched and kept with it, from the name for a list cached before; and the
//! link hosts the reading pane shows with care (`messages::link_hosts`).

use super::*;
use crate::imap::types::{ImapAttachment, ImapMessageBody};

fn attachment(name: &str, content_type: &str, data: Vec<u8>) -> ImapAttachment {
    ImapAttachment { filename: Some(name.into()), content_type: content_type.into(), size: data.len(), data, content_id: None }
}

/// A minimal Windows program: "MZ", and "PE\0\0" where it points.
fn program() -> Vec<u8> {
    let mut d = vec![0u8; 0x80];
    d[..2].copy_from_slice(b"MZ");
    d[0x3C] = 0x40;
    d[0x40..0x44].copy_from_slice(b"PE\0\0");
    d
}

fn zip_with(name: &str) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
    w.write_all(b"hello").unwrap();
    w.finish().unwrap().into_inner()
}

/// The kinds of each attachment's risks, in order.
fn kinds(msg: &serde_json::Value) -> Vec<Vec<String>> {
    msg["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["risk"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap().to_string()).collect())
        .collect()
}

#[tokio::test]
async fn attachments_carry_their_risks_fetched_and_cached() {
    let body = ImapMessageBody {
        uid: 1,
        text_plain: Some("Your invoice is attached.".into()),
        text_html: Some(r#"<p>Pay at <a href="https://pаypal.com/pay">paypal.com</a> or <a href="https://example.com/">example.com</a></p>"#.into()),
        attachments: vec![
            attachment("notes.txt", "text/plain", b"Hello Bob".to_vec()),
            attachment("invoice\u{202E}fdp.exe", "application/pdf", program()),
            attachment("photo.jpg", "image/jpeg", program()),
            attachment("invoice.zip", "application/zip", zip_with("docs/invoice.pdf.exe")),
            attachment("report.docm", "application/vnd.ms-word.document.macroEnabled.12", b"PK\x03\x04".to_vec()),
            attachment("backup.7z", "application/x-7z-compressed", vec![0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]),
        ],
        raw_headers: "From: Bob <bob@example.com>\r\nSubject: Invoice\r\n".into(),
        pgp_status: None,
    };
    let t = TagTestApp::with_mock(MockImapClient::new().with_bodies(vec![body]));
    for time in ["fetched", "cached"] {
        let (status, msg) = t.call("GET", &format!("/api/messages/{}/1", t.folder_id), None).await;
        assert_eq!(status, StatusCode::OK, "{msg}");
        assert_eq!(
            kinds(&msg),
            [
                vec![],
                vec!["program".to_string(), "hidden_characters".into()],
                vec!["disguised_program".into()],
                vec!["archive_contains".into()],
                vec!["office_macros".into()],
                vec!["archive_unchecked".into()],
            ],
            "{time}: {}",
            msg["attachments"]
        );
        let atts = &msg["attachments"];
        assert_eq!(atts[1]["risk"][1]["detail"], "invoicefdp.exe", "{time}");
        assert_eq!(atts[1]["risk"][0]["level"], "warning");
        assert_eq!(atts[3]["risk"][0]["detail"], "invoice.pdf.exe");
        assert_eq!(atts[5]["risk"][0]["level"], "notice");
        // The Cyrillic "а" link: its host in punycode, with the brand it copies; plain hosts are left out.
        let hosts = msg["link_hosts"].as_array().unwrap();
        assert_eq!(hosts.len(), 1, "{time}: {hosts:?}");
        assert!(hosts[0]["host"].as_str().unwrap().starts_with("xn--"));
        assert_eq!(hosts[0]["warning"], "homoglyph");
        assert_eq!(hosts[0]["like"], "paypal.com");
    }
    assert_eq!(t.mock.body_fetches.lock().unwrap().len(), 1, "the second time from the cache");
}

#[tokio::test]
async fn a_list_cached_before_is_checked_by_name() {
    let t = TagTestApp::new();
    let conn = test_open_db(t.data_dir.path().to_str().unwrap(), &t.user_hash);
    let list = r#"[{"id":"0","filename":"setup.exe","content_type":"application/octet-stream","size":3,"content_id":null,"inline":false},
        {"id":"1","filename":"photos.zip","content_type":"application/zip","size":3,"content_id":null,"inline":false},
        {"id":"2","filename":"plan.pdf","content_type":"application/pdf","size":3,"content_id":null,"inline":false}]"#;
    crate::db::messages::cache_message_body(
        &conn,
        "INBOX",
        2,
        crate::db::messages::CacheMessageBodyParams {
            html: None,
            text: Some("Files attached."),
            attachments_json: Some(list),
            raw_headers: Some("From: Bob <bob@example.com>\r\n"),
            email_theme: None,
            inline_key: Some(""),
            inline_parts: &[],
            opened_at: None,
        },
    )
    .unwrap();
    drop(conn);
    let (status, msg) = t.call("GET", &format!("/api/messages/{}/2", t.folder_id), None).await;
    assert_eq!(status, StatusCode::OK, "{msg}");
    // The data is not at hand: a zip is "not checked", never called safe.
    assert_eq!(kinds(&msg), [vec!["program".to_string()], vec!["archive_unchecked".into()], vec![]]);
    assert!(msg.get("link_hosts").is_none(), "no links, no list: {msg}");
    assert!(t.mock.body_fetches.lock().unwrap().is_empty());
}
