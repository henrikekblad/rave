//! Rave's chat without the server around it (feature `matrix`,
//! docs/design/matrix-chat.md): what a room is and shows in the chat list
//! (`rooms`, `special`, `names`), per-room notification levels and snoozes
//! (`mute`), personal history removal (`history`), media and large uploads
//! (`media`, `upload`, `unkept`), the bridges' provisioning API and internal
//! mode (`bridges`, `internal`), device verification (`verify`), sync
//! supervision (`supervise`) and slow-request timing (`timing`).
//!
//! The clients themselves are here too: the manager (`manager`: one SDK
//! client per user and account, their sync, the events they hand on, push
//! and webhooks), external accounts (`external`), rooms removed without sync
//! saying so (`gone`), the kept newest pages of rooms (`pages`), filling the
//! chat search index (`index`) and what the chat routes and the agents'
//! tools do in a room (`chat`). What they need of the server around them
//! goes through [`host::ChatHost`], which the server installs at startup.
//!
//! The server re-exports these at their old paths (`crate::matrix::rooms`,
//! …). Without `matrix` only the plain types below are built.

use serde::Serialize;

/// One person the user has a chat with, as chat knows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatPerson {
    /// Their Matrix ID.
    pub user_id: String,
    /// Their name in chat (the network's, not a contact's).
    pub name: String,
    /// `whatsapp`, `signal`, `telegram`, `slack`, ... or `matrix`.
    pub network: String,
    /// Their picture as a Rave URL (under `/api`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// The room type (`m.room.create` `type`) of a shared task board.
pub const BOARD_ROOM_TYPE: &str = "se.sensnology.rave.board";

/// Shared boards a user may be on at most.
pub const MAX_SHARED_BOARDS: i64 = 50;

/// The error code when that many are reached.
pub const BOARD_LIMIT: &str = "BOARD_LIMIT";

/// In a data directory moved to another name: the name it had, which its
/// chat secrets stay bound to (see `manager::MatrixManager`).
pub const CHAT_OWNER_FILE: &str = "matrix-owner";

/// A new chat message from someone else, for the user's webhooks (metadata
/// only: never its text or a file name).
#[derive(Debug, Clone, Default)]
pub struct ChatMeta {
    pub account: String,
    pub room: String,
    pub room_name: Option<String>,
    pub network: Option<String>,
    pub direct: bool,
    pub encrypted: bool,
    pub event_id: String,
    pub sender: String,
    pub sender_name: String,
    pub msgtype: String,
    pub has_attachment: bool,
    pub mention: bool,
    pub reply_to_own: bool,
    pub thread: Option<String>,
    pub reply_to: Option<String>,
    pub notify: bool,
    pub ts: u64,
}

/// A chat room as the Chat icon and the app badge count it (the server's
/// `unread_badge::chat_room_badge`).
pub struct ChatBadgeRoom<'a> {
    pub notify: &'a str,
    pub low_priority: bool,
    pub network: Option<&'a str>,
    pub logins: &'a [String],
    pub unread: u64,
    pub notifications: u64,
}

/// A chat message (or the file it carries) as the chat search index holds
/// it, and the removals it takes (the server's `search::chat`).
pub mod search_doc;

/// Whether a file message has a small thumbnail for a list, one that never
/// needs the original: a picture's or video's thumbnail from the sender
/// (`info.thumbnail_url`, or `info.thumbnail_file` in an encrypted room), or
/// for a plain (unencrypted) picture the homeserver's. A HEIC picture only
/// with the sender's JPEG thumbnail or the homeserver's (served only when it
/// is a JPEG).
pub fn list_thumbnail(msgtype: &str, content: &serde_json::Value, heic: bool) -> bool {
    let info = &content["info"];
    let sender = info["thumbnail_file"]["url"].as_str().is_some_and(|u| u.starts_with("mxc://"))
        || info["thumbnail_url"].as_str().is_some_and(|u| u.starts_with("mxc://"));
    let sender_ok = sender && (!heic || info["thumbnail_info"]["mimetype"].as_str() == Some("image/jpeg"));
    let plain = !content["file"].is_object() && content["url"].as_str().is_some_and(|u| u.starts_with("mxc://"));
    match msgtype {
        "m.image" => sender_ok || plain,
        "m.video" => sender,
        _ => false,
    }
}


