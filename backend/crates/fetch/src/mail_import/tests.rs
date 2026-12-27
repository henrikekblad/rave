//! The file mail import: the mbox reader (separator lines, `>From `,
//! blank lines, sizes, resuming), what mbox headers say (Takeout's labels,
//! Thunderbird's and mutt's state), folder names from paths, zip archives
//! (streamed, unsafe entries and zip bombs left out), Outlook files built
//! with craft-pst's test writer, resumable uploads, and whole jobs against
//! the mock IMAP client as the mailbox here (as `import_imap_tests`).

use std::io::{Cursor, Write};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use craft_pst::test_writer::{build, AttachSpec, FileSpec, FolderSpec, Layout, MessageSpec, Value};
use zip::write::SimpleFileOptions;

use super::mbox::{self, Marks, MboxReader, RawMessage, Skip};
use super::pst::PstSource;
use super::source::{sniff, unit_name, MboxSource};
use super::*;
use crate::fetch::fake::{service_with, FakeRemote};
use crate::imap::client::mock::MockImapClient;

const USER: &str = "ab12cd";

// ---------------------------------------------------------------------------
// mbox
// ---------------------------------------------------------------------------

fn read_all(data: &[u8], max: usize) -> Vec<RawMessage> {
    let mut r = MboxReader::new(Cursor::new(data), 0, max, false);
    let mut out = Vec::new();
    while let Some(m) = r.next_message().unwrap() {
        out.push(m);
    }
    out
}

fn text(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).into_owned()
}

const TWO: &str = "From alice@example.com Mon Jan  2 10:00:00 2023\n\
From: alice@example.com\n\
Subject: One\n\
\n\
Hello\n\
>From the start\n\
>>From two\n\
\n\
From here on, no new message\n\
\n\
From bob@example.com Tue Jan  3 11:00:00 2023\n\
Subject: Two\n\
\n\
Bye\n";

#[test]
fn mbox_messages_split_at_separator_lines_only() {
    let msgs = read_all(TWO.as_bytes(), 1 << 20);
    assert_eq!(msgs.len(), 2);
    assert_eq!(
        text(&msgs[0].raw),
        "From: alice@example.com\r\nSubject: One\r\n\r\nHello\r\nFrom the start\r\n>From two\r\n\r\nFrom here on, no new message\r\n"
    );
    assert_eq!(msgs[0].from_line, b"From alice@example.com Mon Jan  2 10:00:00 2023");
    assert_eq!(msgs[0].size, msgs[0].raw.len() as u64);
    assert_eq!(msgs[0].start, 0);
    let second = TWO.find("From bob").unwrap() as u64;
    assert_eq!(msgs[0].next, second);
    assert_eq!(msgs[1].start, second);
    assert_eq!(msgs[1].next, TWO.len() as u64);
    assert_eq!(text(&msgs[1].raw), "Subject: Two\r\n\r\nBye\r\n");
    assert!(!msgs[0].too_large && !msgs[1].too_large);
}

#[test]
fn mbox_reads_crlf_files_the_same() {
    let crlf = TWO.replace('\n', "\r\n");
    let a = read_all(TWO.as_bytes(), 1 << 20);
    let b = read_all(crlf.as_bytes(), 1 << 20);
    assert_eq!(a.iter().map(|m| &m.raw).collect::<Vec<_>>(), b.iter().map(|m| &m.raw).collect::<Vec<_>>());
}

#[test]
fn mbox_resumes_at_a_saved_offset() {
    let at = TWO.find("From bob").unwrap();
    let mut r = MboxReader::new(Cursor::new(&TWO.as_bytes()[at..]), at as u64, 1 << 20, false);
    let m = r.next_message().unwrap().unwrap();
    assert_eq!(m, read_all(TWO.as_bytes(), 1 << 20)[1]);
    assert!(r.next_message().unwrap().is_none());
}

#[test]
fn mbox_odd_starts_and_ends() {
    // White space before the first separator belongs to nothing.
    let m = read_all(b"\n\nFrom a@example.com Mon Jan  2 10:00:00 2023\nSubject: x\n\nb\n", 1 << 20);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].start, 2);
    assert_eq!(text(&m[0].raw), "Subject: x\r\n\r\nb\r\n");
    // A lone message without a separator (an .eml); its last line ends too.
    let m = read_all(b"Subject: lone\n\nbody", 1 << 20);
    assert_eq!(m.len(), 1);
    assert!(m[0].from_line.is_empty());
    assert_eq!(text(&m[0].raw), "Subject: lone\r\n\r\nbody\r\n");
    // Nothing at all.
    assert!(read_all(b"", 1 << 20).is_empty());
    assert!(read_all(b"\n \n", 1 << 20).is_empty());
    // Two empty lines at the end: one is the message's.
    let m = read_all(b"From a Mon Jan  2 10:00:00 2023\nSubject: x\n\nb\n\n\nFrom b Mon Jan  2 10:00:01 2023\nSubject: y\n\nc\n", 1 << 20);
    assert_eq!(text(&m[0].raw), "Subject: x\r\n\r\nb\r\n\r\n");
}

#[test]
fn mbox_large_messages_keep_their_header_only() {
    let body = "x".repeat(80) + "\n";
    let big = format!("From a Mon Jan  2 10:00:00 2023\nSubject: Big\nFrom: a@example.com\n\n{}\nFrom b Mon Jan  2 10:00:01 2023\nSubject: Small\n\nok\n", body.repeat(50));
    let m = read_all(big.as_bytes(), 1000);
    assert_eq!(m.len(), 2);
    assert!(m[0].too_large);
    assert_eq!(text(&m[0].raw), "Subject: Big\r\nFrom: a@example.com\r\n\r\n");
    assert!(m[0].size > 4000);
    assert!(!m[1].too_large);
    assert_eq!(text(&m[1].raw), "Subject: Small\r\n\r\nok\r\n");
    // Counting only: the header, with the whole size.
    let mut r = MboxReader::new(Cursor::new(big.as_bytes()), 0, 1 << 20, true);
    let first = r.next_message().unwrap().unwrap();
    assert!(!first.too_large);
    assert_eq!(text(&first.raw), "Subject: Big\r\nFrom: a@example.com\r\n\r\n");
    assert_eq!(first.size, m[0].size);
}

#[test]
fn mbox_long_lines_are_read_in_pieces() {
    // A line longer than MAX_LINE that starts like a separator is not one.
    let long = format!("From x Mon Jan  2 10:00:00 2023 {}", "y".repeat(mbox::MAX_LINE * 2));
    let data = format!("From a Mon Jan  2 10:00:00 2023\nSubject: x\n\n{long}\nFrom b Mon Jan  2 10:00:01 2023\nSubject: y\n\nz\n");
    let m = read_all(data.as_bytes(), 1 << 20);
    assert_eq!(m.len(), 2);
    assert!(text(&m[0].raw).ends_with(&format!("{long}\r\n")));
}

