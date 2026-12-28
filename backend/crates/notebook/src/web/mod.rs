//! The notebook's routes (#241), each a routes module as in the server
//! (`pub fn routes() -> Routes`), which the server merges in `app_routes`
//! and re-exports at its old `crate::routes::` path:
//!
//! - [`notebook`]: `/api/notebook`, the notes, their tree, tags, revisions,
//!   attachments, day notes, the export and Trilium's import, with the
//!   Notes switch (`notebook::guard`).
//! - [`notebook_capture`]: notes made from the rest of Rave: the Inbox, a
//!   mail as a note, where the mail a note links to is now.

pub mod notebook;
pub mod notebook_capture;
