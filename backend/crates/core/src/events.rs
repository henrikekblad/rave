//! The real-time event bus (per-user broadcast channels) and the events it
//! carries to the open Rave over the WebSocket. The server creates one bus
//! at start (with Web Push as its observer, [`EventBus::with_observer`]),
//! and its domains publish what changed.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use tokio::sync::{broadcast, RwLock};

/// Events that can be pushed to connected WebSocket clients.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
#[allow(dead_code)]
pub enum MailEvent {
    /// New messages were written to the cache for a folder. Cache-only
    /// signal (fired by `run_sync` as soon as it fetches+stores new
    /// headers) - not filtered/vacation-processed yet, so not suitable
    /// for user-facing notifications. Frontend uses this purely to
    /// invalidate its query cache.
    FolderStateChanged {
        folder: String,
        count: u32,
        latest_sender: Option<String>,
        latest_subject: Option<String>,
        /// UID of the latest new message, so a notification can open it.
        #[serde(skip_serializing_if = "Option::is_none")]
        latest_uid: Option<u32>,
    },
    /// New mail actually landed in INBOX for the user to see, after
    /// filter rules and the vacation responder have run. Only covers
    /// messages that survived filtering (weren't moved/deleted by a
    /// rule) - this is what drives desktop/toast notifications.
    NewMail {
        folder: String,
        count: u32,
        latest_sender: Option<String>,
        latest_subject: Option<String>,
        /// Display name of the latest sender, when the message has one.
        #[serde(skip_serializing_if = "Option::is_none")]
        latest_from_name: Option<String>,
        /// UID of the latest message, so a notification click can open it.
        #[serde(skip_serializing_if = "Option::is_none")]
        latest_uid: Option<u32>,
    },
    /// Flags changed on messages in a folder.
    FlagsChanged { folder: String },
    /// Folder list or counts changed. `folder` is set when a specific folder was synced.
    FolderUpdated { folder: Option<String> },
    /// An outbox entry moved to a new state (scheduled -> sending -> sent | failed).
    /// `sent` entries are deleted right after this fires, so the frontend
    /// treats `sent` as "remove from the outbox list", not a fetchable state.
    OutboxStateChanged {
        id: String,
        state: String,
        fail_reason: Option<String>,
    },
    /// A background job over many messages (a tag job, or a bulk action of
    /// "Select all N matching") moved on or ended: the job as
    /// `GET /api/tag-jobs` lists it.
    JobProgress { job: rave_db::tag_jobs::TagJob },
    /// A shared task board changed (the server's `matrix::boards`): `kind` `changed`
    /// (cards or settings; `cards` the card ids when known), `conflict`
    /// (the user's change to `cards` lost to someone else's at the same
    /// time), `move_lost` (the user's move of the card in `cards` lost to
    /// `by`'s at the same time: it stays in `column`; `title` the card's),
    /// `added` (a board joined; `joined` when the user joined it elsewhere
    /// just now, not one of their own nor one found at start, with its name
    /// in `title`), `gone` (the user left or was removed;
    /// `cards` holds the id of the list its cards were kept in, if any) or
    /// `invite` (`list_id` 0: a new board invite), or `seen` (the user saw
    /// a card's or the board's changes, the server's `tasks::seen`, maybe on
    /// another device). Lists and boards load again; nothing is notified.
    BoardUpdate {
        list_id: i64,
        kind: String,
        cards: Vec<String>,
        /// `move_lost`: who moved it (their display name in the room, else
        /// their Matrix ID), where it stays, and its title.
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        column: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// `added`: a board someone else made, joined while Rave was running.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        joined: bool,
    },
    /// Something on a shared board concerns the user (the server's `tasks::comments`):
    /// `reason` `assigned` (a card was assigned to them), `comment` (on a
    /// card assigned to them or made by them) or `mention`; `by` who (their
    /// name in the room), `title` the card's, `preview` the comment's text
    /// (short) or none. The open Rave shows a notice; the push goes apart.
    /// `board`: a bundle of everyone else's changes on a board at level
    /// `all` (the server's `tasks::digest`): `title` the board's name, `task_id`
    /// the one card it is about or empty, `preview` the bundle in English,
    /// `summary` its parts (`[{name, agent, changes: [{change, count,
    /// card?}]}]`) for the open Rave to word.
    TaskNotify {
        list_id: i64,
        task_id: String,
        reason: String,
        by: String,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        preview: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        summary: Option<serde_json::Value>,
    },
    /// The user's Files changed (the server's `routes::files`), here or on another
    /// device: `folders` whose lists changed (0 is the top of My files; the
    /// trash is -1), `ids` the files and folders added, changed or removed.
    /// Lists load again; nothing is notified.
    FilesChanged { folders: Vec<i64>, ids: Vec<i64> },
    /// The user's notebook changed (the server's `routes::notebook`), here, on
    /// another device, by an agent or an import: `ids` the notes added,
    /// changed, moved or removed (empty: many; load the tree again).
    NotebookChanged { ids: Vec<String> },
    /// Rave's own calendars changed (the server's `routes::calendar`), here, on
    /// another device, by an agent or an invitation: `calendars` whose
    /// events or settings changed and `removed` the calendars that are gone
    /// (`rave:<id>`, as the calendar's quick list names them). The calendar
    /// loads again; nothing is notified.
    CalendarChanged { calendars: Vec<String>, removed: Vec<String> },
    /// Reading message `uid` in `folder` for bookings in its attachments
    /// (Wallet passes, barcodes; the server's `bookings::read_attachments`, after
    /// the message was opened or by the deep indexing) changed what it has:
    /// `count` the bookings it has now. The reading pane's card and
    /// "Happening soon" load again; nothing is notified. For a shared
    /// mailbox's folder, only the member whose reading it was (the bookings
    /// are in their own data).
    BookingsFound { folder: String, uid: u32, count: u32 },
    /// A shared mailbox's conversations changed for its members
    /// (the server's `shared_mailbox::assign`): assigned, unassigned or answered
    /// (`threads` their keys). `assigned` only in the copy to the member they
    /// were just assigned to by someone else, for the open Rave's notice
    /// (the push goes apart). Lists and the reading pane load the
    /// assignments again.
    SharedConversations {
        mailbox_id: i64,
        threads: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        assigned: Option<SharedAssigned>,
    },
    /// Who has a conversation of a shared mailbox open or is writing a reply
    /// there now (the server's `shared_mailbox::presence`): everyone present in the
    /// mailbox, the member themselves too. Never stored or notified.
    SharedPresence {
        mailbox_id: i64,
        people: Vec<Present>,
    },
    /// A new Matrix message in one of the user's rooms (feature `matrix`).
    #[cfg(feature = "matrix")]
    ChatMessage {
        room: String,
        room_name: Option<String>,
        sender: String,
        /// The sender's display name in the room, else `sender`.
        sender_name: String,
        /// Sent by the user (here, or from their phone through a bridge).
        own: bool,
        /// The bridged network (`whatsapp`, ...), `None` for Matrix.
        network: Option<String>,
        /// Plain text, always set (a file's name or caption for media).
        body: String,
        /// HTML (`org.matrix.custom.html`) as sent, unsanitized.
        formatted: Option<String>,
        msgtype: String,
        /// `message`, `media` (see `filename`) or `edit` (a correction of an
        /// earlier message, which keeps its place in the list).
        kind: String,
        /// A media message's file name.
        filename: Option<String>,
        event_id: String,
        /// The homeserver's timestamp, ms.
        ts: u64,
        /// A bridge's management room (its bridge id): its notices change
        /// a login's state in Settings → Chat, not the chat list.
        #[serde(skip_serializing_if = "Option::is_none")]
        bridge_room: Option<String>,
    },
    /// What the chat list shows of a room changed (last message, unread,
    /// name): the room as `GET /api/chat/rooms` lists it. At most one per
    /// room and second (feature `matrix`).
    #[cfg(feature = "matrix")]
    ChatRoomUpdate {
        room: serde_json::Value,
    },
    /// Something changed on an earlier message in a room (feature `matrix`):
    /// a reaction changed (`reaction`), a message was deleted (`redaction`),
    /// or its status changed (`receipt` or `delivery`). Open rooms reload
    /// their timeline without a notification.
    #[cfg(feature = "matrix")]
    ChatTimelineChange {
        room: String,
        kind: String,
    },
    /// A room's fresh page after a window was shown its cached one
    /// (feature `matrix`, `matrix::chat::timeline`): for the timeline asked
    /// with `back`, answered from the page rendered at `base` (its
    /// `as_of`). `messages` as the timeline route lists them, except that a
    /// message unchanged since `base` is only its event ID.
    #[cfg(feature = "matrix")]
    ChatTimelineFresh {
        room: String,
        back: usize,
        base: u64,
        messages: Vec<serde_json::Value>,
        utd: usize,
        prev_available: bool,
    },
    /// Who is typing in a room now (feature `matrix`): the people the
    /// homeserver lists, without the user and their own network accounts;
    /// empty when nobody is. Nothing is stored or notified.
    #[cfg(feature = "matrix")]
    ChatTyping {
        room: String,
        users: Vec<ChatTypingUser>,
    },
    /// The user is no longer in a room the chat list had (feature
    /// `matrix`): removed by someone, e.g. a bridge that deleted its portal.
    #[cfg(feature = "matrix")]
    ChatRoomGone {
        room: String,
    },
    /// A bridge login moved on (feature `matrix`, internal mode): a new QR or
    /// pairing code to show, a step that wants input, `complete`, or
    /// `error` (`{type: "error", errcode, error}`). `step` is the bridge's
    /// provisioning step as it came.
    #[cfg(feature = "matrix")]
    ChatBridgeLogin {
        bridge: String,
        login_id: String,
        step: serde_json::Value,
    },
}