#[test]
fn separator_and_header_times() {
    let t = mbox::separator_time(b"From alice@example.com Mon Jan  2 10:00:00 2023").unwrap();
    assert_eq!(t.to_rfc3339(), "2023-01-02T10:00:00+00:00");
    // Takeout's, with a zone.
    let t = mbox::separator_time(b"From 1786123456789012345@xxx Wed Mar 01 12:00:00 +0100 2023").unwrap();
    assert_eq!(t.to_rfc3339(), "2023-03-01T12:00:00+01:00");
    assert!(mbox::separator_time(b"From nobody").is_none());
    let t = mbox::header_time("Wed, 1 Mar 2023 12:00:00 -0500").unwrap();
    assert_eq!(t.to_rfc3339(), "2023-03-01T12:00:00-05:00");
}

fn marks(header: &str) -> Marks {
    Marks::of(&mbox::headers(format!("{header}\r\nSubject: x\r\n\r\n").as_bytes()))
}

#[test]
fn takeout_labels_become_gmail_labels_tags_and_flags() {
    let m = marks("X-Gmail-Labels: Inbox,Important,Opened,Work/Projects,\"Clients, large\",=?UTF-8?Q?Caf=C3=A9?=");
    assert_eq!(m.skip, None);
    assert_eq!(m.flags, vec!["\\Seen"]);
    let labels = m.gmail.clone().unwrap();
    assert_eq!(labels[..3], ["\\Inbox".to_string(), "\\Important".into(), "Work/Projects".into()]);
    assert_eq!(labels[3], "Clients, large");
    assert_eq!(labels[4], crate::imap_utf7::encode("Café"));
    let map = gmail::map_message(&labels, &["\\Seen".to_string()], &m.categories);
    assert_eq!(map.place, Place::Inbox);
    assert_eq!(map.tags, vec!["Work/Projects".to_string(), "Clients, large".into(), "Café".into()]);
    assert_eq!(map.flags, vec!["\\Seen"]);

    // Unread, starred, in a category: archived with the category as a tag.
    let m = marks("X-Gmail-Labels: Inbox,Unread,Starred,Category Promotions");
    assert!(m.flags.is_empty());
    assert_eq!(m.categories, vec!["Promotions"]);
    let map = gmail::map_message(m.gmail.as_ref().unwrap(), &[], &m.categories);
    assert_eq!(map.place, Place::Archive);
    assert_eq!(map.tags, vec!["Promotions".to_string()]);
    assert_eq!(map.flags, vec!["\\Flagged"]);

    let place = |h: &str| {
        let m = marks(h);
        gmail::map_message(m.gmail.as_ref().unwrap(), &[], &m.categories).place
    };
    assert_eq!(place("X-Gmail-Labels: Sent,Opened"), Place::Sent);
    assert_eq!(place("X-Gmail-Labels: Archived"), Place::Archive);
    assert_eq!(place("X-Gmail-Labels: Draft"), Place::Skip);
    assert_eq!(marks("X-Gmail-Labels: Spam,Unread").skip, Some(Skip::SpamTrash));
    assert_eq!(marks("X-Gmail-Labels: Trash,Opened").skip, Some(Skip::SpamTrash));
    assert_eq!(marks("X-Gmail-Labels: Chat").skip, Some(Skip::Chat));
    // No labels: not Gmail's.
    assert_eq!(marks("X-Other: 1").gmail, None);
}

#[test]
fn thunderbird_and_mutt_state() {
    let m = marks("X-Mozilla-Status: 0005\r\nX-Mozilla-Keys: $label1 work                 ");
    assert_eq!(m.flags, vec!["\\Seen", "\\Flagged"]);
    assert_eq!(m.keywords, vec!["$label1".to_string(), "work".into()]);
    assert_eq!(m.gmail, None);
    let m = marks("X-Mozilla-Status: 1002");
    assert_eq!(m.flags, vec!["\\Answered"]);
    assert_eq!(m.keywords, vec!["$Forwarded".to_string()]);
    assert_eq!(marks("X-Mozilla-Status: 0009").skip, Some(Skip::Deleted));
    let m = marks("Status: RO\r\nX-Status: AF");
    assert_eq!(m.flags, vec!["\\Seen", "\\Flagged", "\\Answered"]);
    assert_eq!(marks("Status: O\r\nX-Status: D").skip, Some(Skip::Deleted));
    // Keywords that are not tags (system flags, bad atoms) are left out.
    assert_eq!(marks("X-Keywords: \\Seen, (bad), ok").keywords, vec!["ok".to_string()]);
}

#[test]
fn folder_names_from_paths() {
    assert_eq!(unit_name("Takeout/Mail/All mail Including Spam and Trash.mbox").as_deref(), Some("All mail Including Spam and Trash"));
    assert_eq!(unit_name("Takeout\\Mail\\Inbox.mbox").as_deref(), Some("Inbox"));
    assert_eq!(unit_name("Archive.mbox/mbox").as_deref(), Some("Archive"));
    assert_eq!(unit_name("Local Folders/Work.sbd/Clients").as_deref(), Some("Local Folders/Work/Clients"));
    assert_eq!(unit_name("./Work.mbx").as_deref(), Some("Work"));
    assert_eq!(unit_name("../evil.mbox"), None);
    assert_eq!(unit_name("a/../../evil.mbox"), None);
    assert_eq!(unit_name("/etc/evil.mbox"), None);
    assert_eq!(unit_name("C:\\evil.mbox"), None);
    assert_eq!(unit_name("a\0b"), None);
    assert_eq!(unit_name(".mbox"), None);
}

// ---------------------------------------------------------------------------
// Files: mbox, zip, sniffing
// ---------------------------------------------------------------------------

pub(super) fn takeout_mail(labels: &str, subject: &str, id: &str) -> String {
    format!(
        "From 1786123456789012345@xxx Wed Mar 01 12:00:00 +0000 2023\n\
X-GM-THRID: 1786123456789012345\n\
X-Gmail-Labels: {labels}\n\
From: Carol <carol@example.com>\n\
To: alice@example.com\n\
Subject: {subject}\n\
Date: Wed, 1 Mar 2023 12:00:00 +0000\n\
Message-ID: <{id}@example.com>\n\
\n\
Hello, {subject}.\n\
\n"
    )
}

pub(super) fn plain_mail(status: &str, subject: &str, id: &str) -> String {
    format!(
        "From - Thu Mar 02 09:30:00 2023\n\
X-Mozilla-Status: {status}\n\
From: Dave <dave@example.com>\n\
To: alice@example.com\n\
Subject: {subject}\n\
Date: Thu, 2 Mar 2023 09:30:00 +0000\n\
Message-ID: <{id}@example.com>\n\
\n\
Body of {subject}.\n\
\n"
    )
}

