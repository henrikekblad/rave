//! What pushes need of the server, which installs it at start and with its
//! router ([`install`], `hosts::install_all`): the contact whose photo a mail
//! sender has (`contacts::lookup::sender_photo`, over the user's address
//! books and contacts) and the app badge's unread count (`unread_badge`:
//! mail, shared mailboxes left out, and chat).

use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use rusqlite::Connection;

use crate::db::DbError;
use crate::db::pool::DbPoolManager;

/// The badge's count and the chat rooms that count in it (None without chat).
pub type UnreadRooms = (u32, Option<Vec<String>>);

/// The server's side of pushes.
pub trait PushHost: Send + Sync {
    /// The user's contact whose photo the sender `address` has, if any:
    /// only the user's own contacts, nothing fetched.
    fn sender_photo(&self, conn: &Connection, address: &str) -> Result<Option<String>, DbError>;
    /// The app badge's count (unread mail, and with chat unread chat
    /// messages), as `/api/badge` answers it.
    fn unread<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str) -> BoxFuture<'a, Result<u32, String>>;
    /// [`Self::unread`], and the ids of the chat rooms that count in it
    /// (None without chat).
    fn unread_with_rooms<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str) -> BoxFuture<'a, Result<UnreadRooms, String>>;
}

static HOST: OnceLock<Arc<dyn PushHost>> = OnceLock::new();

/// Set the server's side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn PushHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

pub(crate) fn host() -> &'static dyn PushHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// No server: no contact photos, and no count (the push goes without one).
struct NoServer;

impl PushHost for NoServer {
    fn sender_photo(&self, _: &Connection, _: &str) -> Result<Option<String>, DbError> {
        Ok(None)
    }
    fn unread<'a>(&'a self, _: &'a DbPoolManager, _: &'a str) -> BoxFuture<'a, Result<u32, String>> {
        Box::pin(async { Err("no server to count unread mail".to_string()) })
    }
    fn unread_with_rooms<'a>(&'a self, _: &'a DbPoolManager, _: &'a str) -> BoxFuture<'a, Result<UnreadRooms, String>> {
        Box::pin(async { Err("no server to count unread mail".to_string()) })
    }
}

/// For this crate's tests: a server that counts the unread mail of every
/// subscribed folder (as the badge does for a plain mailbox) and has no
/// contact photos.
#[cfg(test)]
pub(crate) fn install_for_tests() {
    struct TestServer;
    impl TestServer {
        async fn count(pool: &DbPoolManager, user: &str) -> Result<u32, String> {
            crate::db::pool::with_user_db(pool, user, |conn| {
                Ok(crate::db::folders::get_all_folders(conn)?.iter().filter(|f| f.is_subscribed).map(|f| f.unread_count).sum())
            })
            .await
        }
    }
    impl PushHost for TestServer {
        fn sender_photo(&self, _: &Connection, _: &str) -> Result<Option<String>, DbError> {
            Ok(None)
        }
        fn unread<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str) -> BoxFuture<'a, Result<u32, String>> {
            Box::pin(Self::count(pool, user))
        }
        fn unread_with_rooms<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str) -> BoxFuture<'a, Result<UnreadRooms, String>> {
            Box::pin(async move { Ok((Self::count(pool, user).await?, None)) })
        }
    }
    install(Arc::new(TestServer));
}
