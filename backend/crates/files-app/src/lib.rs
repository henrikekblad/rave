//! Files as the application has it (#241): a signed-in user's files and
//! what keeps them, over rave-files (the rows, the blob store, names and
//! the like).
//!
//! - [`files`]: the placement checks and the hourly sweep, a user's files
//!   as the web, WebDAV and agents change and find them ([`files::ops`]),
//!   sharing and its views, thumbnails, the text for search and the page
//!   counts, *Make scans searchable* and its jobs, document fields' rules
//!   and payment details, the external people's digest, `files-move`
//!   ([`files::relocate`]).
//! - [`files_import`]: imports into Files: Google Drive, a Takeout archive,
//!   a Paperless-ngx server; jobs that resume after a restart.
//! - [`immich`]: an Immich server's photos, browsed and saved to Files.
//! - [`webdav`]: the handlers of `/dav/files/`.
//! - [`web`]: Files' routes (`/api/files` and the rest a signed-in user
//!   has, public links' `/api/public/files`), with the previews' answers.
//! - [`host`]: what the routes need of the server (`FilesHost`): who may
//!   read a mail folder, a recent re-authentication, a chat's file.
//!
//! The server re-exports these at their old paths (`crate::files::*` with
//! its filter action `files::filter_save`, `crate::files_import`,
//! `crate::immich`, `crate::routes::files*`), starts them from `main` as
//! before (`files::spawn_sweep`, `files::sharing::spawn_prune`,
//! `files::text::spawn`, `files_import::spawn_resume`,
//! `files::docs::auto::init`, `files::searchable::init`,
//! `files::searchable_job::init`, `immich::init`,
//! `files_import::paperless_api::init`, `files::relocate::cli`), merges the
//! routes in `app_routes`, installs the host, and keeps saving from mail,
//! the administrators' retention routes, the routes of people outside Rave
//! and the `/dav` dispatcher, which checks the app password and hands
//! `/dav/files/` to [`webdav::files`]. The moved code is as it was: the
//! modules below name the crates at the server's paths.

pub mod files;
pub mod files_import;
pub mod host;
pub mod immich;
pub mod web;
pub mod webdav;

/// Which of the server's features this crate was built with (the server's
/// `crate_features_match` test).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix")), ("ocr", cfg!(feature = "ocr"))];

/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// The folder ids the web sees (rave-core), as in the server.
pub(crate) use rave_core::folder_cipher;
/// Sealed secrets (rave-core), as in the server.
pub(crate) use rave_core::secret_box;
/// `DATA_DIR/rave.lock` (rave-core), as in the server.
pub(crate) use rave_core::data_lock;
/// The Activity log's kinds (rave-fetch), as in the server.
pub(crate) use rave_fetch::activity_log;
/// Tag names from keywords (rave-sieve), as in the server.
pub(crate) use rave_sieve::tag_keywords;
/// The guarded client for servers users name (rave-mail), as in the server.
pub(crate) use rave_mail::net_guard;
/// Search and its readers (rave-search), as in the server.
pub(crate) use rave_search as search;
pub(crate) use rave_search::{ocr, office_preview, video_transcode};
/// The usage counters (rave-db), as in the server.
pub(crate) use rave_db::internal_stats;
/// Mail folders' kinds (rave-db), as in the server.
pub(crate) use rave_db::folder_kind;
/// Other accounts' sources (rave-fetch), as `crate::fetch` like in the server.
pub(crate) use rave_fetch as fetch;
/// Chat (rave-chat), as `crate::matrix` like in the server.
#[cfg(feature = "matrix")]
pub(crate) use rave_chat as matrix;

/// A mail attachment's risks (rave-files), as `crate::messages` like in the server.
pub(crate) mod messages {
    pub(crate) use rave_files::attachment_risk;
}

/// Sharing lookups that missed (rave-core), as `crate::sharing` like in the server.
pub(crate) mod sharing {
    pub(crate) use rave_core::lookup_misses;
}

/// The per-user and server databases (rave-db), as `crate::db` like in
/// the server.
pub(crate) mod db {
    pub use rave_db::*;

    /// The background jobs' table (rave-db's), read as the server reads it
    /// for a kind that is not a bulk job (no undo).
    pub mod tag_jobs {
        pub use rave_db::tag_jobs::*;

        use rave_db::DbResult;
        use rusqlite::Connection;

        /// A job with its plan.
        pub fn get_job(conn: &Connection, id: &str) -> DbResult<Option<JobRow>> {
            rave_db::tag_jobs::get_job(conn, id, no_undo)
        }

        /// The jobs of `kind` (at most 50), newest first.
        pub fn list_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
            rave_db::tag_jobs::list_of_kind(conn, kind, no_undo)
        }
    }
}

/// The signed-in session (rave-core) and the user's data directory
/// (rave-db), as `crate::auth::*` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::csrf;
    pub(crate) use rave_core::session;
    #[cfg(test)]
    pub(crate) use rave_db::user_data;
}

/// The guarded HTTP client (rave-core) and Google accounts (rave-sync), as
/// `crate::calendar::*` like in the server.
pub(crate) mod calendar {
    pub(crate) use rave_core::http;
    pub(crate) use rave_sync::calendar::google;
}

/// The server's key files (rave-core), as `crate::link_proxy` like in the server.
pub(crate) mod link_proxy {
    pub(crate) use rave_core::key_file::load_or_create_key_file;
}

/// A URL as logged (rave-core), as `crate::webhooks` like in the server.
pub(crate) mod webhooks {
    pub(crate) use rave_core::http::url_display;
}

/// The language of a user's texts (rave-core), as `crate::push_text` like
/// in the server.
pub(crate) mod push_text {
    pub(crate) use rave_core::lang::{lang_for, supported};
}

/// The saved searches' table (rave-prefs), route registration and the
/// per-address rate limits (rave-core), as `crate::routes` like in the server.
pub(crate) mod routes {
    pub(crate) use rave_core::rate_limits::RateLimits;
    pub(crate) use rave_core::routes::{Demo, Routes};
    pub(crate) use rave_prefs::saved_searches;
    /// The route table's probes (rave-core's `test-support`).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) use rave_core::probe;
}

/// The real-time event bus (rave-core), as `crate::realtime` like in the server.
pub(crate) mod realtime {
    pub(crate) use rave_core::events;
}

/// WebDAV's XML escaping (rave-files), as `crate::dav` like in the server.
pub(crate) mod dav {
    pub(crate) use rave_files::webdav::escape;
}
