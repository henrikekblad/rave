//! What chat needs from the server around it ([`ChatHost`]): the users'
//! realtime events, Web Push and webhooks, the chat search index (Tantivy)
//! and the file readers that fill it, the shared task boards, and a few
//! answers the server owns (the Chat badge's count, HEIC names). The server
//! installs its host once at startup ([`install`]), before any client
//! starts; chat reaches it through [`host`].
//!
//! The host is a trait object, so what chat does stays compiled here and
//! the server compiles only its side of each call.

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use serde_json::Value;

use crate::search_doc::{ChatDoc, Removal};
use crate::{ChatBadgeRoom, ChatMeta, ChatPush, ChatSource, ChatTypingUser};

/// A realtime event for the user's open Rave windows (the server's
/// `MailEvent` of the same name; Web Push reads them too).
#[derive(Debug, Clone)]
pub enum ChatEvent {
    /// `ChatMessage`: a new message in one of the user's rooms.
    Message(Box<ChatMessage>),
    /// `ChatRoomUpdate`: what the chat list shows of a room changed.
    RoomUpdate { room: Value },
    /// `ChatTimelineChange`: a reaction, deletion or status changed.
    TimelineChange { room: String, kind: String },
    /// `ChatTimelineFresh`: a room's fresh page after a cached one.
    TimelineFresh { room: String, back: usize, base: u64, messages: Vec<Value>, utd: usize, prev_available: bool },
    /// `ChatTyping`: who is typing in a room now.
    Typing { room: String, users: Vec<ChatTypingUser> },
    /// `ChatRoomGone`: the user is no longer in a room the list had.
    RoomGone { room: String },
    /// `ChatBridgeLogin`: a bridge login moved on.
    BridgeLogin { bridge: String, login_id: String, step: Value },
    /// `BoardUpdate`: a shared task board changed.
    BoardUpdate(Box<BoardUpdate>),
    /// `TaskNotify`: something on a shared board concerns the user.
    TaskNotify(Box<TaskNotify>),
}

/// [`ChatEvent::Message`]: the fields of the server's `MailEvent::ChatMessage`.
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub room: String,
    pub room_name: Option<String>,
    pub sender: String,
    pub sender_name: String,
    pub own: bool,
    pub network: Option<String>,
    pub body: String,
    pub formatted: Option<String>,
    pub msgtype: String,
    pub kind: String,
    pub filename: Option<String>,
    pub event_id: String,
    pub ts: u64,
    pub bridge_room: Option<String>,
}

/// [`ChatEvent::BoardUpdate`]: the fields of `MailEvent::BoardUpdate`.
#[derive(Debug, Clone, Default)]
pub struct BoardUpdate {
    pub list_id: i64,
    pub kind: String,
    pub cards: Vec<String>,
    pub by: Option<String>,
    pub column: Option<String>,
    pub title: Option<String>,
    pub joined: bool,
}

/// [`ChatEvent::TaskNotify`]: the fields of `MailEvent::TaskNotify`.
#[derive(Debug, Clone, Default)]
pub struct TaskNotify {
    pub list_id: i64,
    pub task_id: String,
    pub reason: String,
    pub by: String,
    pub title: String,
    pub preview: Option<String>,
    pub summary: Option<Value>,
}

/// Seals stored secrets (the server's `SecretBox` for one purpose).
pub trait Sealer: Send + Sync {
    /// `plain` sealed, bound to `aad`.
    fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8>;
    /// The plain bytes, and whether they were in an old form; `None` when
    /// they do not open (another key, another `aad`, damaged).
    fn open(&self, aad: &str, sealed: &[u8]) -> Option<(Vec<u8>, bool)>;
}

/// The addresses Rave may reach for an external homeserver: the server's
/// list of allowed private hosts (`MATRIX_ALLOWED_PRIVATE_HOSTS`).
pub trait AddressGuard: Send + Sync {
    /// Whether `host` is listed by name.
    fn name_listed(&self, host: &str) -> bool;
    /// Whether a connection to `ip` is allowed (`listed_name`: the address
    /// came from a listed name).
    fn ip_allowed(&self, ip: IpAddr, listed_name: bool) -> bool;
    /// Whether `ip` is not a public address (private, loopback, link-local, ...).
    fn is_non_public(&self, ip: IpAddr) -> bool;
}

