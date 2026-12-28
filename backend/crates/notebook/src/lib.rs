//! Notes (#241): each user's notebook, over the user's database and the
//! Files store.
//!
//! - [`notebook`]: the notes' rows, links, the allowed HTML, Trilium's
//!   import, the Markdown export, notes captured from mail, the search
//!   index's upkeep (the index itself is rave-search's `notebook_index`),
//!   the notebook as the web and agents use it ([`notebook::ops`]) and the
//!   hourly sweep.
//! - [`web`]: the notebook's routes (`/api/notebook`), with the notes
//!   captured from mail.
//!
//! The server re-exports these at their old paths (`crate::notebook`,
//! `crate::routes::notebook`, `crate::routes::notebook_capture`), starts
//! the sweep from `main` as before (`notebook::spawn_sweep`) and merges the
//! routes in `app_routes`. Who may read a mail folder (capture from mail)
//! is the server's answer through rave-files-app's `FilesHost`. The moved
//! code is as it was: the modules below name the crates at the server's
//! paths.

pub mod notebook;
pub mod web;

/// Which of the server's features this crate was built with (the server's
/// `crate_features_match` test).
pub const FEATURES: &[(&str, bool)] = &[("ocr", cfg!(feature = "ocr"))];

/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// Search (rave-search), as in the server.
pub(crate) use rave_search as search;
/// Files and Immich (rave-files-app), as in the server.
pub(crate) use rave_files_app::{files, files_import, immich};
/// Office previews (rave-search), as in the server.
pub(crate) use rave_search::office_preview;
/// The folder ids the web sees (rave-core), as in the server.
pub(crate) use rave_core::folder_cipher;

/// The per-user databases (rave-db), as `crate::db` like in the server.
pub(crate) use rave_db as db;

/// The signed-in session (rave-core), as `crate::auth::session` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::session;
}

/// The real-time event bus (rave-core), as `crate::realtime` like in the server.
pub(crate) mod realtime {
    pub(crate) use rave_core::events;
}

/// Route registration (rave-core), as `crate::routes` like in the server.
pub(crate) mod routes {
    pub(crate) use rave_core::routes::{Demo, Routes};
    /// The route table's probes (rave-core's `test-support`).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) use rave_core::probe;
}
