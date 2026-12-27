//! What the board code needs of the server, which installs it at start
//! and with its router ([`install`]): who may read a mail folder (shared mailboxes,
//! agents' reach), Google Tasks (`tasks::google`, over the server's Google
//! accounts), telling the user's open Rave that a board's changes were seen
//! (the event bus), and the chat routes' slow-request log (`matrix::timing`).

use std::sync::{Arc, OnceLock};

use axum::extract::{MatchedPath, Request};
use axum::http::Extensions;
use axum::middleware::Next;
use axum::response::Response;
use futures::future::BoxFuture;
use rusqlite::Connection;
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::db::DbResult;
use crate::db::pool::DbPoolManager;
use crate::error::AppError;
use crate::tasks::TaskError;
use crate::tasks::store::CardList;

/// A Google account's tasks as Settings shows them.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct GoogleTasksView {
    pub enabled: bool,
    /// pending | ok | error | needs_scope (null while off)
    pub status: Option<String>,
    pub error: Option<String>,
    /// `api_disabled`: the Tasks API is not enabled in the Google Cloud
    /// project of Rave's OAuth client; `error_detail` is the console page
    /// that enables it. `sign_in`: Google refused the account's sign-in;
    /// signing in again fixes it. Read from `error` (no column of its own).
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub last_ok_at: Option<i64>,
    pub lists: Vec<CardList>,
}

/// Google Tasks of a Google account switched on and off (the server's
/// `tasks::google::GoogleTasks`).
pub trait GoogleSwitch: Send + Sync {
    /// Google Tasks on or off for the account (`keep`: switched off, its
    /// tasks stay as a list of Rave's own). True: the account still needs
    /// the Tasks scope.
    fn set_enabled<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, account: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>>;
    /// One of the account's task lists on or off. False: no such list.
    fn set_list<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, account: i64, list: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>>;
}

/// The server's side of the board code.
pub trait BoardsHost: Send + Sync {
    /// Whether the session may read `folder` (a name): refused (404) in a
    /// shared mailbox the user is not a member of, or one an agent's token
    /// does not reach (the server's `messages::may_read`).
    fn may_read(&self, session: &SessionState, folder: &str) -> Result<(), AppError>;
    /// Fetch Google's task changes in the background (at most once a minute).
    fn google_sync_soon(&self, pool: &Arc<DbPoolManager>, user: &str);
    /// Google Tasks, when Google is set up on this server.
    fn google(&self) -> Option<Box<dyn GoogleSwitch>>;
    /// The Google account's tasks as Settings shows them.
    fn google_view(&self, conn: &Connection, account: i64) -> DbResult<GoogleTasksView>;
    /// Tell the user's open Rave (every window and device) that a shared
    /// board's changes were seen (`BoardUpdate` `seen`, on the event bus in
    /// the request's extensions).
    fn board_seen<'a>(&'a self, extensions: &'a Extensions, user: &'a str, list_id: i64) -> BoxFuture<'a, ()>;
    /// The chat routes' middleware that logs slow requests (`matrix::timing`).
    fn slow_requests(&self, matched: Option<MatchedPath>, req: Request, next: Next) -> BoxFuture<'static, Response>;
}

static HOST: OnceLock<Arc<dyn BoardsHost>> = OnceLock::new();

/// Set the server's side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn BoardsHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

pub(crate) fn host() -> &'static dyn BoardsHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// The server's slow-request log on the board routes ([`BoardsHost::slow_requests`]).
pub async fn slow_requests(matched: Option<MatchedPath>, req: Request, next: Next) -> Response {
    host().slow_requests(matched, req, next).await
}

/// No server: no Google, no one to tell, and no mail folder may be read
/// (who may cannot be known without it: refused, never allowed).
struct NoServer;

impl BoardsHost for NoServer {
    fn may_read(&self, _: &SessionState, _: &str) -> Result<(), AppError> {
        Err(AppError::NotFound("Folder not found".into()))
    }
    fn google_sync_soon(&self, _: &Arc<DbPoolManager>, _: &str) {}
    fn google(&self) -> Option<Box<dyn GoogleSwitch>> {
        None
    }
    fn google_view(&self, _: &Connection, _: i64) -> DbResult<GoogleTasksView> {
        Ok(GoogleTasksView::default())
    }
    fn board_seen<'a>(&'a self, _: &'a Extensions, _: &'a str, _: i64) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn slow_requests(&self, _: Option<MatchedPath>, req: Request, next: Next) -> BoxFuture<'static, Response> {
        Box::pin(next.run(req))
    }
}