/// Why a file's text could not be read ([`FileReaders::extract`]).
#[derive(Debug, Clone)]
pub enum ExtractFailure {
    /// Every reader slot was taken: not the file's fault.
    Busy,
    /// The file cannot be read (damaged, encrypted, not what it says).
    Unreadable,
    /// Anything else (the text for the log).
    Failed(String),
}

/// The server's readers of files' text (the search index's extractors).
pub trait FileReaders: Send + Sync {
    /// Whether a file of this type and size is read.
    fn allows(&self, content_type: &str, size: u64) -> bool;
    /// The file's text (at most what one message's attachments may add).
    fn extract<'a>(&'a self, data: &'a [u8], content_type: &'a str) -> BoxFuture<'a, Result<String, ExtractFailure>>;
}

/// The server's chat search index (one Tantivy index per user, see the
/// server's `search::chat`). Blocking: called from blocking tasks. Each call
/// opens the user's index first and fails as opening it does.
pub trait ChatSearch: Send + Sync {
    /// The user's index epoch: raised when the index was made new.
    fn epoch(&self, user: &str) -> u64;
    /// Open (or make) the user's index.
    fn open(&self, user: &str) -> Result<(), String>;
    /// Whether the user has an index.
    fn exists(&self, user: &str) -> bool;
    /// Remove the user's index as a whole.
    fn remove(&self, user: &str) -> Result<(), String>;
    /// Write `upserts` and `removals` while `current` holds: `None` when it
    /// no longer did, else the files whose text must be read again.
    fn apply_if(&self, user: &str, upserts: Vec<ChatDoc>, removals: &[Removal], current: &dyn Fn() -> bool) -> Result<Option<Vec<String>>, String>;
    /// A message as indexed (`None` also when the index does not open).
    fn get(&self, user: &str, account: &str, event_id: &str) -> Option<ChatDoc>;
    fn delete_room(&self, user: &str, account: &str, room: &str) -> Result<(), String>;
    fn delete_account(&self, user: &str, account: &str) -> Result<(), String>;
    /// HEIC/HEIF pictures indexed without their text: `(room, event, ts)`.
    fn heic_files(&self, user: &str, account: &str) -> Result<Vec<(String, String, i64)>, String>;
    /// Remove those of `ids` that are indexed as messages of `room`.
    fn remove_in_room(&self, user: &str, account: &str, room: &str, ids: &[String]) -> Result<(), String>;
    /// Set a file's text while `current` holds.
    fn set_file_text_if(&self, user: &str, account: &str, event_id: &str, text: String, current: &dyn Fn() -> bool) -> Result<bool, String>;
    /// The file readers, when this server reads files' text.
    fn readers(&self) -> Option<Arc<dyn FileReaders>>;
    /// The content type of a file as the search index sees it (the given
    /// type, else one from the name).
    fn effective_type(&self, content_type: &str, filename: Option<&str>) -> String;
    /// Whether this build reads pictures (OCR) at all.
    fn ocr_available(&self) -> bool;
}

/// The server around chat.
pub trait ChatHost: Send + Sync {