pub(super) fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn write(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn items_of(src: &mut dyn MailSource, from: Position, wanted: &[bool]) -> Vec<Item> {
    let mut out = Vec::new();
    src.read(from, false, wanted, &mut |i| {
        out.push(i);
        true
    })
    .unwrap();
    out
}

fn subject_of(item: &Item) -> String {
    mbox::headers(&item.raw).get("Subject").unwrap_or("").to_string()
}

#[test]
fn files_are_told_apart_by_their_first_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    assert_eq!(sniff(&write(d, "a", plain_mail("0001", "x", "x").as_bytes())).unwrap(), Format::Mbox);
    assert_eq!(sniff(&write(d, "b.eml", b"Received: from x\r\nSubject: y\r\n\r\nz")).unwrap(), Format::Mbox);
    assert_eq!(sniff(&write(d, "c", &zip_of(&[("a.txt", b"x")]))).unwrap(), Format::Zip);
    assert_eq!(sniff(&write(d, "d", b"!BDN\x00\x00rest")).unwrap(), Format::Pst);
    assert!(matches!(sniff(&write(d, "e", b"%PDF-1.7\n")), Err(SourceError::Bad(_))));
    assert_eq!(sniff(&d.join("missing")), Err(SourceError::Gone));
}

#[test]
fn an_mbox_file_reads_from_any_saved_position() {
    let tmp = tempfile::tempdir().unwrap();
    let data = [plain_mail("0001", "First", "f1"), plain_mail("0000", "Second", "f2"), plain_mail("0005", "Third", "f3")].concat();
    let path = write(tmp.path(), "up", data.as_bytes());
    let mut src = MboxSource::file(&path, "Work.mbox", 1 << 20).unwrap();
    assert_eq!(src.units()[0].name, "Work");
    let all = items_of(&mut src, Position::default(), &[true]);
    assert_eq!(all.iter().map(subject_of).collect::<Vec<_>>(), ["First", "Second", "Third"]);
    assert_eq!(all[0].marks.flags, vec!["\\Seen"]);
    assert_eq!(all[2].marks.flags, vec!["\\Seen", "\\Flagged"]);
    // The separator's time (no zone: UTC).
    assert_eq!(all[0].date.unwrap().to_rfc3339(), "2023-03-02T09:30:00+00:00");
    let rest = items_of(&mut src, all[1].at, &[true]);
    assert_eq!(rest.iter().map(subject_of).collect::<Vec<_>>(), ["Second", "Third"]);
    assert_eq!(rest[0], all[1]);
    // Not chosen: nothing.
    assert!(items_of(&mut src, Position::default(), &[false]).is_empty());
    // A file named only "mbox" is a folder named Imported.
    assert_eq!(MboxSource::file(&path, "mbox", 1 << 20).unwrap().units()[0].name, "Imported");
}

#[test]
fn a_zip_archive_is_read_entry_by_entry_without_unsafe_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let takeout = [takeout_mail("Inbox,Opened", "One", "t1"), takeout_mail("Sent", "Two", "t2")].concat();
    let local = plain_mail("0001", "Local", "l1");
    let bytes = zip_of(&[
        ("Takeout/archive_browser.html", b"<html></html>"),
        ("Takeout/Mail/All mail Including Spam and Trash.mbox", takeout.as_bytes()),
        ("Takeout/Mail/user_settings.json", b"{}"),
        ("../evil.mbox", local.as_bytes()),
        ("/abs/evil.mbox", local.as_bytes()),
        ("Thunderbird/Local Folders/Inbox", local.as_bytes()),
        ("Thunderbird/Local Folders/Inbox.msf", b"// <!-- <mdb:mork:z v=\"1.4\"/> -->"),
        ("Thunderbird/Local Folders/README", b"not mail at all"),
    ]);
    let path = write(tmp.path(), "takeout.zip", &bytes);
    let mut src = MboxSource::zip(&path, 1 << 20).unwrap();
    let names: Vec<&str> = src.units().iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["All mail Including Spam and Trash", "Thunderbird/Local Folders/Inbox"]);
    assert_eq!(src.units()[0].bytes, takeout.len() as u64);
    let all = items_of(&mut src, Position::default(), &[true, true]);
    assert_eq!(all.iter().map(subject_of).collect::<Vec<_>>(), ["One", "Two", "Local"]);
    assert_eq!(all[0].marks.gmail.as_deref(), Some(&["\\Inbox".to_string()][..]));
    assert_eq!(all[2].at, Position { unit: 1, offset: 0 });
    // Resumed inside the first entry (unpacked and skipped to the offset).
    let rest = items_of(&mut src, all[1].at, &[true, true]);
    assert_eq!(rest.iter().map(subject_of).collect::<Vec<_>>(), ["Two", "Local"]);
    // Only the second folder.
    let second = items_of(&mut src, Position::default(), &[false, true]);
    assert_eq!(second.iter().map(subject_of).collect::<Vec<_>>(), ["Local"]);
    // What inspecting the file says: Takeout's folder carries labels.
    let (format, units, labelled) = inspect(&path, "takeout.zip", 1 << 20).unwrap();
    assert_eq!((format, units.len(), labelled), (Format::Zip, 2, vec![true, false]));
}

#[test]
fn zip_bombs_and_archives_without_mail_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut huge = String::from("From a Mon Jan  2 10:00:00 2023\nSubject: x\n\n");
    let line = "a".repeat(999) + "\n";
    for _ in 0..4096 {
        huge.push_str(&line);
    }
    let path = write(tmp.path(), "bomb.zip", &zip_of(&[("Takeout/Mail/Inbox.mbox", huge.as_bytes())]));
    match MboxSource::zip(&path, 1 << 20) {
        Err(SourceError::Bad(why)) => assert!(why.contains("zip bomb"), "{why}"),
        other => panic!("{:?}", other.map(|s| s.units().to_vec())),
    }
    let path = write(tmp.path(), "nomail.zip", &zip_of(&[("Takeout/Drive/a.txt", b"hello"), ("photo.jpg", b"\xFF\xD8\xFF")]));
    assert!(matches!(MboxSource::zip(&path, 1 << 20), Err(SourceError::Bad(_))));
    let path = write(tmp.path(), "broken.zip", b"PK\x03\x04 and then nothing");
    assert!(matches!(MboxSource::zip(&path, 1 << 20), Err(SourceError::Bad(_))));
}

// ---------------------------------------------------------------------------
// Outlook
// ---------------------------------------------------------------------------

/// Unix seconds as a FILETIME.
fn filetime(secs: i64) -> u64 {
    ((secs + 11_644_473_600) * 10_000_000) as u64
}

fn multi(items: &[&str]) -> Value {
    let encoded: Vec<Vec<u8>> = items.iter().map(|s| s.encode_utf16().flat_map(u16::to_le_bytes).collect()).collect();
    let mut b = (items.len() as u32).to_le_bytes().to_vec();
    let mut at = 4 + 4 * items.len();
    for e in &encoded {
        b.extend_from_slice(&(at as u32).to_le_bytes());
        at += e.len();
    }
    for e in encoded {
        b.extend(e);
    }
    Value { ty: 0x101F, bytes: b }
}

const DELIVERED: i64 = 1_709_287_200; // 2024-03-01 10:00:00 UTC

fn note(subject: &str, read: bool, extra: Vec<(u16, Value)>) -> MessageSpec {
    use craft_pst::test_writer::{time, unicode};
    let mut all = vec![
        (0x0C1A, unicode("Alice")),
        (0x5D01, unicode("alice@example.com")),
        (0x0039, time(filetime(DELIVERED - 60))),
        (0x1035, unicode(&format!("<{}@example.com>", subject.to_lowercase().replace(' ', "-")))),
    ];
    all.retain(|(id, _)| !extra.iter().any(|(e, _)| e == id));
    all.extend(extra);
    MessageSpec {
        class: "IPM.Note".into(),
        subject: subject.into(),
        body: format!("Text of {subject}."),
        read,
        delivered: filetime(DELIVERED),
        extra: all,
        recipients: vec![("Bob".into(), "bob@example.com".into(), 1)],
        ..Default::default()
    }
}

