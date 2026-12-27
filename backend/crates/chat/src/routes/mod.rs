//! The chat routes' handlers (feature `matrix`): the server's
//! `routes::chat*` register them, with the session check, CSRF and the
//! demo's rules, and have the contract of each. They answer [`crate::ChatError`]s,
//! which the server answers as its own errors (`web`).

pub mod actions;
pub mod attachments;
pub mod chat;
pub mod compose;
pub mod history;
pub mod members;
pub mod new;
pub mod profile;
pub mod source;
pub mod typing;