    /// To the user's open Rave windows (and Web Push's view of them).
    fn publish<'a>(&'a self, user: &'a str, event: ChatEvent) -> BoxFuture<'a, ()>;
    /// Whether Web Push is set up.
    fn push_available(&self) -> bool;
    /// A chat message to the user's devices (Web Push); nothing when push
    /// is not set up.
    fn push_chat<'a>(&'a self, user: &'a str, msg: &'a ChatPush<'a>, source: ChatSource<'a>) -> BoxFuture<'a, Result<(), String>>;
    /// Whether the user has a chat webhook (false without webhooks).
    fn wants_chat_webhook<'a>(&'a self, user: &'a str) -> BoxFuture<'a, bool>;
    /// A message from someone else to the user's chat webhooks.
    fn chat_webhook<'a>(&'a self, user: &'a str, meta: ChatMeta) -> BoxFuture<'a, ()>;
    /// How many of a room's unread messages count on the Chat icon and the
    /// app badge (the server's `unread_badge::chat_room_badge`).
    fn chat_room_badge(&self, room: &ChatBadgeRoom<'_>, muted_networks: &[String], muted_logins: &[String]) -> u64;
    /// A room's unread count as its row shows it.
    fn chat_room_unread(&self, unread: u64, notifications: u64) -> u64;
    /// Whether a file is a HEIC/HEIF picture (Files' kinds).
    fn is_heic(&self, mime: &str, name: &str) -> bool;
    /// The chat search index, when search is set up.
    fn search(&self) -> Option<&dyn ChatSearch>;
    /// Start looking after the shared task boards of one client
    /// (rave-boards' `worker::spawn`): its tasks, to abort when it stops.
    fn spawn_boards(&self, client: crate::handle::ClientHandle, user: &str, account: crate::Account) -> Vec<tokio::task::JoinHandle<()>>;
    /// The user's board rooms changed (an invite joined elsewhere).
    fn boards_rooms_changed(&self, user: &str);
    /// The user's list of a board room (if Rave has one) and how many
    /// shared boards they are on.
    fn board_lists<'a>(&'a self, user: &'a str, account: &'a str, room: &'a str) -> BoxFuture<'a, Result<(Option<i64>, i64), String>>;
    /// A board room as a list under Tasks (joined first when `join`): the
    /// list as the board routes give it.
    fn open_board<'a>(&'a self, user: &'a str, c: &'a crate::UserClient, room: crate::handle::RoomHandle, join: bool) -> BoxFuture<'a, Result<Value, crate::ChatError>>;
    /// Remove a task (the task store: task webhooks and agents hear of it).
    fn remove_task(&self, conn: &rusqlite::Connection, id: &str) -> Result<(), rave_db::DbError>;
}

static HOST: OnceLock<Arc<dyn ChatHost>> = OnceLock::new();

/// Set the server's host (once, at startup). A second call is ignored.
pub fn install(h: Arc<dyn ChatHost>) {
    let _ = HOST.set(h);
}

/// The server's host; one that does nothing until it is installed (tests).
pub fn host() -> &'static dyn ChatHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoHost,
    }
}

/// No server around chat: events go nowhere, nothing is pushed or indexed.
pub struct NoHost;

impl ChatHost for NoHost {

    fn publish<'a>(&'a self, _: &'a str, _: ChatEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn push_available(&self) -> bool {
        false
    }
    fn push_chat<'a>(&'a self, _: &'a str, _: &'a ChatPush<'a>, _: ChatSource<'a>) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn wants_chat_webhook<'a>(&'a self, _: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
    fn chat_webhook<'a>(&'a self, _: &'a str, _: ChatMeta) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn chat_room_badge(&self, room: &ChatBadgeRoom<'_>, _: &[String], _: &[String]) -> u64 {
        if room.low_priority || room.notify == "off" { 0 } else { room.unread.max(room.notifications) }
    }
    fn chat_room_unread(&self, unread: u64, notifications: u64) -> u64 {
        unread.max(notifications)
    }
    fn is_heic(&self, mime: &str, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        mime.eq_ignore_ascii_case("image/heic") || mime.eq_ignore_ascii_case("image/heif") || n.ends_with(".heic") || n.ends_with(".heif")
    }
    fn search(&self) -> Option<&dyn ChatSearch> {
        None
    }
    fn spawn_boards(&self, _: crate::handle::ClientHandle, _: &str, _: crate::Account) -> Vec<tokio::task::JoinHandle<()>> {
        Vec::new()
    }
    fn boards_rooms_changed(&self, _: &str) {}
    fn remove_task(&self, _: &rusqlite::Connection, _: &str) -> Result<(), rave_db::DbError> {
        Err(rave_db::DbError::unavailable("no task store"))
    }
    fn board_lists<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<(Option<i64>, i64), String>> {
        Box::pin(async { Err("no task store".to_string()) })
    }
    fn open_board<'a>(&'a self, _: &'a str, _: &'a crate::UserClient, _: crate::handle::RoomHandle, _: bool) -> BoxFuture<'a, Result<Value, crate::ChatError>> {
        Box::pin(async { Err(crate::ChatError::ServiceUnavailable("no task store".to_string())) })
    }
}

