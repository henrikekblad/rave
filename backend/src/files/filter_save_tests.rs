use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::db::filters::{CreateFilterRule, FilterAction, FilterCondition};
use crate::imap::client::mock::MockImapClient;
use crate::imap::types::{EmailAddress, ImapAttachment, ImapMessageBody, ImapMessageHeader};

const USER: &str = "ab12cd34";

fn att(name: &str, ct: &str, data: Vec<u8>, cid: Option<&str>) -> ImapAttachment {
    ImapAttachment { filename: Some(name.into()), content_type: ct.into(), size: data.len(), data, content_id: cid.map(str::to_string) }
}

fn pdf(text: &str) -> Vec<u8> {
    format!("%PDF-1.4\n{text}\n%%EOF").into_bytes()
}

/// A message with an invoice PDF, a photo, a signature logo, a picture
/// shown in the text and an S/MIME signature.
fn body(uid: u32) -> ImapMessageBody {
    ImapMessageBody {
        uid,
        text_plain: Some("Your invoice".into()),
        text_html: None,
        attachments: vec![
            att("invoice-1001.pdf", "application/pdf", pdf("invoice 1001"), None),
            att("receipt.jpg", "image/jpeg", vec![0xFF; 40 * 1024], None),
            att("logo.png", "image/png", vec![1; 3 * 1024], None),
            att("banner.png", "image/png", vec![2; 60 * 1024], Some("banner@example.com")),
            att("smime.p7s", "application/pkcs7-signature", vec![3; 2048], None),
        ],
        raw_headers: String::new(),
        pgp_status: None,
    }
}

struct Fx {
    _tmp: tempfile::TempDir,
    saver: FilterSaver,
    imap: MockImapClient,
    creds: ImapCredentials,
}

fn fixture(quota_mb: Option<u64>) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let mut config = AppConfig::test_defaults();
    config.data_dir = dir.clone();
    config.files_enabled = true;
    config.files_quota_mb = quota_mb.unwrap_or(0);
    // Rave hands its rules to the mail server's Sieve (ManageSieve).
    config.imap_host = Some("imap.example.com".into());
    config.sieve_host = Some("imap.example.com".into());
    let saver = FilterSaver {
        config: Arc::new(config),
        pools: Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, Duration::from_secs(600), 10)),
        server_db: Arc::new(db::server::ServerDb::open(&dir).unwrap()),
        events: Arc::new(EventBus::new()),
    };
    let creds = ImapCredentials { host: "imap.example.com".into(), port: 993, tls: true, email: "alex@example.com".into(), password: "pw".into() };
    Fx { _tmp: tmp, saver, imap: MockImapClient::new().with_bodies(vec![body(7), body(8)]), creds }
}