fn folder(name: &str, class: &str, messages: Vec<MessageSpec>, children: Vec<FolderSpec>) -> FolderSpec {
    FolderSpec { name: name.into(), class: Some(class.into()), messages, children }
}

pub(super) fn outlook_file() -> Vec<u8> {
    use craft_pst::test_writer::{int32, unicode};
    let inner = MessageSpec {
        class: "IPM.Note".into(),
        subject: "Earlier note".into(),
        body: "The note before.".into(),
        read: true,
        extra: vec![(0x0C1A, unicode("Carol")), (0x5D01, unicode("carol@example.com"))],
        ..Default::default()
    };
    let mut plan = note("Quarterly plan", true, vec![(0x1090, int32(2)), (0x1081, int32(102)), (0x8000, multi(&["Work", "Q1"]))]);
    plan.attachments = vec![
        AttachSpec::File { name: "plan.txt".into(), mime: "text/plain".into(), data: b"numbers and more numbers".to_vec() },
        AttachSpec::Message(Box::new(inner)),
    ];
    let headers = "Received: from mx.example.com\r\nFrom: Dave <dave@example.com>\r\nTo: alice@example.com\r\nSubject: Hello from Dave\r\nMessage-ID: <hello@example.com>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=us-ascii\r\n\r\n";
    let hello = note("Hello", false, vec![(0x007D, unicode(headers))]);
    let mut meeting = note("Team lunch", true, Vec::new());
    meeting.class = "IPM.Appointment".into();
    let unsent = note("Not sent yet", true, vec![(0x0E07, int32(0x08))]);
    let spec = FileSpec {
        layout: Layout::new(craft_pst::Format::Unicode, craft_pst::Encryption::Permute),
        password: None,
        password_ansi: false,
        name: "Personal Folders".into(),
        folders: vec![
            folder("Inbox", "IPF.Note", vec![plan, hello, meeting], vec![folder("Projects", "IPF.Note", vec![note("Roadmap", true, Vec::new())], Vec::new())]),
            folder("Sent Items", "IPF.Note", vec![note("Reply sent", true, Vec::new())], Vec::new()),
            folder("Outbox", "IPF.Note", vec![unsent], Vec::new()),
            folder("Deleted Items", "IPF.Note", vec![note("Old news", true, Vec::new())], Vec::new()),
            folder("Calendar", "IPF.Appointment", Vec::new(), Vec::new()),
        ],
        named: Vec::new(),
        named_strings: vec![(craft_pst::PS_PUBLIC_STRINGS, "Keywords".into())],
    };
    build(&spec)
}

/// The header block of a message.
fn head(raw: &[u8]) -> String {
    let t = text(raw);
    t.split("\r\n\r\n").next().unwrap_or_default().to_string()
}

#[test]
fn an_outlook_file_gives_its_mail_folders_and_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), "outlook.pst", &outlook_file());
    assert_eq!(sniff(&path).unwrap(), Format::Pst);
    let mut src = PstSource::open(&path, 1 << 20).unwrap();
    let units: Vec<(String, Option<String>, Option<u32>)> = src.units().iter().map(|u| (u.name.clone(), u.special.clone(), u.messages)).collect();
    assert!(units.contains(&("Inbox".into(), None, Some(3))), "{units:?}");
    assert!(units.contains(&("Inbox/Projects".into(), None, Some(1))), "{units:?}");
    assert!(units.contains(&("Sent Items".into(), None, Some(1))), "{units:?}");
    assert!(units.contains(&("Outbox".into(), Some("\\Drafts".into()), Some(1))), "{units:?}");
    assert!(units.contains(&("Deleted Items".into(), Some("\\Trash".into()), Some(1))), "{units:?}");
    assert!(!units.iter().any(|u| u.0 == "Calendar"), "{units:?}");

    let n = src.units().len();
    let all = items_of(&mut src, Position::default(), &vec![true; n]);
    let inbox = src.units().iter().position(|u| u.name == "Inbox").unwrap() as u32;
    let in_inbox: Vec<&Item> = all.iter().filter(|i| i.at.unit == inbox).collect();
    assert_eq!(in_inbox.len(), 3);

    // Made from its properties: addresses, subject, date, id, the body and
    // the attachments (a file and a message).
    let plan = in_inbox[0];
    assert_eq!(plan.unreadable, None);
    let h = head(&plan.raw);
    assert!(h.lines().any(|l| l.starts_with("From:") && l.contains("alice@example.com")), "{h}");
    assert!(h.lines().any(|l| l.starts_with("To:") && l.contains("bob@example.com")), "{h}");
    assert!(h.contains("Subject: Quarterly plan"), "{h}");
    assert!(h.contains("Message-ID: <quarterly-plan@example.com>"), "{h}");
    assert!(h.contains("Date: "), "{h}");
    let all_text = text(&plan.raw);
    assert!(all_text.contains("multipart/mixed"));
    assert!(all_text.contains("Text of Quarterly plan."));
    assert!(all_text.contains("plan.txt"));
    assert!(all_text.contains("message/rfc822"));
    assert!(all_text.contains("Subject: Earlier note"));
    assert!(all_text.contains("carol@example.com"));
    assert_eq!(plan.marks.flags, vec!["\\Seen", "\\Flagged", "\\Answered"]);
    assert_eq!(plan.tags, vec!["Work".to_string(), "Q1".into()]);
    assert_eq!(plan.date.unwrap().timestamp(), DELIVERED);
    assert_eq!(plan.size, plan.raw.len() as u64);

    // The internet headers Outlook kept: theirs, with the new body's Content-Type only.
    let hello = in_inbox[1];
    let h = head(&hello.raw);
    assert!(h.starts_with("Received: from mx.example.com"), "{h}");
    assert!(h.contains("Subject: Hello from Dave"), "{h}");
    assert_eq!(h.matches("Content-Type:").count(), 1, "{h}");
    assert!(!h.contains("us-ascii"), "{h}");
    assert!(h.matches("MIME-Version:").count() <= 1, "{h}");
    assert!(hello.marks.flags.is_empty());

    // Not mail; an unsent draft.
    assert_eq!(in_inbox[2].skip(), Some(Skip::NotMail));
    let outbox = src.units().iter().position(|u| u.name == "Outbox").unwrap() as u32;
    let unsent: Vec<&Item> = all.iter().filter(|i| i.at.unit == outbox).collect();
    assert_eq!(unsent[0].skip(), Some(Skip::Draft));

    // Resumed at an item.
    let rest = items_of(&mut src, Position { unit: inbox, offset: 1 }, &vec![true; n]);
    assert_eq!(rest[0], *in_inbox[1]);
    // Counting only: sizes from the listing, nothing built.
    let mut counted = Vec::new();
    src.read(Position::default(), true, &vec![true; n], &mut |i| {
        counted.push(i);
        true
    })
    .unwrap();
    assert_eq!(counted.len(), all.len());
    assert!(counted.iter().all(|i| i.raw.is_empty()));
}