/// A conversation assigned to the member ([`MailEvent::SharedConversations`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SharedAssigned {
    /// Who assigned it (their login).
    pub by: String,
    pub subject: String,
    /// Where it is (the folder's name, the same for every member) and its row.
    pub folder: String,
    pub uid: u32,
    /// How many conversations were assigned at once (`subject` is the first's).
    pub count: u32,
}

/// Someone typing in a chat ([`MailEvent::ChatTyping`]; rave-chat's at
/// `rave_chat::ChatTypingUser`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ChatTypingUser {
    pub user_id: String,
    /// The display name in the room, else the Matrix ID.
    pub name: String,
}

/// What a member of a shared mailbox is doing with a conversation (the
/// server's `shared_mailbox::presence::State`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresenceState {
    /// It is open (the reading pane or the full view).
    Viewing,
    /// A reply or forward to it is being written.
    Replying,
}

/// Someone present, as the members see it: one per member and
/// conversation (writing beats reading when they have several windows).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Present {
    pub login: String,
    pub thread: String,
    pub state: PresenceState,
}

/// Fan-out event bus: per-user broadcast channels.
///
/// Each user (keyed by `user_hash`) gets a `broadcast::Sender` that can have
/// multiple receivers (one per WebSocket connection). When all receivers are
/// dropped the channel is cleaned up.
pub struct EventBus {
    channels: RwLock<HashMap<String, broadcast::Sender<MailEvent>>>,
    /// Sees every event as it is published, before the sockets do.
    observer: Option<Observer>,
}