impl Fx {
    fn mb(&self) -> Mailbox<'_> {
        Mailbox { imap: &self.imap, creds: &self.creds, user: USER }
    }

    async fn q<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static) -> T {
        db::pool::with_user_db(&self.saver.pools, USER, f).await.unwrap()
    }

    async fn save(&self, folder: &str, uid: u32, rule: &str, opts: &SaveFilesOptions) -> Outcome {
        self.saver.save(self.mb(), folder, uid, rule, opts).await
    }

    /// (name, folder name or "", source, created_by) of every live file.
    async fn files(&self) -> Vec<(String, String, String, String)> {
        self.q(|c| {
            let mut st = c
                .prepare(
                    "SELECT f.name, COALESCE(p.name, ''), f.source, v.created_by FROM files f
                     LEFT JOIN files p ON p.id = f.parent_id JOIN file_versions v ON v.id = f.current_version_id
                     WHERE f.kind = 'file' AND f.trashed_at IS NULL ORDER BY f.id",
                )
                .map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
        })
        .await
    }

    async fn file_tags(&self, name: &str) -> Vec<String> {
        let name = name.to_string();
        self.q(move |c| {
            let mut st = c
                .prepare("SELECT t.tag_id FROM file_tags t JOIN files f ON f.id = t.file_id WHERE f.name = ?1 ORDER BY t.tag_id")
                .map_err(|e| e.to_string())?;
            let rows = st.query_map([name], |r| r.get(0)).map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<String>, _>>().map_err(|e| e.to_string())
        })
        .await
    }

    async fn rule(&self, name: &str, from: &str, actions: Vec<FilterAction>, stop: bool) -> FilterRule {
        let (name, from) = (name.to_string(), from.to_string());
        self.q(move |c| {
            db::filters::create_filter(
                c,
                &CreateFilterRule {
                    name,
                    enabled: true,
                    priority: 0,
                    conditions: vec![FilterCondition { field: "from".into(), op: "contains".into(), value: from }],
                    match_mode: "all".into(),
                    actions,
                    stop_processing: stop,
                },
            ).map_err(String::from)
        })
        .await
    }

    /// A message cached in `folder` from `from`, with attachments.
    async fn cache(&self, folder: &str, uid: u32, from: &str) {
        let (folder, from) = (folder.to_string(), from.to_string());
        self.q(move |c| {
            db::folders::upsert_folder(
                c,
                db::folders::UpsertFolderParams { name: &folder, delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 1, unread_count: 1, uid_validity: 1, highest_modseq: 0 },
            )?;
            db::messages::upsert_message(
                c,
                &folder,
                uid,
                db::messages::UpsertMessageParams {
                    message_id: Some("<inv-1001@shop.example.com>"),
                    in_reply_to: None,
                    references_header: None,
                    subject: "Invoice 1001",
                    from_address: &from,
                    from_name: "",
                    to_json: "[]",
                    cc_json: "[]",
                    date: "",
                    date_epoch: 1,
                    flags_csv: "",
                    size: 50_000,
                    has_attachments: true,
                    snippet: "",
                    reaction: None,
                },
            ).map_err(String::from)
        })
        .await
    }
}

fn save_action(opts: &SaveFilesOptions) -> FilterAction {
    FilterAction { action_type: ACTION.into(), action_value: Some(serde_json::to_string(opts).unwrap()) }
}

fn header(uid: u32, from: &str, arrived: i64) -> ImapMessageHeader {
    ImapMessageHeader {
        uid,
        subject: Some("Invoice 1001".into()),
        from: vec![EmailAddress { name: None, address: from.into() }],
        to: vec![],
        date: None,
        date_epoch: arrived,
        flags: vec![],
        has_attachments: true,
        size: 50_000,
        message_id: Some("<inv-1001@shop.example.com>".into()),
        in_reply_to: None,
        references: None,
        cc: vec![],
        reaction: None,
        fetched_from: None,
        delivered_to: vec![],
        arrived: Some(arrived),
        signals: None,
    }
}

