//! The tasks' and boards' routes (below `/api/tasks`), each a routes module
//! as in the server (`pub fn routes() -> Routes`), which the server
//! registers and re-exports at its old `crate::routes::` path.

#[cfg(feature = "matrix")]
pub mod boards;
pub mod task_comments;
pub mod task_marks;
pub mod task_seen;
pub mod tasks;