// Also without `matrix`: the server's tests turn `test-support` on in any build.
#[cfg(any(test, feature = "test-support"))]
pub mod bridge_mock;
#[cfg(feature = "matrix")]
pub mod bridges;
#[cfg(feature = "matrix")]
pub mod chat;
#[cfg(feature = "matrix")]
pub mod error;
#[cfg(feature = "matrix")]
pub mod external;
#[cfg(feature = "matrix")]
pub mod gone;
#[cfg(feature = "matrix")]
pub mod handle;
#[cfg(feature = "matrix")]
pub mod host;
#[cfg(feature = "matrix")]
pub mod index;
#[cfg(feature = "matrix")]
pub mod manager;
#[cfg(feature = "matrix")]
pub mod pages;
#[cfg(feature = "matrix")]
pub mod routes;
#[cfg(feature = "matrix")]
pub mod web;
#[cfg(feature = "matrix")]
pub mod history;
#[cfg(feature = "matrix")]
pub mod internal;
#[cfg(feature = "matrix")]
pub mod media;
#[cfg(feature = "matrix")]
pub mod mute;
#[cfg(feature = "matrix")]
pub mod names;
#[cfg(feature = "matrix")]
pub mod rooms;
#[cfg(feature = "matrix")]
pub mod special;
#[cfg(feature = "matrix")]
pub mod supervise;
#[cfg(feature = "matrix")]
pub mod timing;
#[cfg(feature = "matrix")]
pub mod unkept;
#[cfg(feature = "matrix")]
pub mod upload;
#[cfg(feature = "matrix")]
pub mod verify;

#[cfg(feature = "matrix")]
pub use self::with_matrix::*;
#[cfg(feature = "matrix")]
pub use self::error::ChatError;
#[cfg(feature = "matrix")]
pub use self::manager::{global, init, InitArgs, MatrixManager, Removal, SyncStats, UserClient, Viewing, CHAT_OFF};

#[cfg(feature = "matrix")]
mod with_matrix {
    /// Which of a user's Matrix accounts: the main one (internal mode's, on
    /// Rave's own homeserver) or their own account on another homeserver.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Account {
        #[default]
        Main,
        External,
    }

    impl Account {
        pub fn as_str(self) -> &'static str {
            match self {
                Account::Main => "main",
                Account::External => "external",
            }
        }

        /// The store directory in the user's data directory.
        pub fn dir_name(self) -> &'static str {
            match self {
                Account::Main => "matrix",
                Account::External => "matrix-ext",
            }
        }
    }

    /// The start of a user's hash, for log lines.
    pub fn short(user: &str) -> &str {
        &user[..user.len().min(8)]
    }

    pub fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    /// Whether a room is a shared task board (left out of the chat list,
    /// its badge, push and search).
    pub fn is_board(room: &matrix_sdk::Room) -> bool {
        room.room_type().is_some_and(|t| t.to_string() == super::BOARD_ROOM_TYPE)
    }

    /// Where a room's new summary goes for the user's open chat lists: the
    /// server's event bus (`ChatRoomUpdate`).
    pub trait RoomUpdates: Send + Sync {
        fn room_update<'a>(&'a self, user: &'a str, room: serde_json::Value) -> futures::future::BoxFuture<'a, ()>;
    }

    /// Someone typing in a chat (`ChatEvent::Typing`).
    #[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
    pub struct ChatTypingUser {
        pub user_id: String,
        /// The display name in the room, else the Matrix ID.
        pub name: String,
    }

    /// A chat message to push (the host's `push_chat`).
    #[derive(Debug, Default)]
    pub struct ChatPush<'a> {
        pub room_id: &'a str,
        pub room: &'a str,
        /// The sender's name and Matrix id.
        pub sender: &'a str,
        pub sender_id: &'a str,
        /// The text to preview: None when the message could not be decrypted
        /// (then nothing of it is shown, pictures included).
        pub body: Option<&'a str>,
        /// A group conversation, not one person.
        pub group: bool,
        /// The sender's avatar: their account (`main`, `external`) and `mxc://`.
        pub avatar: Option<(&'a str, String)>,
        /// The message's event id, when it is a picture or video with a
        /// thumbnail to show.
        pub picture: Option<&'a str>,
        /// The message's event id (the notification's Mark as read, #170).
        pub event_id: &'a str,
    }

    /// Where a chat message comes from, for the per-network and per-login
    /// notification settings: the room's network (`None`: a Matrix room not
    /// bridged) and the user's network logins it is in.
    pub struct ChatSource<'a> {
        pub network: Option<&'a str>,
        pub logins: &'a [String],
        /// A status update room (WhatsApp's status broadcast, #152): only
        /// while the user shows status updates.
        pub status_broadcast: bool,
    }
}

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix"))];