#[test]
fn options_parse_with_defaults_and_refuse_nonsense() {
    assert_eq!(SaveFilesOptions::parse(None).unwrap(), SaveFilesOptions::default());
    assert_eq!(SaveFilesOptions::parse(Some("")).unwrap().kinds, AttachmentKinds::Pdf);
    let o = SaveFilesOptions::parse(Some(r#"{"folder_id":12,"tag_id":"t1","kinds":"pdf_images"}"#)).unwrap();
    assert_eq!(o, SaveFilesOptions { folder_id: Some(12), tag_id: Some("t1".into()), kinds: AttachmentKinds::PdfImages });
    assert_eq!(SaveFilesOptions::parse(Some(&serde_json::to_string(&o).unwrap())).unwrap(), o);
    assert!(SaveFilesOptions::parse(Some(r#"{"kinds":"videos"}"#)).is_err());
    assert!(SaveFilesOptions::parse(Some("Receipts")).is_err());
    assert!(SaveFilesOptions::parse(Some(r#"{"folder_id":-3}"#)).is_err());
}

#[test]
fn which_attachments_are_kept() {
    use AttachmentKinds::*;
    let big = 50 * 1024;
    assert!(keep(Pdf, "application/pdf", "invoice.pdf", false, 900));
    assert!(!keep(Pdf, "image/jpeg", "receipt.jpg", false, big));
    assert!(!keep(Pdf, "application/zip", "all.zip", false, big));
    assert!(keep(PdfImages, "image/jpeg", "receipt.jpg", false, big));
    assert!(keep(PdfImages, "application/pdf", "invoice.pdf", true, 900), "a PDF with a Content-ID is still an attachment");
    assert!(!keep(PdfImages, "application/zip", "all.zip", false, big));
    assert!(keep(All, "application/zip", "all.zip", false, big));
    // Pictures in the text and small pictures (logos) never.
    for kinds in [PdfImages, All] {
        assert!(!keep(kinds, "image/png", "banner.png", true, big));
        assert!(!keep(kinds, "image/png", "logo.png", false, SMALL_IMAGE_BYTES - 1));
        assert!(keep(kinds, "image/png", "scan.png", false, SMALL_IMAGE_BYTES));
    }
    // Nor crypto signatures, nor empty parts.
    assert!(!keep(All, "application/pkcs7-signature", "smime.p7s", false, big));
    assert!(!keep(All, "application/pgp-signature", "signature.asc", false, big));
    assert!(!keep(All, "application/pdf", "empty.pdf", false, 0));
    // What the server is asked for: unknown types are looked at.
    assert!(may_want(Pdf, "application/octet-stream", Some("scan")));
    assert!(!may_want(Pdf, "image/png", Some("logo.png")));
    assert!(!may_want(All, "application/pkcs7-signature", Some("smime.p7s")));
}

/// PDFs only by default, in *Saved from mail*, linked to the message, once
/// per rule however often it runs; another rule saves its own copy.
#[tokio::test]
async fn saves_the_pdf_once_per_rule() {
    let fx = fixture(None);
    let opts = SaveFilesOptions::default();
    assert_eq!(fx.save("INBOX", 7, "rule-a", &opts).await, Outcome { saved: 1, already: 0, duplicates: 0, quota_full: false });
    assert_eq!(
        fx.files().await,
        vec![("invoice-1001.pdf".into(), "Saved from mail".into(), "attachment:INBOX/7/0".into(), "filter:rule-a".into())]
    );
    // Again (a restart, a sync again), or the same invoice sent again.
    assert_eq!(fx.save("INBOX", 7, "rule-a", &opts).await, Outcome { saved: 0, already: 1, duplicates: 0, quota_full: false });
    assert_eq!(fx.save("Bills", 8, "rule-a", &opts).await, Outcome { saved: 0, already: 1, duplicates: 0, quota_full: false });
    assert_eq!(fx.files().await.len(), 1);

    // A file in the trash still counts as saved.
    fx.q(|c| c.execute("UPDATE files SET trashed_at = 1, trashed_by = id", []).map_err(|e| e.to_string())).await;
    assert_eq!(fx.save("INBOX", 7, "rule-a", &opts).await.already, 1);

    // Another rule is another save.
    let pics = SaveFilesOptions { kinds: AttachmentKinds::PdfImages, ..Default::default() };
    assert_eq!(fx.save("INBOX", 7, "rule-b", &pics).await, Outcome { saved: 2, already: 0, duplicates: 0, quota_full: false });
    let names: Vec<String> = fx.files().await.into_iter().map(|f| f.0).collect();
    assert_eq!(names, ["invoice-1001.pdf", "receipt.jpg"], "no logo, inline picture or signature");
}

#[tokio::test]
async fn every_kind_still_skips_logos_inline_pictures_and_signatures() {
    let fx = fixture(None);
    let all = SaveFilesOptions { kinds: AttachmentKinds::All, ..Default::default() };
    assert_eq!(fx.save("INBOX", 7, "r", &all).await.saved, 2);
}

/// The chosen folder, the top for 0, *Saved from mail* when the folder is
/// gone; the message's tags and the action's tag.
#[tokio::test]
async fn folder_and_tags() {
    let fx = fixture(None);
    fx.cache("INBOX", 7, "shop@example.com").await;
    let (bills, gone) = fx
        .q(|c| {
            let now = crate::files::now();
            let bills = fdb::ensure_folders(c, None, &["Bills".to_string()], now).map_err(|e| format!("{e:?}"))?.0.unwrap();
            let gone = fdb::ensure_folders(c, None, &["Old".to_string()], now).map_err(|e| format!("{e:?}"))?.0.unwrap();
            c.execute("UPDATE files SET trashed_at = 1, trashed_by = id WHERE id = ?1", [gone]).map_err(|e| e.to_string())?;
            db::tags::create_tag(c, "t-paid", "Paid", "#00aa00")?;
            db::tags::create_tag(c, "t-work", "Work", "#0000aa")?;
            db::tags::add_tag_to_message(c, "t-work", 7, "INBOX")?;
            Ok((bills, gone))
        })
        .await;
    let opts = SaveFilesOptions { folder_id: Some(bills), tag_id: Some("t-paid".into()), kinds: AttachmentKinds::Pdf };
    assert_eq!(fx.save("INBOX", 7, "r1", &opts).await.saved, 1);
    assert_eq!(fx.files().await[0].1, "Bills");
    assert_eq!(fx.file_tags("invoice-1001.pdf").await, ["t-paid", "t-work"]);

    // The same invoice by another rule: in Files already, not saved twice.
    let top = SaveFilesOptions { folder_id: Some(0), ..Default::default() };
    assert_eq!(fx.save("INBOX", 7, "r2", &top).await, Outcome { saved: 0, already: 0, duplicates: 1, quota_full: false });
    let trash_all = || fx.q(|c| c.execute("UPDATE files SET trashed_at = 1, trashed_by = id WHERE kind = 'file'", []).map(|_| ()).map_err(|e| e.to_string()));
    trash_all().await;
    assert_eq!(fx.save("INBOX", 7, "r2", &top).await.saved, 1, "only in the trash: saved again");
    assert_eq!(fx.files().await[0].1, "");
    trash_all().await;
    assert_eq!(fx.save("INBOX", 7, "r3", &SaveFilesOptions { folder_id: Some(gone), ..Default::default() }).await.saved, 1);
    assert_eq!(fx.files().await[0].1, "Saved from mail");
}

/// A full quota skips the files and does not fail.
#[tokio::test]
async fn a_full_quota_skips_and_says_so() {
    let fx = fixture(Some(1));
    fx.q(|c| {
        let content = NewContent { sha256: "a".repeat(64), size: 1024 * 1024, mime: "application/pdf".into(), created_by: "web".into(), note: None, source: "upload".into() };
        fdb::add_file(c, None, "big.pdf", &content, OnExisting::Rename, None, 1).map(|_| ()).map_err(|e| format!("{e:?}"))
    })
    .await;
    let out = fx.save("INBOX", 7, "r", &SaveFilesOptions::default()).await;
    assert_eq!(out, Outcome { saved: 0, already: 0, duplicates: 0, quota_full: true });
    assert_eq!(fx.files().await.len(), 1);
}

/// Mail the server's Sieve filed in another folder: the rule it ran saves,
/// once also when the inbox path saw the message first; rules changed after
/// the mail came, mail the user's own folders hold (Sent) and rules below a
/// stop do not.
#[tokio::test]
async fn mail_sieve_filed_elsewhere_is_saved_once() {
    let fx = fixture(None);
    let opts = SaveFilesOptions::default();
    let rule = fx.rule("Shop", "shop@", vec![save_action(&opts), FilterAction { action_type: "move".into(), action_value: Some("Bills".into()) }], false).await;
    assert!(crate::sieve::is_sieve_capable(&rule));
    fx.cache("Bills", 8, "shop@example.com").await;
    let now = chrono::Utc::now().timestamp() + 5;
    let quiet = HashSet::new();

    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &quiet).await;
    let files = fx.files().await;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].2, "attachment:Bills/8/0");
    assert_eq!(files[0].3, format!("filter:{}", rule.id));

    // Seen again (a sync again, or the inbox path first): not saved again.
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &quiet).await;
    let o = fx.saver.run_rule(fx.mb(), "INBOX", 7, &rule).await;
    assert_eq!(o, Outcome { saved: 0, already: 1, duplicates: 0, quota_full: false });
    assert_eq!(fx.files().await.len(), 1);
}

#[tokio::test]
async fn folder_arrivals_leave_out_old_mail_sent_quiet_and_stopped() {
    let fx = fixture(None);
    let opts = SaveFilesOptions::default();
    let now = chrono::Utc::now().timestamp() + 5;
    // A rule above that stops: the server never ran the saving rule.
    fx.rule("Stop", "shop@", vec![FilterAction { action_type: "mark_read".into(), action_value: None }], true).await;
    fx.rule("Shop", "shop@", vec![save_action(&opts)], false).await;
    fx.q(|c| c.execute("UPDATE filter_rules SET priority = -1 WHERE name = 'Stop'", []).map(|_| ()).map_err(|e| e.to_string())).await;
    fx.cache("Bills", 8, "shop@example.com").await;
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "below a stop");
    fx.q(|c| c.execute("DELETE FROM filter_rules WHERE name = 'Stop'", []).map(|_| ()).map_err(|e| e.to_string())).await;

    // Arrived before the rule was made (an old message moved here).
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now - 3600)], &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "older than the rule");
    // Imported or muted.
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &HashSet::from([8])).await;
    assert!(fx.files().await.is_empty(), "quiet");
    // The user's own sent mail.
    fx.cache("Sent", 8, "shop@example.com").await;
    fx.saver.folder_arrivals(fx.mb(), "Sent", &[header(8, "shop@example.com", now)], &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "Sent");
    // The inbox is the inbox path's.
    fx.cache("INBOX", 8, "shop@example.com").await;
    fx.saver.folder_arrivals(fx.mb(), "INBOX", &[header(8, "shop@example.com", now)], &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "INBOX");

    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &HashSet::new()).await;
    assert_eq!(fx.files().await.len(), 1);
}

