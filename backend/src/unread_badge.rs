//! The unread count on the app badge, as the web app counts it for the tab,
//! favicon and app icon (`frontend/src/lib/unreadBadge.ts`): every subscribed
//! folder except spam and trash, by special-use attribute or, for servers
//! without one, by name, and except drafts and sent (by special-use attribute),
//! and except shared mailboxes' folders. Both are tested against the same cases
//! (`frontend/src/lib/__tests__/unreadBadge.cases.json`).

use crate::db::folders::CachedFolder;

const SKIP_ATTRIBUTES: [&str; 4] = ["\\junk", "\\trash", "\\drafts", "\\sent"];
const SKIP_NAMES: [&str; 3] = ["spam", "junk", "trash"];

/// Whether the folder's unread mail counts (and "mark all as read" marks it).
pub fn counts(f: &CachedFolder) -> bool {
    // A shared mailbox's mail is not the member's own (off by default).
    if !f.is_subscribed || crate::shared_mailbox::is_shared(&f.name) {
        return false;
    }
    // `flags` is the attributes list the folder API splits on ','.
    if f.flags.split(',').any(|a| SKIP_ATTRIBUTES.contains(&a.trim().to_lowercase().as_str())) {
        return false;
    }
    let delimiter = f.delimiter.as_deref().unwrap_or("/");
    let name = f.name.to_lowercase();
    let leaf = if delimiter.is_empty() { name.as_str() } else { name.rsplit(delimiter).next().unwrap_or("") };
    !SKIP_NAMES.contains(&name.as_str()) && !SKIP_NAMES.contains(&leaf)
}

pub use crate::db::notification_preferences::chat_source_muted;

/// How many of a chat room's unread messages count on the Chat icon and the
/// app badge (as `frontend/src/lib/chatBadge.ts`; both tested against
/// `chatBadge.cases.json`). `notify` is the room's notification level
/// (`all`, `mentions`, `off`; a snoozed room is `off`): none for `off`, low
/// priority rooms and rooms whose network or login is muted
/// ([`chat_source_muted`]); for `mentions` only what notifies (mentions and
/// keywords: the push rules' count); else what the row shows.
pub use rave_chat::ChatBadgeRoom;

#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub fn chat_room_badge(r: &ChatBadgeRoom<'_>, muted_networks: &[String], muted_logins: &[String]) -> u64 {
    if r.low_priority || chat_source_muted(r.network, r.logins, muted_networks, muted_logins) {
        return 0;
    }
    match r.notify {
        "off" => 0,
        "mentions" => r.notifications,
        _ => chat_room_unread(r.unread, r.notifications),
    }
}

/// A chat room's unread count as its row shows it.
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub fn chat_room_unread(unread: u64, notifications: u64) -> u64 {
    unread.max(notifications)
}

pub fn total_unread(folders: &[CachedFolder]) -> u32 {
    folders.iter().filter(|f| counts(f)).map(|f| f.unread_count).sum()
}

/// The user's unread mail from their cache (fresh per-folder counts first);
/// the badge adds chat to it ([`unread`]).
pub async fn count(pool: &crate::db::pool::DbPoolManager, user_hash: &str) -> Result<u32, String> {
    crate::db::pool::with_user_db(pool, user_hash, |conn| {
        crate::db::folders::refresh_unread_counts(conn)?;
        Ok(total_unread(&crate::db::folders::get_all_folders(conn)?))
    })
    .await
}

/// The app badge's count, as the web app shows it on the app icon: unread
/// mail ([`count`]) and unread chat messages ([`chat_count`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unread {
    pub mail: u32,
    pub chat: u32,
}

impl Unread {
    /// The one number on the badge.
    pub fn total(self) -> u32 {
        self.mail.saturating_add(self.chat)
    }
}

/// Unread mail and chat for the badge: what push payloads carry as `unread`
/// and `/api/badge` answers. Without the `matrix` feature or without chat,
/// mail only.
pub async fn unread(pool: &crate::db::pool::DbPoolManager, user_hash: &str) -> Result<Unread, String> {
    let mail = count(pool, user_hash).await?;
    #[cfg(feature = "matrix")]
    let chat = chat_count(pool, user_hash).await;
    #[cfg(not(feature = "matrix"))]
    let chat = 0;
    Ok(Unread { mail, chat })
}

/// [`unread`], and the ids of the chat rooms that count in it (None without
/// chat): a badge push lists them so the app can remove the notifications of
/// rooms read elsewhere.
pub async fn unread_with_rooms(pool: &crate::db::pool::DbPoolManager, user_hash: &str) -> Result<(Unread, Option<Vec<String>>), String> {
    let mail = count(pool, user_hash).await?;
    #[cfg(feature = "matrix")]
    let (chat, rooms) = chat_rooms(pool, user_hash).await;
    #[cfg(not(feature = "matrix"))]
    let (chat, rooms) = (0, None);
    Ok((Unread { mail, chat }, rooms))
}

/// What pushes (rave-push) need of the server: the badge's count and the
/// contact photo a mail sender has (`hosts::install_all` installs it).
pub struct PushHost;

impl rave_push::host::PushHost for PushHost {
    fn sender_photo(&self, conn: &rusqlite::Connection, address: &str) -> Result<Option<String>, crate::db::DbError> {
        crate::contacts::lookup::sender_photo(conn, address)
    }
    fn unread<'a>(&'a self, pool: &'a crate::db::pool::DbPoolManager, user: &'a str) -> futures::future::BoxFuture<'a, Result<u32, String>> {
        Box::pin(async move { unread(pool, user).await.map(Unread::total) })
    }
    fn unread_with_rooms<'a>(&'a self, pool: &'a crate::db::pool::DbPoolManager, user: &'a str) -> futures::future::BoxFuture<'a, Result<rave_push::host::UnreadRooms, String>> {
        Box::pin(async move { unread_with_rooms(pool, user).await.map(|(u, rooms)| (u.total(), rooms)) })
    }
}

