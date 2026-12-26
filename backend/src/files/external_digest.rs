//! The daily mail to people outside Rave about new files (docs/files.md,
//! "People outside Rave"). Once a day, at `FILES_EXTERNAL_DIGEST_HOUR` (03:00
//! by default) in the sharer's time zone, each person who has it on gets one
//! mail per sharer listing the files added to that sharer's shares with them
//! since the last such mail (or their last sign-in, or the share, whichever
//! is latest) that they have not marked seen or downloaded. Nothing new: no
//! mail. The mail goes out as the sharer's own (`routes::files_external_digest`).
//!
//! The state is in the server database: `external_users.digest_off_at`
//! (the person's switch, on unless set) and
//! `external_user_inviters.digest_sent_at` (per sharer, the last mail).
//! The link in the mail that turns it off carries an HMAC of the account id
//! under a server key ([`off_token`]): it can only turn this off, only for
//! that account.

use chrono::{DateTime, NaiveDateTime, Timelike, Utc};
use hmac::{KeyInit, Mac, SimpleHmac};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::Sha256;

use super::external::{self as ext, ExternalUser};
use super::sharing::{self as sh, Share};
use crate::db::{DbContext, DbError};

/// How many files of a share the mail names; then "and N more".
pub const MAX_LISTED: usize = 20;

/// The hour (local, 0–23) unless `FILES_EXTERNAL_DIGEST_HOUR` says otherwise.
pub const DEFAULT_HOUR: u32 = 3;

/// The key file under the data directory that signs the links that turn the
/// mail off.
pub const KEY_FILE: &str = "files_external_digest.key";

/// Whether the person wants the daily mail (on unless turned off).
pub fn is_on(conn: &Connection, id: &str) -> Result<Option<bool>, DbError> {
    conn.query_row("SELECT digest_off_at IS NULL FROM external_users WHERE id = ?1", [id], |r| r.get(0)).optional().context("external digest")
}

/// Turn the person's daily mail on or off. Whether it changed (false when
/// already so, or no such account).
pub fn set_on(conn: &Connection, id: &str, on: bool, now: i64) -> Result<bool, DbError> {
    let n = if on {
        conn.execute("UPDATE external_users SET digest_off_at = NULL WHERE id = ?1 AND digest_off_at IS NOT NULL", [id])
    } else {
        conn.execute("UPDATE external_users SET digest_off_at = ?2 WHERE id = ?1 AND digest_off_at IS NULL", params![id, now])
    }
    .context("external digest")?;
    Ok(n > 0)
}

/// A sharer's mail went to the person at `now`.
pub fn mark_sent(conn: &Connection, user_id: &str, inviter_hash: &str, now: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE external_user_inviters SET digest_sent_at = ?3 WHERE user_id = ?1 AND inviter_hash = ?2",
        params![user_id, inviter_hash, now],
    )
    .context("external digest")?;
    Ok(())
}

/// One person and one of their sharers who may get a mail: the person can
/// sign in (has a password, not blocked, not a mailbox here) and has the
/// mail on; the sharer has not turned them off and their account is active.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub user: ExternalUser,
    pub inviter_hash: String,
    pub inviter_login: String,
    pub sent_at: Option<i64>,
    /// The sharer's shares with the person.
    pub shares: Vec<Share>,
}

pub fn candidates(conn: &Connection) -> Result<Vec<Candidate>, DbError> {
    let mut out = Vec::new();
    for u in ext::all(conn)? {
        if is_on(conn, &u.id)? != Some(true) {
            continue;
        }
        let Ok(user) = ext::usable(conn, &u.id)? else { continue };
        let shares = sh::shares_for(conn, &user.user_hash())?;
        for i in ext::inviters(conn, &user.id)? {
            if i.disabled_at.is_some() || !sh::owner_active(conn, &i.inviter_hash)? {
                continue;
            }
            let theirs: Vec<Share> = shares.iter().filter(|s| s.owner_hash == i.inviter_hash).cloned().collect();
            if theirs.is_empty() {
                continue;
            }
            let sent_at: Option<i64> = conn
                .query_row(
                    "SELECT digest_sent_at FROM external_user_inviters WHERE user_id = ?1 AND inviter_hash = ?2",
                    params![user.id, i.inviter_hash],
                    |r| r.get(0),
                )
                .context("external digest")?;
            out.push(Candidate { user: user.clone(), inviter_hash: i.inviter_hash, inviter_login: i.inviter_login, sent_at, shares: theirs });
        }
    }
    Ok(out)
}

/// `t` on the wall clock of `tz` (the sharer's saved zone), else of the
/// server (`TZ`).
fn local(t: DateTime<Utc>, tz: Option<chrono_tz::Tz>) -> NaiveDateTime {
    match tz {
        Some(z) => t.with_timezone(&z).naive_local(),
        None => t.with_timezone(&chrono::Local).naive_local(),
    }
}