#[test]
fn an_outlook_message_id_cannot_add_header_fields() {
    use craft_pst::test_writer::unicode;
    let tmp = tempfile::tempdir().unwrap();
    let odd = note("Odd ids", true, vec![(0x1035, unicode("<odd@example.com>\r\nBcc: eve@example.com")), (0x1039, unicode("<a@example.com>\n\tX-Injected: yes"))]);
    let spec = FileSpec {
        layout: Layout::new(craft_pst::Format::Unicode, craft_pst::Encryption::Permute),
        password: None,
        password_ansi: false,
        name: "Personal Folders".into(),
        folders: vec![folder("Inbox", "IPF.Note", vec![odd], Vec::new())],
        named: Vec::new(),
        named_strings: Vec::new(),
    };
    let path = write(tmp.path(), "odd.pst", &build(&spec));
    let mut src = PstSource::open(&path, 1 << 20).unwrap();
    let n = src.units().len();
    let all = items_of(&mut src, Position::default(), &vec![true; n]);
    let h = head(&all[0].raw);
    assert!(h.lines().any(|l| l == "Message-ID: <odd@example.com>Bcc: eve@example.com"), "{h}");
    assert!(!h.lines().any(|l| l.starts_with("Bcc:") || l.starts_with("X-Injected:")), "{h}");
}

#[test]
fn a_damaged_outlook_file_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut bytes = outlook_file();
    bytes.truncate(600);
    let path = write(tmp.path(), "cut.pst", &bytes);
    assert!(matches!(PstSource::open(&path, 1 << 20), Err(SourceError::Bad(_))));
}

// ---------------------------------------------------------------------------
// Uploads
// ---------------------------------------------------------------------------

fn chunk(bytes: &[u8]) -> futures::stream::Iter<std::vec::IntoIter<Result<axum::body::Bytes, std::io::Error>>> {
    futures::stream::iter(vec![Ok(axum::body::Bytes::copy_from_slice(bytes))])
}

#[tokio::test]
async fn uploads_resume_where_they_stand() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("u");
    let u = uploads::create(&dir, "takeout.zip", 10, 100).await.unwrap();
    assert!(uploads::valid_id(&u.id));
    assert_eq!((u.received, u.complete), (0, false));
    // Not where it stands.
    assert_eq!(uploads::append(&dir, &u.id, 4, chunk(b"abcd")).await, Err(uploads::UploadError::Offset(0)));
    let u1 = uploads::append(&dir, &u.id, 0, chunk(b"abcd")).await.unwrap();
    assert_eq!((u1.received, u1.complete), (4, false));
    // More than announced: refused, and what arrived of it is not kept.
    assert_eq!(uploads::append(&dir, &u.id, 4, chunk(b"efghijklmn")).await, Err(uploads::UploadError::TooLarge));
    assert_eq!(uploads::get(&dir, &u.id).await.unwrap().received, 4);
    let done = uploads::append(&dir, &u.id, 4, chunk(b"efghij")).await.unwrap();
    assert_eq!((done.received, done.complete), (10, true));
    let path = uploads::path_of(tmp.path(), None, USER, &SourceRef::Upload { id: u.id.clone() }).unwrap();
    assert!(path.ends_with(format!("{USER}/mail-import/uploads/{}", u.id)));
    assert_eq!(std::fs::read(dir.join("uploads").join(&u.id)).unwrap(), b"abcdefghij");
    assert_eq!(uploads::list(&dir).await.len(), 1);
    // Unused and old: swept; in use: kept.
    let used = [u.id.clone()].into_iter().collect();
    assert_eq!(uploads::sweep(&dir, &used, 100 + uploads::KEEP_UNUSED).await, 0);
    assert_eq!(uploads::sweep(&dir, &Default::default(), 100 + uploads::KEEP_UNUSED).await, 1);
    assert!(uploads::list(&dir).await.is_empty());
    // Bad ids and names.
    assert!(uploads::get(&dir, "../x").await.is_none());
    assert!(!uploads::valid_name("../x") && !uploads::valid_name(".hidden") && uploads::valid_name("outlook.pst"));
    assert_eq!(uploads::create(&dir, "x", 0, 1).await, Err(uploads::UploadError::TooLarge));
    assert_eq!(uploads::create(&dir, "x", uploads::MAX_UPLOAD + 1, 1).await, Err(uploads::UploadError::TooLarge));
}

type Fed = std::pin::Pin<Box<dyn futures::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send>>;

/// A request body fed piece by piece (a stalled chunk: nothing sent until told).
fn fed() -> (tokio::sync::mpsc::UnboundedSender<Result<axum::body::Bytes, std::io::Error>>, Fed) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (tx, Box::pin(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|i| (i, rx)) })))
}

#[tokio::test]
async fn one_chunk_of_an_upload_at_a_time_and_a_broken_one_leaves_no_trace() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("u");
    let u = uploads::create(&dir, "mail.mbox", 10, 100).await.unwrap();
    // A chunk stalls after 3 bytes (its request not given up yet).
    let (tx, body) = fed();
    let (d, id) = (dir.clone(), u.id.clone());
    let stalled = tokio::spawn(async move { uploads::append(&d, &id, 0, body).await });
    tx.send(Ok(axum::body::Bytes::from_static(b"abc"))).unwrap();
    while uploads::get(&dir, &u.id).await.unwrap().received < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The browser gave up on it and goes on from what the server shows: refused while the first still writes.
    assert_eq!(uploads::append(&dir, &u.id, 3, chunk(b"defghij")).await, Err(uploads::UploadError::Busy(3)));
    assert_eq!(uploads::append(&dir, &u.id, 0, chunk(b"abcdefghij")).await, Err(uploads::UploadError::Busy(3)));
    // The first breaks off: its bytes go, and the upload stands where it began.
    tx.send(Err(std::io::Error::other("connection reset"))).unwrap();
    assert!(matches!(stalled.await.unwrap(), Err(uploads::UploadError::Body(_))));
    assert_eq!(uploads::get(&dir, &u.id).await.unwrap().received, 0);
    assert_eq!(uploads::append(&dir, &u.id, 3, chunk(b"defghij")).await, Err(uploads::UploadError::Offset(0)));
    let done = uploads::append(&dir, &u.id, 0, chunk(b"abcdefghij")).await.unwrap();
    assert!(done.complete);
    assert_eq!(std::fs::read(dir.join("uploads").join(&u.id)).unwrap(), b"abcdefghij");
    // A finished file of another length than announced is not complete.
    std::fs::write(dir.join("uploads").join(&u.id), b"abc").unwrap();
    assert!(!uploads::get(&dir, &u.id).await.unwrap().complete);
}

