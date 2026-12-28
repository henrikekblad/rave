//! Files (issue #79): each user's own files and folders ("My files"). The
//! domain is the rave-files-app crate (`backend/crates/files-app`, over
//! rave-files), re-exported here at its old paths (`crate::files::ops`,
//! `crate::files::sharing`, `crate::files::db`, …); the API is
//! `crate::routes::files`.
//!
//! - [`filter_save`]: the filter action *Save attachments to Files*, which
//!   runs on new mail and stays with the mail core.

pub use rave_files_app::files::*;
pub mod filter_save;