/// Unread chat messages as the Chat icon counts them, without networks and
/// logins whose notifications are off (0 without chat).
#[cfg(feature = "matrix")]
async fn chat_count(pool: &crate::db::pool::DbPoolManager, user_hash: &str) -> u32 {
    chat_rooms(pool, user_hash).await.0
}

/// [`chat_count`], and the rooms counted (None without chat).
#[cfg(feature = "matrix")]
async fn chat_rooms(pool: &crate::db::pool::DbPoolManager, user_hash: &str) -> (u32, Option<Vec<String>>) {
    #[cfg(test)]
    if let Some(n) = chat_stub::get(pool, user_hash) {
        return (n, None);
    }
    let Some(manager) = crate::matrix::global() else { return (0, None) };
    let (networks, logins) = crate::db::pool::with_user_db(pool, user_hash, |c| crate::db::notification_preferences::get_preferences(c).map_err(String::from))
        .await
        .map(|p| (p.chat_muted_networks, p.chat_muted_logins))
        .unwrap_or_default();
    let (n, rooms) = manager.badge_rooms(user_hash, &networks, &logins).await;
    (u32::try_from(n).unwrap_or(u32::MAX), Some(rooms))
}

/// Tests' stand-in for the chat manager: a user's chat count as set here,
/// per test environment (its data directory), since tests share user hashes.
#[cfg(all(test, feature = "matrix"))]
pub(crate) mod chat_stub {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use crate::db::pool::DbPoolManager;

    type Counts = HashMap<(String, String), u32>;
    static COUNTS: Mutex<Option<Counts>> = Mutex::new(None);

    pub fn set(pool: &DbPoolManager, user_hash: &str, n: u32) {
        let key = (pool.data_dir().to_string(), user_hash.to_string());
        COUNTS.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, n);
    }

    pub(super) fn get(pool: &DbPoolManager, user_hash: &str) -> Option<u32> {
        let key = (pool.data_dir().to_string(), user_hash.to_string());
        COUNTS.lock().unwrap().as_ref().and_then(|m| m.get(&key).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Cases {
        cases: Vec<Case>,
    }

    #[derive(Deserialize)]
    struct Case {
        why: String,
        folders: Vec<Folder>,
        unread: u32,
    }

    #[derive(Deserialize)]
    struct Folder {
        name: String,
        delimiter: Option<String>,
        attributes: Vec<String>,
        is_subscribed: bool,
        unread_count: u32,
        /// A shared mailbox's folder (`/api/folders`' `shared`).
        #[serde(default)]
        shared: Option<serde_json::Value>,
    }

    #[derive(Deserialize)]
    struct ChatCases {
        cases: Vec<ChatCase>,
    }

    #[derive(Deserialize)]
    struct ChatCase {
        why: String,
        muted_networks: Vec<String>,
        #[serde(default)]
        muted_logins: Vec<String>,
        rooms: Vec<ChatRoom>,
        unread: u64,
    }

    #[derive(Deserialize)]
    struct ChatRoom {
        network: Option<String>,
        /// Older room lists: `muted` only.
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        notify: Option<String>,
        #[serde(default)]
        logins: Vec<String>,
        #[serde(default)]
        low_priority: bool,
        unread: u64,
        notifications: u64,
    }

    #[test]
    fn badge_total_adds_mail_and_chat() {
        assert_eq!(Unread { mail: 4, chat: 0 }.total(), 4, "mail only without chat");
        assert_eq!(Unread { mail: 4, chat: 3 }.total(), 7);
        assert_eq!(Unread { mail: u32::MAX, chat: 1 }.total(), u32::MAX, "saturates");
    }

    #[test]
    fn chat_count_agrees_with_the_web_app() {
        let cases: ChatCases =
            serde_json::from_str(include_str!("../../frontend/src/lib/__tests__/chatBadge.cases.json")).unwrap();
        assert!(!cases.cases.is_empty());
        for case in cases.cases {
            let n: u64 = case
                .rooms
                .iter()
                .map(|r| {
                    let notify = r.notify.as_deref().unwrap_or(if r.muted { "off" } else { "all" });
                    let room = ChatBadgeRoom {
                        notify,
                        low_priority: r.low_priority,
                        network: r.network.as_deref(),
                        logins: &r.logins,
                        unread: r.unread,
                        notifications: r.notifications,
                    };
                    chat_room_badge(&room, &case.muted_networks, &case.muted_logins)
                })
                .sum();
            assert_eq!(n, case.unread, "{}", case.why);
        }
    }

    #[test]
    fn agrees_with_the_web_app() {
        let cases: Cases =
            serde_json::from_str(include_str!("../../frontend/src/lib/__tests__/unreadBadge.cases.json")).unwrap();
        assert!(!cases.cases.is_empty());
        for case in cases.cases {
            let folders: Vec<CachedFolder> = case
                .folders
                .into_iter()
                .map(|f| CachedFolder {
                    name: {
                        if f.shared.is_some() {
                            let owner = crate::shared_mailbox::names::owner_segment(&f.name).expect("a shared folder's name");
                            crate::shared_mailbox::names::note_owner(owner, 1, "Shared");
                        }
                        f.name
                    },
                    delimiter: f.delimiter,
                    parent: None,
                    flags: f.attributes.join(","),
                    is_subscribed: f.is_subscribed,
                    total_count: 100,
                    unread_count: f.unread_count,
                    uid_validity: 1,
                    highest_modseq: 0,
                })
                .collect();
            assert_eq!(total_unread(&folders), case.unread, "{}", case.why);
        }
    }
}