/// Without a ManageSieve push Rave files the mail itself (the inbox path
/// saves first): the folder hook does nothing.
#[tokio::test]
async fn folder_arrivals_need_the_sieve_push() {
    let mut fx = fixture(None);
    let mut config = (*fx.saver.config).clone();
    config.sieve_host = None;
    fx.saver.config = Arc::new(config);
    fx.rule("Shop", "shop@", vec![save_action(&SaveFilesOptions::default())], false).await;
    fx.cache("Bills", 8, "shop@example.com").await;
    let now = chrono::Utc::now().timestamp() + 5;
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now)], &HashSet::new()).await;
    assert!(fx.files().await.is_empty());
}

#[tokio::test]
async fn the_action_is_validated_when_a_rule_is_saved() {
    let fx = fixture(None);
    let bad = FilterAction { action_type: ACTION.into(), action_value: Some("{\"kinds\":\"everything\"}".into()) };
    let made = db::pool::with_user_db(&fx.saver.pools, USER, move |c| {
        Ok::<_, String>(db::filters::create_filter(
            c,
            &CreateFilterRule {
                name: "Bad".into(),
                enabled: true,
                priority: 0,
                conditions: vec![FilterCondition { field: "from".into(), op: "contains".into(), value: "x".into() }],
                match_mode: "all".into(),
                actions: vec![bad],
                stop_processing: false,
            },
        ))
    })
    .await
    .unwrap();
    assert!(made.is_err());
}

