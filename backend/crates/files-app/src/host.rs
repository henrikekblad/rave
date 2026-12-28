//! What the Files routes need of the server, which installs it at start and
//! with its router ([`install`]): who may read a mail folder (shared
//! mailboxes, agents' reach) for the mail attachments Files lists (and the
//! mail Notes captures, [`may_read_mail`]), whether
//! the user signed in again recently (the administrators' state), and a
//! chat message's file (the chat media routes).

use std::sync::{Arc, OnceLock};

use axum::http::Extensions;
#[cfg(feature = "matrix")]
use futures::future::BoxFuture;

use crate::auth::session::SessionState;
use crate::error::AppError;

/// A chat file as Files saves it or the previews convert it: bytes, type,
/// a clean name, and the chat account it was posted to.
#[cfg(feature = "matrix")]
pub struct ChatFile {
    pub data: Vec<u8>,
    pub mime: String,
    pub name: String,
    pub account: rave_chat::Account,
}

/// The server's side of the Files routes.
pub trait FilesHost: Send + Sync {
    /// Whether the session may read `folder` (a name): refused (404) in a
    /// shared mailbox the user is not a member of, or one an agent's token
    /// does not reach (the server's `messages::may_read`).
    fn may_read_mail(&self, session: &SessionState, folder: &str) -> Result<(), AppError>;
    /// Whether the user signed in again recently enough to shorten what a
    /// folder keeps (`ext`: the request's extensions).
    fn reauthenticated(&self, ext: &Extensions, session: &SessionState) -> bool;
    /// The file of an image, file, video or audio message in one of the
    /// user's chats (not a sticker), one the user may see.
    #[cfg(feature = "matrix")]
    fn chat_file<'a>(&'a self, user: &'a str, room: &'a str, event_id: &'a str) -> BoxFuture<'a, Result<ChatFile, AppError>>;
}

static HOST: OnceLock<Arc<dyn FilesHost>> = OnceLock::new();

/// Set the server's side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn FilesHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

/// [`FilesHost::may_read_mail`], for the other crates that take a mail from
/// a folder the web names (Notes' capture from mail, rave-notebook).
pub fn may_read_mail(session: &SessionState, folder: &str) -> Result<(), AppError> {
    host().may_read_mail(session, folder)
}

pub(crate) fn host() -> &'static dyn FilesHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// No server: no mail folder may be read, nobody signed in again, no chat.
struct NoServer;

impl FilesHost for NoServer {
    fn may_read_mail(&self, _: &SessionState, _: &str) -> Result<(), AppError> {
        Err(AppError::NotFound("Folder not found".into()))
    }

    fn reauthenticated(&self, _: &Extensions, _: &SessionState) -> bool {
        false
    }

    #[cfg(feature = "matrix")]
    fn chat_file<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Result<ChatFile, AppError>> {
        Box::pin(async { Err(AppError::NotFound("Chat is not available on this server".into())) })
    }
}
