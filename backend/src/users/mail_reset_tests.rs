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
    }
    std::fs::write(dir.join("tantivy").join("meta.json"), b"{}").unwrap();
    std::fs::write(dir.join("search-rebuild-pending"), b"").unwrap();
    reset_mail(&data, &user).unwrap();
    let c = Connection::open(dir.join("db.sqlite")).unwrap();
    let count = |t: &str| -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap() };
    assert_eq!(count("folders"), 0);
    assert_eq!((count("contacts"), count("tags"), count("mfa_totp")), (1, 1, 1));
    assert!(dir.join("tantivy").is_dir());
    assert_eq!(std::fs::read_dir(dir.join("tantivy")).unwrap().count(), 0);
    assert!(!dir.join("search-rebuild-pending").exists());
    assert!(reset_mail(&data, &hash_email("nobody@example.com")).is_err());
}