/// What sees every event published on a bus, listening or not (the
/// server's Web Push, set where `main` creates the bus).
pub type Observer = Arc<dyn Fn(&str, &MailEvent) + Send + Sync>;

impl EventBus {
    pub fn new() -> Self {
        Self {
            channels: RwLock::new(HashMap::new()),
            observer: None,
        }
    }

    /// The bus with `observer` seeing every event published on it.
    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Whether something observes the bus (for the log at start).
    pub fn observed(&self) -> bool {
        self.observer.is_some()
    }

    /// Subscribe to events for a user. Creates the channel if it doesn't exist.
    /// Returns a receiver that will receive all future events for this user.
    pub async fn subscribe(&self, user_hash: &str) -> broadcast::Receiver<MailEvent> {
        // Fast path: read lock.
        {
            let channels = self.channels.read().await;
            if let Some(tx) = channels.get(user_hash) {
                return tx.subscribe();
            }
        }

        // Slow path: write lock to insert.
        let mut channels = self.channels.write().await;
        let tx = channels
            .entry(user_hash.to_string())
            .or_insert_with(|| {
                let (tx, _) = broadcast::channel(64);
                tx
            });
        tx.subscribe()
    }

    /// Publish an event to all connected clients for a user.
    /// No-op if no one is listening.
    pub async fn publish(&self, user_hash: &str, event: MailEvent) {
        if let Some(observer) = &self.observer {
            observer(user_hash, &event);
        }
        let channels = self.channels.read().await;
        if let Some(tx) = channels.get(user_hash) {
            // Ignore error (no receivers connected).
            let _ = tx.send(event);
        }
    }