/// For the tests here: a host whose events go to the tests that listen,
/// and a box that binds sealed bytes to their `aad` without encrypting.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

    use super::*;

    #[derive(Default)]
    struct TestHost {
        listeners: Mutex<HashMap<String, Vec<UnboundedSender<ChatEvent>>>>,
    }

    impl ChatHost for TestHost {

        fn publish<'a>(&'a self, user: &'a str, event: ChatEvent) -> BoxFuture<'a, ()> {
            if let Some(l) = self.listeners.lock().unwrap().get_mut(user) {
                l.retain(|tx| tx.send(event.clone()).is_ok());
            }
            Box::pin(async {})
        }
        fn push_available(&self) -> bool {
            false
        }
        fn push_chat<'a>(&'a self, u: &'a str, m: &'a ChatPush<'a>, s: ChatSource<'a>) -> BoxFuture<'a, Result<(), String>> {
            NoHost.push_chat(u, m, s)
        }
        fn wants_chat_webhook<'a>(&'a self, u: &'a str) -> BoxFuture<'a, bool> {
            NoHost.wants_chat_webhook(u)
        }
        fn chat_webhook<'a>(&'a self, u: &'a str, m: ChatMeta) -> BoxFuture<'a, ()> {
            NoHost.chat_webhook(u, m)
        }
        fn chat_room_badge(&self, r: &ChatBadgeRoom<'_>, n: &[String], l: &[String]) -> u64 {
            NoHost.chat_room_badge(r, n, l)
        }
        fn chat_room_unread(&self, unread: u64, notifications: u64) -> u64 {
            NoHost.chat_room_unread(unread, notifications)
        }
        fn is_heic(&self, mime: &str, name: &str) -> bool {
            NoHost.is_heic(mime, name)
        }
        fn search(&self) -> Option<&dyn ChatSearch> {
            None
        }
        fn spawn_boards(&self, c: crate::handle::ClientHandle, u: &str, a: crate::Account) -> Vec<tokio::task::JoinHandle<()>> {
            NoHost.spawn_boards(c, u, a)
        }
        fn boards_rooms_changed(&self, _: &str) {}
        fn remove_task(&self, c: &rusqlite::Connection, id: &str) -> Result<(), rave_db::DbError> {
            NoHost.remove_task(c, id)
        }
        fn board_lists<'a>(&'a self, u: &'a str, a: &'a str, r: &'a str) -> BoxFuture<'a, Result<(Option<i64>, i64), String>> {
            NoHost.board_lists(u, a, r)
        }
        fn open_board<'a>(&'a self, u: &'a str, c: &'a crate::UserClient, r: crate::handle::RoomHandle, j: bool) -> BoxFuture<'a, Result<Value, crate::ChatError>> {
            NoHost.open_board(u, c, r, j)
        }
    }

    static TEST_HOST: std::sync::LazyLock<Arc<TestHost>> = std::sync::LazyLock::new(Default::default);

    /// The user's events from now on (installs the test host).
    pub fn subscribe(user: &str) -> UnboundedReceiver<ChatEvent> {
        install(TEST_HOST.clone());
        let (tx, rx) = unbounded_channel();
        TEST_HOST.listeners.lock().unwrap().entry(user.to_string()).or_default().push(tx);
        rx
    }

    /// Binds to `aad` (so another owner's bytes do not open) and scrambles
    /// the bytes (so no plain text shows in what is stored); no real secrecy.
    struct TestSealer;

    fn scramble(bytes: &[u8]) -> Vec<u8> {
        bytes.iter().enumerate().map(|(i, b)| b ^ 0xa5 ^ (i as u8)).collect()
    }

    impl Sealer for TestSealer {
        fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(aad.len() + 1 + plain.len());
            out.extend_from_slice(&scramble(aad.as_bytes()));
            out.push(0);
            out.extend_from_slice(&scramble(plain));
            out
        }
        fn open(&self, aad: &str, sealed: &[u8]) -> Option<(Vec<u8>, bool)> {
            let rest = sealed.strip_prefix(scramble(aad.as_bytes()).as_slice())?.strip_prefix(&[0])?;
            Some((scramble(rest), false))
        }
    }

    pub fn sealer() -> Arc<dyn Sealer> {
        Arc::new(TestSealer)
    }

    /// Only public addresses.
    struct PublicOnly;

    impl AddressGuard for PublicOnly {
        fn name_listed(&self, _: &str) -> bool {
            false
        }
        fn ip_allowed(&self, ip: IpAddr, _: bool) -> bool {
            !self.is_non_public(ip)
        }
        fn is_non_public(&self, ip: IpAddr) -> bool {
            match ip {
                IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified(),
                IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
            }
        }
    }

    pub fn no_private_hosts() -> Arc<dyn AddressGuard> {
        Arc::new(PublicOnly)
    }
}