/// Whether a mail may go now: it is the mail's hour in the sharer's zone,
/// and none went earlier that (local) day.
pub fn due(now: DateTime<Utc>, tz: Option<chrono_tz::Tz>, hour: u32, sent_at: Option<i64>) -> bool {
    let here = local(now, tz);
    if here.hour() != hour.min(23) {
        return false;
    }
    match sent_at.and_then(|s| DateTime::from_timestamp(s, 0)) {
        Some(s) => local(s, tz).date() < here.date(),
        None => true,
    }
}

/// What counts as new in a share: added after the last mail from this
/// sharer, the person's last sign-in (they saw the page then; what was new
/// stays marked there) and the share itself (its own mail said so).
pub fn since(share_created_at: i64, sent_at: Option<i64>, last_login_at: Option<i64>) -> i64 {
    share_created_at.max(sent_at.unwrap_or(0)).max(last_login_at.unwrap_or(0))
}

/// A share with what is new in it, newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareNews {
    pub share_id: String,
    pub name: String,
    pub files: Vec<String>,
}

/// The mail: (subject, plain text). `from` is the address it is sent as,
/// `base` the page's public address, `off_link` the link that turns it off.
pub fn compose(name: &str, email: &str, from: &str, base: &str, news: &[ShareNews], off_link: &str) -> (String, String) {
    let total: usize = news.iter().map(|n| n.files.len()).sum();
    let subject = if total == 1 { format!("{from} shared a new file with you") } else { format!("{from} shared {total} new files with you") };
    let mut text = format!("Hello {name},\n\n{from} has added files to what they share with you in Rave:\n");
    for n in news {
        let count = n.files.len();
        text.push_str(&format!("\n\"{}\" ({count} new):\n", n.name));
        for f in n.files.iter().take(MAX_LISTED) {
            text.push_str(&format!("  - {f}\n"));
        }
        if count > MAX_LISTED {
            text.push_str(&format!("  and {} more\n", count - MAX_LISTED));
        }
        text.push_str(&format!("  {base}/guest#new={}\n", n.share_id));
    }
    text.push_str(&format!(
        "\nSign in at {base}/guest with {email} and your password to see them.\n\n\
         You get this mail at most once a day, only when something new was shared with you. \
         To stop it, open this link, or turn off \"Daily mail about new files\" in Settings on that page:\n\
         {off_link}\n"
    ));
    (subject, text)
}

type HmacSha256 = SimpleHmac<Sha256>;

fn mac(key: &[u8], id: &str) -> HmacSha256 {
    let mut m = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    m.update(b"rave external digest off\0");
    m.update(id.as_bytes());
    m
}