// ---------------------------------------------------------------------------
// A server-side Sieve script (SIEVE_SCRIPT)
// ---------------------------------------------------------------------------

/// The rules are the user's server-side script (seeded here as if read over
/// ManageSieve). `email` keeps each test's cached script its own.
fn script_fixture(email: &str) -> Fx {
    let mut fx = fixture(None);
    let mut config = (*fx.saver.config).clone();
    config.sieve_script = Some("active".into());
    fx.saver.config = Arc::new(config);
    fx.creds.email = email.into();
    fx
}

const SHOP_RULE: &str = "# rule:[Shop]\nif header :contains \"from\" \"shop@\"\n{\n    # rave:save_files {\"kinds\":\"pdf\"}\n    fileinto \"Bills\";\n}\n";
const STOP_RULE: &str = "# rule:[Read and stop]\nif header :contains \"from\" \"shop@\"\n{\n    addflag \"\\\\Seen\";\n    stop;\n}\n";

async fn cached(fx: &Fx, folder: &str, uid: u32) -> db::messages::CachedMessage {
    let folder = folder.to_string();
    fx.q(move |c| db::messages::get_single_message(c, &folder, uid).map_err(String::from)).await.unwrap()
}

#[tokio::test]
async fn a_script_rule_saves_mail_left_in_the_inbox_and_filed_elsewhere_once() {
    let fx = script_fixture("script-once@example.com");
    let now = chrono::Utc::now().timestamp();
    crate::sieve::seed_script_rules(&fx.creds.email, &format!("require [\"fileinto\", \"imap4flags\"];\n\n{SHOP_RULE}"), now);

    // Left in the inbox (the server's fileinto did not take it, or a rule that only saves).
    fx.cache("INBOX", 7, "shop@example.com").await;
    let m = cached(&fx, "INBOX", 7).await;
    fx.saver.script_inbox_arrivals(fx.mb(), &[m]).await;
    let files = fx.files().await;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].2, "attachment:INBOX/7/0");
    assert!(files[0].3.starts_with("filter:sieve-"), "{}", files[0].3);

    // Filed into Bills by the server: the same invoice is not saved again,
    // also after the rule moved in the script (another id) or was renamed.
    fx.cache("Bills", 8, "shop@example.com").await;
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now - 3600)], &HashSet::new()).await;
    assert_eq!(fx.files().await.len(), 1);
    let mut rule = crate::sieve::script::Script::parse(SHOP_RULE).rules().remove(0);
    let key = save_key(&rule);
    assert_eq!(files[0].3, created_by(&key));
    rule.id = "s5".into();
    rule.name = "Webshop".into();
    rule.version = Some("other".into());
    assert_eq!(save_key(&rule), key);
    let o = fx.saver.run_rule(fx.mb(), "Bills", 8, &rule).await;
    assert_eq!(o, Outcome { saved: 0, already: 1, duplicates: 0, quota_full: false });
}

