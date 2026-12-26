//! Rave's chat without the server around it (feature `matrix`,
//! docs/design/matrix-chat.md): what a room is and shows in the chat list
//! (`rooms`, `special`, `names`), per-room notification levels and snoozes
//! (`mute`), personal history removal (`history`), media and large uploads
//! (`media`, `upload`, `unkept`), the bridges' provisioning API and internal
//! mode (`bridges`, `internal`), device verification (`verify`), sync
//! supervision (`supervise`) and slow-request timing (`timing`).
//!
//! The server re-exports these at their old paths (`crate::matrix::rooms`,
//! …). The clients themselves (`MatrixManager`, its sync and push), external
//! accounts, the chat search index, shared boards, the routes and the
//! agents' tools stay there: they need its state, search engine, push and
//! tasks. Without `matrix` only the plain types below are built.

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

// Also without `matrix`: the server's tests turn `test-support` on in any build.
#[cfg(any(test, feature = "test-support"))]
pub mod bridge_mock;
#[cfg(feature = "matrix")]
pub mod bridges;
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
}
