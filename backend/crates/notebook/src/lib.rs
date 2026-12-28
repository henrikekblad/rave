//! Notes (#241): each user's notebook, over the user's database and the
//! Files store.
//!
//! - [`notebook`]: the notes' rows, links, the allowed HTML, Trilium's
//!   import, the Markdown export, notes captured from mail, the search
//!   index's upkeep (the index itself is rave-search's `notebook_index`),
//!   the notebook as the web and agents use it ([`notebook::ops`]) and the
//!   hourly sweep.
//!
//! The server re-exports this at its old path (`crate::notebook`) and
//! starts the sweep from `main` as before (`notebook::spawn_sweep`). The
//! moved code is as it was: the modules below name the crates at the
//! server's paths.

pub mod notebook;

/// Which of the server's features this crate was built with (the server's
/// `crate_features_match` test).
pub const FEATURES: &[(&str, bool)] = &[("ocr", cfg!(feature = "ocr"))];

/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// Search (rave-search), as in the server.
pub(crate) use rave_search as search;
/// Files (rave-files-app), as in the server.
pub(crate) use rave_files_app::{files, files_import};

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