/// The token in the link that turns the person's mail off: HMAC-SHA256 of
/// their account id under the server key, hex.
pub fn off_token(key: &[u8], id: &str) -> String {
    mac(key, id).finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `token` is the one for this account (constant time).
pub fn off_token_ok(key: &[u8], id: &str, token: &str) -> bool {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let bytes: Vec<u8> = (0..32).filter_map(|i| u8::from_str_radix(&token[i * 2..i * 2 + 2], 16).ok()).collect();
    bytes.len() == 32 && mac(key, id).verify_slice(&bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn db() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::server::register_functions(&c).unwrap();
        crate::db::server::run_migrations_for_tests(&mut c);
        c
    }

    const STOCKHOLM: chrono_tz::Tz = chrono_tz::Europe::Stockholm;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        STOCKHOLM.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn one_mail_a_day_in_its_hour_of_the_sharers_zone() {
        let tz = Some(STOCKHOLM);
        assert!(due(at(2026, 3, 10, 3, 5), tz, 3, None), "never sent: at the hour");
        assert!(!due(at(2026, 3, 10, 2, 59), tz, 3, None), "not before");
        assert!(!due(at(2026, 3, 10, 4, 0), tz, 3, None), "nor after the hour (no mail in the day)");
        let sent = at(2026, 3, 10, 3, 5).timestamp();
        assert!(!due(at(2026, 3, 10, 3, 50), tz, 3, Some(sent)), "once that day");
        assert!(due(at(2026, 3, 11, 3, 0), tz, 3, Some(sent)), "again the next night");
        // 03:00 in Stockholm is 02:00 UTC in winter: the zone decides.
        assert!(!due(at(2026, 3, 10, 3, 5), Some(chrono_tz::UTC), 3, None));
        assert!(due(at(2026, 3, 10, 0, 30), tz, 0, None), "any hour can be chosen");
        assert!(due(at(2026, 3, 10, 23, 30), tz, 99, None), "an hour past 23 is 23");
    }

    #[test]
    fn new_is_after_the_last_mail_sign_in_and_share() {
        assert_eq!(since(100, None, None), 100);
        assert_eq!(since(100, Some(300), Some(200)), 300);
        assert_eq!(since(100, Some(150), Some(200)), 200);
        assert_eq!(since(500, Some(150), Some(200)), 500);
    }

    #[test]
    fn the_mail_lists_twenty_then_how_many_more_and_links() {
        let many = ShareNews { share_id: "s1".into(), name: "Receipts".into(), files: (1..=23).map(|i| format!("r{i}.pdf")).collect() };
        let one = ShareNews { share_id: "s2".into(), name: "Contracts".into(), files: vec!["lease.pdf".into()] };
        let (subject, text) = compose("Bea", "bea@example.net", "alice@example.com", "https://files.example.com", &[many, one.clone()], "https://files.example.com/off");
        assert_eq!(subject, "alice@example.com shared 24 new files with you");
        assert!(text.starts_with("Hello Bea,"), "{text}");
        assert!(text.contains("\"Receipts\" (23 new):\n  - r1.pdf\n"), "{text}");
        assert!(text.contains("  - r20.pdf\n  and 3 more\n  https://files.example.com/guest#new=s1\n"), "{text}");
        assert!(!text.contains("r21.pdf"), "{text}");
        assert!(text.contains("\"Contracts\" (1 new):\n  - lease.pdf\n  https://files.example.com/guest#new=s2\n"), "{text}");
        assert!(text.contains("https://files.example.com/off"), "{text}");
        let (subject, _) = compose("Bea", "bea@example.net", "alice@example.com", "https://x", &[one], "off");
        assert_eq!(subject, "alice@example.com shared a new file with you");
    }

    #[test]
    fn the_off_token_is_the_accounts_and_the_keys() {
        let (key, other) = ([7u8; 32], [8u8; 32]);
        let t = off_token(&key, "aa11");
        assert_eq!(t.len(), 64);
        assert!(off_token_ok(&key, "aa11", &t));
        assert!(off_token_ok(&key, "aa11", &t.to_uppercase()), "hex either case");
        assert!(!off_token_ok(&key, "aa12", &t), "another account");
        assert!(!off_token_ok(&other, "aa11", &t), "another server");
        assert!(!off_token_ok(&key, "aa11", &t[..63]));
        assert!(!off_token_ok(&key, "aa11", ""));
        assert!(!off_token_ok(&key, "aa11", &format!("{}zz", &t[..62])));
    }

    #[test]
    fn candidates_leave_out_who_must_not_get_it() {
        let c = db();
        let add = |email: &str, inviter: &str| {
            let ext::Invited::Ok { user, .. } = ext::invite(&c, email, "P", inviter, &format!("{inviter}@example.com"), 1).unwrap() else { panic!() };
            ext::set_password(&c, &user.id, "hash", 1).unwrap();
            user.id
        };
        for (login, hash) in [("alice@example.com", "aa"), ("bob@example.com", "bb")] {
            crate::db::server::record_login(&c, login, hash, 1).unwrap();
        }
        let share = |owner: &str, id: &str, file: i64| {
            c.execute(
                "INSERT INTO file_shares (id, owner_hash, owner_login, file_id, recipient_hash, recipient_login, created_at) VALUES (?1, ?2, ?2, ?3, ?4, 'x', 1)",
                params![format!("{owner}{file}"), owner, file, ext::hash_of(id)],
            )
            .unwrap();
        };
        let p = add("p@example.net", "aa");
        ext::invite(&c, "p@example.net", "P", "bb", "bob@example.com", 1).unwrap();
        share("aa", &p, 1);
        share("aa", &p, 2);
        share("bb", &p, 3);
        let pairs = |c: &Connection| {
            let mut v: Vec<(String, String, usize)> = candidates(c).unwrap().into_iter().map(|x| (x.user.email, x.inviter_hash, x.shares.len())).collect();
            v.sort();
            v
        };
        assert_eq!(pairs(&c), vec![("p@example.net".into(), "aa".into(), 2), ("p@example.net".into(), "bb".into(), 1)], "one per sharer");

        // A sharer who turned them off.
        ext::set_inviter_disabled(&c, &p, "bb", Some(2)).unwrap();
        assert_eq!(pairs(&c).len(), 1);
        // Turned off by the person.
        assert!(set_on(&c, &p, false, 3).unwrap());
        assert!(!set_on(&c, &p, false, 4).unwrap(), "already off");
        assert_eq!(is_on(&c, &p).unwrap(), Some(false));
        assert!(pairs(&c).is_empty());
        assert!(set_on(&c, &p, true, 5).unwrap());
        assert_eq!(pairs(&c).len(), 1);
        // Blocked by an administrator.
        ext::set_disabled(&c, &p, Some(6)).unwrap();
        assert!(pairs(&c).is_empty());
        ext::set_disabled(&c, &p, None).unwrap();
        // No password yet: they could not sign in to see it.
        let q = {
            let ext::Invited::Ok { user, .. } = ext::invite(&c, "q@example.net", "Q", "aa", "alice@example.com", 1).unwrap() else { panic!() };
            user.id
        };
        share("aa", &q, 4);
        assert_eq!(pairs(&c).len(), 1);
        // A sharer without shares with them gets nothing to send.
        c.execute("DELETE FROM file_shares WHERE owner_hash = 'aa'", []).unwrap();
        assert!(pairs(&c).is_empty());
        share("aa", &p, 1);

        // The last mail per sharer.
        mark_sent(&c, &p, "aa", 77).unwrap();
        assert_eq!(candidates(&c).unwrap()[0].sent_at, Some(77));
        assert_eq!(is_on(&c, "nobody").unwrap(), None);
    }
}