#[tokio::test]
async fn uploads_must_fit_on_the_disk_with_what_others_still_bring() {
    const GB: u64 = 1 << 30;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("u");
    let free = |n: u64| move |_: &std::path::Path| Some(n);
    // 10 GB free: a 7 GB upload fits (2 GB margin), a second 7 GB one does not while the first has to arrive.
    let a = uploads::create_with(&dir, "a.zip", 7 * GB, 1, free(10 * GB)).await.unwrap();
    assert_eq!(uploads::create_with(&dir, "b.zip", 7 * GB, 1, free(10 * GB)).await, Err(uploads::UploadError::NoRoom(3 * GB)));
    assert!(uploads::create_with(&dir, "c.zip", GB, 1, free(10 * GB)).await.is_ok());
    // The disk filled meanwhile: the next chunk is refused, nothing written.
    assert_eq!(uploads::append_with(&dir, &a.id, 0, chunk(b"abcd"), free(GB)).await, Err(uploads::UploadError::NoRoom(GB)));
    assert_eq!(uploads::get(&dir, &a.id).await.unwrap().received, 0);
    assert_eq!(uploads::append_with(&dir, &a.id, 0, chunk(b"abcd"), free(10 * GB)).await.unwrap().received, 4);
}

// ---------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------

struct T {
    _tmp: tempfile::TempDir,
    env: Env,
    local: Arc<MockImapClient>,
}

fn creds() -> ImapCredentials {
    ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "alice@here.example".into(), password: "pw".into() }
}

async fn setup_with(local: MockImapClient, login: bool, max: u32) -> T {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let local = Arc::new(local);
    let mut svc = service_with(Arc::clone(&db), FakeRemote::new(), None, local.clone());
    svc.max_message_bytes = max;
    if login {
        svc.note_session(USER, creds());
    }
    let env = Env { svc: Arc::new(svc), data_dir: tmp.path().to_path_buf(), files_dir: None };
    T { _tmp: tmp, env, local }
}

async fn setup() -> T {
    setup_with(MockImapClient::new(), true, 1 << 20).await
}

impl T {
    async fn q<V: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> db::DbResult<V> + Send + 'static) -> V {
        db::pool::with_user_db(&self.env.svc.db, USER, f).await.unwrap()
    }

    /// Put a file in the user's server directory and plan an import of it.
    async fn start(&self, name: &str, bytes: &[u8], dry_run: bool, choices: &[(&str, bool)]) -> String {
        let dir = self.env.dir(USER).unwrap().join("server");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
        let source = SourceRef::Server { name: name.into() };
        let path = self.env.path(USER, &source).unwrap();
        let (format, units, labelled) = inspect(&path, name, self.env.svc.max_message_bytes as usize).unwrap();
        let login = self.env.svc.local_login(USER);
        let here = here(&self.env.svc, login.as_ref()).await;
        let choices: HashMap<String, bool> = choices.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        let folders = plan_folders(&units, &labelled, &here, None, &choices);
        let plan = Plan {
            source,
            name: name.into(),
            format,
            dry_run,
            prefix: None,
            folders,
            pos: Position::default(),
            counts: Counts::default(),
            bytes_total: 0,
            bytes_done: 0,
            check_first: false,
        };
        self.q(move |c| create(c, &plan)).await
    }

    async fn run(&self, id: &str) -> Outcome {
        run_once(&self.env, USER, id, &AtomicBool::new(false)).await
    }

    async fn job(&self, id: &str) -> JobView {
        let id = id.to_string();
        self.q(move |c| Ok(view(&jobs::get_job(c, &id)?.unwrap()).unwrap())).await
    }

    async fn plan(&self, id: &str) -> Plan {
        let id = id.to_string();
        self.q(move |c| Ok(serde_json::from_str::<Plan>(&jobs::get_job(c, &id)?.unwrap().plan).unwrap())).await
    }

    async fn set_plan(&self, id: &str, plan: Plan) {
        let (id, json) = (id.to_string(), serde_json::to_string(&plan).unwrap());
        self.q(move |c| {
            jobs::save_plan(c, &id, &json)?;
            jobs::set_state(c, &id, jobs::state::RUNNING, None)
        })
        .await;
    }

    /// What was stored here: (folder, message, flags, date).
    fn appended(&self) -> Vec<(String, String, Vec<String>, Option<String>)> {
        self.local.appended_dated.lock().unwrap().iter().map(|(f, m, fl, d)| (f.clone(), text(m), fl.clone(), d.clone())).collect()
    }

    fn stored(&self, subject: &str) -> Vec<(String, Vec<String>)> {
        self.appended().into_iter().filter(|(_, m, _, _)| m.contains(&format!("Subject: {subject}\r\n"))).map(|(f, _, fl, _)| (f, fl)).collect()
    }

    fn one(&self, subject: &str) -> (String, Vec<String>) {
        let s = self.stored(subject);
        assert_eq!(s.len(), 1, "{subject} stored {} times", s.len());
        s.into_iter().next().unwrap()
    }
}

pub(super) fn takeout_file() -> String {
    [
        takeout_mail("Inbox,Opened,Work", "In the inbox", "a"),
        takeout_mail("Sent,Opened", "Sent by me", "b"),
        takeout_mail("Archived,Unread,Category Updates", "Archived update", "c"),
        takeout_mail("Inbox,Opened,Category Promotions", "A promotion", "d"),
        takeout_mail("Spam,Unread", "Spam", "e"),
        takeout_mail("Trash,Opened", "Thrown away", "f"),
        takeout_mail("Draft", "Unfinished", "g"),
        takeout_mail("Chat", "A chat", "h"),
        // The same message twice in the file.
        takeout_mail("Inbox,Opened,Work", "In the inbox", "a"),
    ]
    .concat()
}

#[tokio::test]
async fn a_takeout_mbox_is_placed_like_the_gmail_import() {
    let t = setup().await;
    let id = t.start("All mail Including Spam and Trash.mbox", takeout_file().as_bytes(), false, &[]).await;
    let job = t.job(&id).await;
    assert_eq!(job.folders.len(), 1);
    assert!(job.folders[0].labels && job.folders[0].chosen);
    assert_eq!(t.run(&id).await, Outcome::Done);

    let (folder, flags) = t.one("In the inbox");
    assert_eq!(folder, "INBOX");
    assert!(flags.contains(&"\\Seen".to_string()));
    // The Work label as a tag (a keyword here).
    assert!(flags.iter().any(|f| !f.starts_with('\\')), "{flags:?}");
    assert_eq!(t.one("Sent by me").0, "Sent");
    let (folder, flags) = t.one("Archived update");
    assert_eq!(folder, "Archive");
    assert!(!flags.contains(&"\\Seen".to_string()));
    assert!(flags.iter().any(|f| !f.starts_with('\\')), "{flags:?}");
    assert_eq!(t.one("A promotion").0, "Archive");
    for gone in ["Spam", "Thrown away", "Unfinished", "A chat"] {
        assert!(t.stored(gone).is_empty(), "{gone}");
    }
    // Stored with the arrival time and the import's own id.
    let (_, msg, _, date) = t.appended().into_iter().next().unwrap();
    assert!(msg.starts_with(&format!("{IMPORT_ID_HEADER}: ")));
    assert_eq!(date.as_deref(), Some("\"01-Mar-2023 12:00:00 +0000\""));

    let job = t.job(&id).await;
    assert_eq!(job.state, jobs::state::DONE);
    let c = &job.counts;
    assert_eq!((c.imported, c.already_here, c.spam_trash, c.drafts, c.chats, c.failed), (4, 1, 2, 1, 1, 0));
    assert_eq!(job.processed, 9);
    assert_eq!(job.bytes_done, job.bytes_total);
}