    /// Remove a user's channel even while sockets listen: they see it closed
    /// and end (see the server's `users::shutdown`).
    pub async fn drop_user(&self, user_hash: &str) {
        self.channels.write().await.remove(user_hash);
    }

    /// Remove a user's channel when no more connections exist.
    /// Called when the last WebSocket for a user disconnects.
    pub async fn cleanup(&self, user_hash: &str) {
        let mut channels = self.channels.write().await;
        if let Some(tx) = channels.get(user_hash) {
            // Only remove if no active receivers remain.
            if tx.receiver_count() == 0 {
                channels.remove(user_hash);
            }
        }
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn subscribe_and_publish() {
        let bus = Arc::new(EventBus::new());
        let mut rx: tokio::sync::broadcast::Receiver<MailEvent> = bus.subscribe("user1").await;

        bus.publish("user1", MailEvent::FolderStateChanged {
            folder: "INBOX".to_string(),
            count: 1,
            latest_sender: Some("alice@example.com".to_string()),
            latest_subject: Some("Hello".to_string()),
            latest_uid: Some(1),
        }).await;

        let event: MailEvent = rx.recv().await.unwrap();
        match event {
            MailEvent::FolderStateChanged { folder, count, .. } => {
                assert_eq!(folder, "INBOX");
                assert_eq!(count, 1);
            }
            _ => panic!("unexpected event type"),
        }
    }

    #[tokio::test]
    async fn publish_to_nonexistent_user_is_noop() {
        let bus = EventBus::new();
        // Should not panic.
        bus.publish("ghost", MailEvent::FolderUpdated { folder: None }).await;
    }

    #[tokio::test]
    async fn multiple_subscribers_receive_same_event() {
        let bus = Arc::new(EventBus::new());
        let mut rx1: tokio::sync::broadcast::Receiver<MailEvent> = bus.subscribe("user1").await;
        let mut rx2: tokio::sync::broadcast::Receiver<MailEvent> = bus.subscribe("user1").await;

        bus.publish("user1", MailEvent::FolderUpdated { folder: None }).await;

        let e1: MailEvent = rx1.recv().await.unwrap();
        assert!(matches!(e1, MailEvent::FolderUpdated { .. }));
        let e2: MailEvent = rx2.recv().await.unwrap();
        assert!(matches!(e2, MailEvent::FolderUpdated { .. }));
    }

    #[tokio::test]
    async fn cleanup_removes_empty_channel() {
        let bus = EventBus::new();
        let rx: tokio::sync::broadcast::Receiver<MailEvent> = bus.subscribe("user1").await;
        drop(rx);

        bus.cleanup("user1").await;

        let channels = bus.channels.read().await;
        assert!(!channels.contains_key("user1"));
    }

    #[tokio::test]
    async fn cleanup_keeps_channel_with_active_subscribers() {
        let bus = EventBus::new();
        let _rx: tokio::sync::broadcast::Receiver<MailEvent> = bus.subscribe("user1").await;

        bus.cleanup("user1").await;

        let channels = bus.channels.read().await;
        assert!(channels.contains_key("user1"));
    }

    #[test]
    fn board_added_says_joined_only_when_set() {
        let ev = |joined: bool| MailEvent::BoardUpdate { list_id: 4, kind: "added".into(), cards: vec![], by: None, column: None, title: joined.then(|| "Garden".to_string()), joined };
        let quiet = serde_json::to_value(ev(false)).unwrap();
        assert!(quiet["data"].get("joined").is_none() && quiet["data"].get("title").is_none(), "{quiet}");
        let told = serde_json::to_value(ev(true)).unwrap();
        assert_eq!(told["data"]["joined"], true);
        assert_eq!(told["data"]["title"], "Garden");
    }
}