#[tokio::test]
async fn a_script_rule_counts_from_when_rave_first_read_it_and_stops_hold() {
    let fx = script_fixture("script-new@example.com");
    let now = chrono::Utc::now().timestamp();
    fx.cache("Bills", 8, "shop@example.com").await;
    let arrived_before = [header(8, "shop@example.com", now - 3600)];

    // A rule above that stops: the server never ran the saving rule.
    crate::sieve::seed_script_rules(&fx.creds.email, &format!("{STOP_RULE}\n{SHOP_RULE}"), now - 7200);
    fx.saver.folder_arrivals(fx.mb(), "Bills", &arrived_before, &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "below a stop");

    // The saving rule changed since (new options): mail from before is not its.
    let changed = SHOP_RULE.replace("\"pdf\"", "\"all\"");
    crate::sieve::seed_script_rules(&fx.creds.email, &changed, now);
    fx.saver.folder_arrivals(fx.mb(), "Bills", &arrived_before, &HashSet::new()).await;
    assert!(fx.files().await.is_empty(), "older than the rule");
    fx.saver.folder_arrivals(fx.mb(), "Bills", &[header(8, "shop@example.com", now + 5)], &HashSet::new()).await;
    assert!(!fx.files().await.is_empty());
}

/// With Rave's own rules (no script), the inbox path for scripts does nothing.
#[tokio::test]
async fn the_script_inbox_path_needs_a_script() {
    let fx = fixture(None);
    fx.rule("Shop", "shop@", vec![save_action(&SaveFilesOptions::default())], false).await;
    fx.cache("INBOX", 7, "shop@example.com").await;
    let m = cached(&fx, "INBOX", 7).await;
    fx.saver.script_inbox_arrivals(fx.mb(), &[m]).await;
    assert!(fx.files().await.is_empty());
}

