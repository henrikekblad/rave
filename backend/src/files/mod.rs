//! Files (issue #79): each user's own files and folders ("My files"). The
//! domain is the rave-files-app crate (`backend/crates/files-app`, over
//! rave-files), re-exported here at its old paths (`crate::files::ops`,
//! `crate::files::sharing`, `crate::files::db`, …); the API is
//! `crate::routes::files`.
//!
//! - [`filter_save`]: the filter action *Save attachments to Files*, which
//!   runs on new mail and stays with the mail core.
//! - [`FilesHost`]: the server's side of the Files routes (rave-files-app's
//!   `host::FilesHost`), installed by `hosts::install_all`.

pub use rave_files_app::files::*;
pub mod filter_save;

use crate::auth::session::SessionState;
use crate::error::AppError;

/// The server's side of the Files routes: mail folders' access (shared
/// mailboxes, agents), the administrators' re-authentication, chat files.
pub(crate) struct FilesHost;

impl rave_files_app::host::FilesHost for FilesHost {
    fn may_read_mail(&self, session: &SessionState, folder: &str) -> Result<(), AppError> {
        crate::routes::messages::may_read(session, folder)
    }

    fn reauthenticated(&self, ext: &axum::http::Extensions, session: &SessionState) -> bool {
        ext.get::<std::sync::Arc<crate::routes::admin::AdminState>>().is_some_and(|admin| admin.session_recently_authenticated(session))
    }

    #[cfg(feature = "matrix")]
    fn chat_file<'a>(&'a self, user: &'a str, room: &'a str, event_id: &'a str) -> futures::future::BoxFuture<'a, Result<rave_files_app::host::ChatFile, AppError>> {
        Box::pin(crate::routes::chat_media::chat_file(user, room, event_id))
    }
}