#[tokio::test]
async fn a_thunderbird_folder_goes_to_a_folder_of_its_name() {
    let t = setup().await;
    let file = [plain_mail("0001", "Read one", "p1"), plain_mail("0004", "Flagged one", "p2"), plain_mail("0009", "Deleted one", "p3")].concat();
    let id = t.start("Projects.mbox", file.as_bytes(), false, &[]).await;
    let job = t.job(&id).await;
    assert_eq!((job.folders[0].target.as_deref(), job.folders[0].new_here, job.folders[0].labels), (Some("Projects"), true, false));
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.one("Read one"), ("Projects".to_string(), vec!["\\Seen".to_string()]));
    assert_eq!(t.one("Flagged one").1, vec!["\\Flagged".to_string()]);
    assert!(t.stored("Deleted one").is_empty());
    let c = t.job(&id).await.counts;
    assert_eq!((c.imported, c.deleted), (2, 1));
}

#[tokio::test]
async fn duplicates_and_deleted_mail_are_not_imported() {
    let t = setup().await;
    let file = [plain_mail("0001", "Here already", "dup"), plain_mail("0001", "Deleted here", "gone"), plain_mail("0001", "New", "new")].concat();
    // A copy of the first in the mailbox's cache; the second deleted here on purpose.
    let date = db::messages::parse_date_epoch("Thu, 2 Mar 2023 09:30:00 +0000");
    t.q(move |c| {
        db::folders::upsert_folder(c, db::folders::UpsertFolderParams { name: "Archive", delimiter: Some("/"), parent: None, flags_csv: "\\Archive", is_subscribed: true, total_count: 1, unread_count: 0, uid_validity: 1, highest_modseq: 0 })?;
        db::messages::upsert_message(
            c,
            "Archive",
            5,
            db::messages::UpsertMessageParams { message_id: Some("<dup@example.com>"), in_reply_to: None, references_header: None, subject: "Here already", from_address: "dave@example.com", from_name: "Dave", to_json: "[]", cc_json: "[]", date: "", date_epoch: date, flags_csv: "", size: 300, has_attachments: false, snippet: "", reaction: None },
        )?;
        c.execute(
            "INSERT INTO fetch_tombstones (message_key, folder, from_address, date_epoch, size, origin, deleted_at) VALUES ('<gone@example.com>', 'INBOX', 'dave@example.com', ?1, 300, 'user', 1)",
            rusqlite::params![date],
        )?;
        Ok(())
    })
    .await;
    let id = t.start("Inbox.mbox", file.as_bytes(), false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert!(t.stored("Here already").is_empty());
    assert!(t.stored("Deleted here").is_empty());
    assert_eq!(t.one("New").0, "INBOX");
    let c = t.job(&id).await.counts;
    assert_eq!((c.imported, c.already_here, c.deleted_here), (1, 1, 1));
}

#[tokio::test]
async fn a_dry_run_counts_and_stores_nothing() {
    let t = setup().await;
    let id = t.start("All mail.mbox", takeout_file().as_bytes(), true, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert!(t.appended().is_empty());
    let c = t.job(&id).await.counts;
    // Without the duplicate checks (no lookups here): the repeated one counts too.
    assert_eq!((c.imported, c.spam_trash, c.drafts, c.chats), (5, 2, 1, 1));
}

#[tokio::test]
async fn stop_and_resume() {
    let t = setup().await;
    let file = [plain_mail("0001", "One", "s1"), plain_mail("0001", "Two", "s2"), plain_mail("0001", "Three", "s3")].concat();
    let id = t.start("Inbox.mbox", file.as_bytes(), false, &[]).await;
    // Stopped before the first message.
    assert_eq!(run_once(&t.env, USER, &id, &AtomicBool::new(true)).await, Outcome::Stopped);
    assert_eq!(t.job(&id).await.state, jobs::state::CANCELLED);
    assert!(t.appended().is_empty());
    // Resumed: from where it stood.
    let mut plan = t.plan(&id).await;
    assert_eq!(plan.pos, Position::default());
    let second = file.find("Subject: Two").and_then(|i| file[..i].rfind("From - ")).unwrap();
    plan.pos = Position { unit: 0, offset: second as u64 };
    t.set_plan(&id, plan).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert!(t.stored("One").is_empty());
    t.one("Two");
    t.one("Three");
    // Done: a further run does nothing.
    assert_eq!(t.run(&id).await, Outcome::Stopped);
    assert_eq!(t.appended().len(), 2);
}

#[tokio::test]
async fn a_restart_does_not_store_a_message_twice() {
    let t = setup().await;
    let file = [plain_mail("0001", "One", "r1"), plain_mail("0001", "Two", "r2")].concat();
    let id = t.start("Inbox.mbox", file.as_bytes(), false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.appended().len(), 2);
    // As if the server stopped after storing Two but before saving the position.
    let mut plan = t.plan(&id).await;
    let at = file.rfind("From - ").unwrap() as u64;
    plan.pos = Position { unit: 0, offset: at };
    plan.check_first = true;
    plan.counts = Counts::default();
    t.set_plan(&id, plan).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.appended().len(), 2);
    assert_eq!(t.job(&id).await.counts.imported, 1);
}

#[tokio::test]
async fn a_restart_between_folders_looks_for_what_the_cut_run_stored() {
    let t = setup().await;
    // No Message-ID: only the import's own header can find them.
    let mail = |s: &str| format!("From - Thu Mar 02 09:30:00 2023\nFrom: Dave <dave@example.com>\nSubject: {s}\n\nBody of {s}.\n\n");
    let (a, b) = (mail("First"), [mail("Second"), mail("Third")].concat());
    let bytes = zip_of(&[("Mail/Inbox.mbox", a.as_bytes()), ("Mail/Work.mbox", b.as_bytes())]);
    let id = t.start("mail.zip", &bytes, false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.appended().len(), 3);
    // As if the server stopped after storing Second and Third, the position
    // saved at the end of the first folder (before the next one's first message).
    let mut plan = t.plan(&id).await;
    plan.pos = Position { unit: 0, offset: a.len() as u64 };
    plan.check_first = true;
    plan.counts = Counts::default();
    t.set_plan(&id, plan).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.appended().len(), 3);
    assert_eq!(t.job(&id).await.counts.imported, 2);
    assert!(!t.plan(&id).await.check_first);
}

#[tokio::test]
async fn reading_ahead_is_bounded_by_bytes_and_large_messages_still_go_through() {
    // In tests the reader may hold 4 KB ahead: these messages need many turns, one alone more than all of it.
    let t = setup().await;
    let file: String = (0..12).map(|i| plain_mail("0001", &format!("Big {i}"), &format!("b{i}")).replace("Body of", &"x".repeat(if i == 5 { 6000 } else { 1500 }))).collect();
    let id = t.start("Inbox.mbox", file.as_bytes(), false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.appended().len(), 12);
    assert_eq!(t.job(&id).await.counts.imported, 12);
}

