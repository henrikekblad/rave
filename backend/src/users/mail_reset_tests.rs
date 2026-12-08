use super::*;
use crate::auth::user_data::{hash_email, provision_user_data};

/// The mailbox behind the login changed: the cached mail and the search index
/// go, everything else stays, two-step verification too.
#[test]
fn reset_mail_forgets_the_cached_mail_and_index_only() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap().to_string();
    let user = hash_email("anna@own.example");
    provision_user_data(&data, &user).unwrap();
    let dir = Path::new(&data).join(&user);
    {
        let c = Connection::open(dir.join("db.sqlite")).unwrap();
        c.execute("INSERT INTO folders (name, delimiter) VALUES ('INBOX', '/')", []).unwrap();
        c.execute("INSERT INTO contacts (id, email, name) VALUES ('c1', 'anna@example.com', 'Anna')", []).unwrap();
        c.execute("INSERT INTO tags (name, color) VALUES ('Wichtig', '#f00')", []).unwrap();
        c.execute("INSERT INTO mfa_totp (id, encrypted_secret, nonce, created_at) VALUES (1, x'01', x'02', 1)", []).unwrap();
        // A "send later" message with its draft and attachment.
        c.execute("INSERT INTO draft_staging (uuid, imap_uid) VALUES ('d1', 5)", []).unwrap();
        c.execute("INSERT INTO draft_attachments (id, draft_uuid, filename, content_type, size, file_path) VALUES ('a1', 'd1', 'x.pdf', 'application/pdf', 1, 'p')", []).unwrap();
        c.execute("INSERT INTO outbox (id, draft_id, to_addrs, send_after) VALUES ('o1', 'd1', '[]', '2030-01-01T00:00:00Z')", []).unwrap();
        // An import from another account, its download budget, a quiet message here.
        c.execute("INSERT INTO fetch_accounts (id, name, host, username, password_enc, created_at, updated_at) VALUES (1, 'g', 'h', 'u', x'00', 1, 1)", []).unwrap();
        c.execute("INSERT INTO import_jobs (account_id, state, created_at, updated_at) VALUES (1, 'done', 1, 1)", []).unwrap();
        c.execute("INSERT INTO import_bytes (account_id, at, bytes) VALUES (1, 1, 100)", []).unwrap();
        c.execute("INSERT INTO import_quiet (folder, uid, created_at) VALUES ('INBOX', 3, 1)", []).unwrap();
    }
    std::fs::write(dir.join("tantivy").join("meta.json"), b"{}").unwrap();
    std::fs::write(dir.join("search-rebuild-pending"), b"").unwrap();
    reset_mail(&data, &user).unwrap();
    let c = Connection::open(dir.join("db.sqlite")).unwrap();
    let count = |t: &str| -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap() };
    assert_eq!(count("folders"), 0);
    assert_eq!((count("contacts"), count("tags"), count("mfa_totp")), (1, 1, 1));
    assert_eq!((count("draft_staging"), count("draft_attachments"), count("outbox")), (1, 1, 1), "queued mail keeps its attachments");
    let uid: Option<i64> = c.query_row("SELECT imap_uid FROM draft_staging", [], |r| r.get(0)).unwrap();
    assert_eq!(uid, None, "the old mailbox's draft UID is forgotten");
    assert_eq!((count("import_jobs"), count("import_bytes"), count("import_quiet")), (1, 1, 0));
    assert!(dir.join("tantivy").is_dir());
    assert_eq!(std::fs::read_dir(dir.join("tantivy")).unwrap().count(), 0);
    assert!(!dir.join("search-rebuild-pending").exists());
    assert!(reset_mail(&data, &hash_email("nobody@example.com")).is_err());
}