/// *Notify a webhook* is matched here too (`webhooks::filtered`): mail the
/// server's Sieve filed into another folder, without attachments and with
/// Files off, notifies the rule's hook once; Sent does not.
#[tokio::test]
async fn folder_arrivals_notify_the_rules_webhook() {
    use crate::webhooks::filtered::test_support;
    let (user, hook) = test_support::user_with_hook("message.filtered").await;
    let mut fx = fixture(None);
    let mut config = (*fx.saver.config).clone();
    config.files_enabled = false;
    fx.saver.config = Arc::new(config);
    fx.saver.pools = test_support::pool();
    let hook_id = hook.clone();
    db::pool::with_user_db(&fx.saver.pools, &user, move |c| {
        for folder in ["Alerts", "Sent"] {
            db::folders::upsert_folder(
                c,
                db::folders::UpsertFolderParams { name: folder, delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 1, unread_count: 1, uid_validity: 3, highest_modseq: 0 },
            )?;
            db::messages::upsert_message(
                c,
                folder,
                8,
                db::messages::UpsertMessageParams {
                    message_id: Some("<alarm-8@example.com>"),
                    in_reply_to: None,
                    references_header: None,
                    subject: "Alarm: front door",
                    from_address: "alarm@example.com",
                    from_name: "Alarm Company",
                    to_json: "[]",
                    cc_json: "[]",
                    date: "",
                    date_epoch: 1,
                    flags_csv: "",
                    size: 900,
                    has_attachments: false,
                    snippet: "",
                    reaction: None,
                },
            )?;
        }
        db::filters::create_filter(
            c,
            &CreateFilterRule {
                name: "Alarm".into(),
                enabled: true,
                priority: 0,
                conditions: vec![FilterCondition { field: "from".into(), op: "contains".into(), value: "alarm@".into() }],
                match_mode: "all".into(),
                actions: vec![
                    FilterAction { action_type: crate::webhooks::filtered::ACTION.into(), action_value: Some(hook_id) },
                    FilterAction { action_type: "move".into(), action_value: Some("Alerts".into()) },
                ],
                stop_processing: false,
            },
        )
        .map(|_| ())
    })
    .await
    .unwrap();
    let now = chrono::Utc::now().timestamp() + 5;
    let arrived = [ImapMessageHeader { has_attachments: false, ..header(8, "alarm@example.com", now) }];
    let mb = Mailbox { imap: &fx.imap, creds: &fx.creds, user: &user };
    fx.saver.folder_arrivals(mb, "Sent", &arrived, &HashSet::new()).await;
    assert!(test_support::queued(&user).await.is_empty(), "Sent");
    fx.saver.folder_arrivals(mb, "Alerts", &arrived, &HashSet::new()).await;
    fx.saver.folder_arrivals(mb, "Alerts", &arrived, &HashSet::new()).await;
    let q = test_support::queued(&user).await;
    assert_eq!(q.len(), 1, "once: {q:?}");
    assert_eq!((q[0]["folder"].as_str(), q[0]["uid"].as_u64(), q[0]["hook"].as_str()), (Some("Alerts"), Some(8), Some(hook.as_str())));
    assert_eq!(q[0]["rule"]["name"], "Alarm");
}