#[tokio::test]
async fn without_a_login_the_job_waits() {
    let t = setup_with(MockImapClient::new(), false, 1 << 20).await;
    let id = t.start("Inbox.mbox", plain_mail("0001", "One", "w1").as_bytes(), false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::NeedsLogin);
    let job = t.job(&id).await;
    assert_eq!((job.state.as_str(), job.error.as_deref()), (jobs::state::RUNNING, Some(WAITING_FOR_LOGIN)));
    assert!(t.appended().is_empty());
}

#[tokio::test]
async fn refused_and_oversized_messages_are_counted_and_the_import_goes_on() {
    let local = MockImapClient::new();
    local.refuse_appends_containing("Subject: Refused");
    let t = setup_with(local, true, 2000).await;
    let big = format!("From - Thu Mar 02 09:30:00 2023\nSubject: Huge\nMessage-ID: <huge@example.com>\n\n{}\n\n", "z".repeat(3000));
    let file = [plain_mail("0001", "Refused", "x1"), big, plain_mail("0001", "Fine", "x2")].concat();
    let id = t.start("Inbox.mbox", file.as_bytes(), false, &[]).await;
    assert_eq!(t.run(&id).await, Outcome::Done);
    t.one("Fine");
    let job = t.job(&id).await;
    assert_eq!((job.counts.imported, job.counts.failed, job.counts.too_large), (1, 1, 1));
    assert_eq!(job.failures.len(), 1);
    assert_eq!(job.failures[0].folder, "Inbox");
    // Never message content in the failures.
    assert!(!job.failures[0].error.contains("Subject"));
}

#[tokio::test]
async fn a_takeout_zip_and_its_upload_are_cleaned_up_when_done() {
    let t = setup().await;
    let bytes = zip_of(&[("Takeout/Mail/All mail Including Spam and Trash.mbox", takeout_file().as_bytes())]);
    let dir = t.env.dir(USER).unwrap();
    let u = uploads::create(&dir, "takeout.zip", bytes.len() as u64, 1).await.unwrap();
    uploads::append(&dir, &u.id, 0, chunk(&bytes)).await.unwrap();
    let source = SourceRef::Upload { id: u.id.clone() };
    let path = t.env.path(USER, &source).unwrap();
    let (format, units, labelled) = inspect(&path, "takeout.zip", 1 << 20).unwrap();
    assert_eq!(format, Format::Zip);
    let here = here(&t.env.svc, Some(&creds())).await;
    let folders = plan_folders(&units, &labelled, &here, None, &HashMap::new());
    let plan = Plan { source, name: "takeout.zip".into(), format, dry_run: false, prefix: None, folders, pos: Position::default(), counts: Counts::default(), bytes_total: 0, bytes_done: 0, check_first: false };
    let id = t.q(move |c| create(c, &plan)).await;
    assert_eq!(t.q(uploads_in_use).await.len(), 1);
    assert_eq!(t.run(&id).await, Outcome::Done);
    assert_eq!(t.one("In the inbox").0, "INBOX");
    assert_eq!(t.job(&id).await.counts.imported, 4);
    assert!(uploads::get(&dir, &u.id).await.is_none());
    assert!(t.q(uploads_in_use).await.is_empty());
}

#[tokio::test]
async fn an_import_left_unfinished_keeps_its_upload_a_week_then_the_sweep_takes_it() {
    let t = setup().await;
    let bytes = plain_mail("0001", "Kept a while", "k1");
    let dir = t.env.dir(USER).unwrap();
    let u = uploads::create(&dir, "Inbox.mbox", bytes.len() as u64, 1).await.unwrap();
    uploads::append(&dir, &u.id, 0, chunk(bytes.as_bytes())).await.unwrap();
    let source = SourceRef::Upload { id: u.id.clone() };
    let plan = Plan { source, name: "Inbox.mbox".into(), format: Format::Mbox, dry_run: true, prefix: None, folders: Vec::new(), pos: Position::default(), counts: Counts::default(), bytes_total: 0, bytes_done: 0, check_first: false };
    let id = t.q(move |c| create(c, &plan)).await;
    // Running: kept however old.
    let i = id.clone();
    t.q(move |c| c.execute("UPDATE tag_jobs SET updated_at = '2000-01-01T00:00:00Z' WHERE id = ?1", [&i]).map(|_| ()).map_err(db::DbError::from)).await;
    assert_eq!(t.q(uploads_in_use).await.len(), 1);
    // A dry run that ended (or a failed import): kept while recent, let go after a week.
    let i = id.clone();
    t.q(move |c| jobs::set_state(c, &i, jobs::state::DONE, None)).await;
    assert_eq!(t.q(uploads_in_use).await.len(), 1);
    let i = id.clone();
    t.q(move |c| c.execute("UPDATE tag_jobs SET updated_at = '2000-01-01T00:00:00Z' WHERE id = ?1", [&i]).map(|_| ()).map_err(db::DbError::from)).await;
    assert!(t.q(uploads_in_use).await.is_empty());
    // The periodic sweep goes through every user (no visit to Import needed).
    assert_eq!(sweep_users(&t.env, crate::fetch::now() + uploads::KEEP_UNUSED).await, 1);
    assert!(uploads::get(&dir, &u.id).await.is_none());
}

#[tokio::test]
async fn an_outlook_file_is_imported_with_its_folders() {
    let t = setup().await;
    let id = t.start("outlook.pst", &outlook_file(), false, &[]).await;
    let job = t.job(&id).await;
    let chosen: Vec<(&str, bool)> = job.folders.iter().map(|f| (f.name.as_str(), f.chosen)).collect();
    assert!(chosen.contains(&("Inbox", true)), "{chosen:?}");
    assert!(chosen.contains(&("Inbox/Projects", true)), "{chosen:?}");
    assert!(chosen.contains(&("Sent Items", true)), "{chosen:?}");
    assert!(chosen.contains(&("Deleted Items", false)), "{chosen:?}");
    assert!(chosen.contains(&("Outbox", false)), "{chosen:?}");
    // The total from the file's counts.
    assert_eq!(job.total, 3 + 1 + 1);
    assert_eq!(t.run(&id).await, Outcome::Done);

    let (folder, flags) = t.one("Quarterly plan");
    assert_eq!(folder, "INBOX");
    for f in ["\\Seen", "\\Flagged", "\\Answered"] {
        assert!(flags.contains(&f.to_string()), "{flags:?}");
    }
    // The two categories as tags.
    assert_eq!(flags.iter().filter(|f| !f.starts_with('\\')).count(), 2, "{flags:?}");
    assert_eq!(t.one("Hello from Dave").0, "INBOX");
    assert!(t.one("Roadmap").0.contains("Projects"));
    assert_eq!(t.one("Reply sent").0, "Sent");
    assert!(t.stored("Old news").is_empty());
    assert!(t.stored("Not sent yet").is_empty());
    let c = t.job(&id).await.counts;
    assert_eq!((c.imported, c.not_mail, c.failed), (4, 1, 0));
}
