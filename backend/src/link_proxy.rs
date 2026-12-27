//! The link proxy (rave-core's `link_proxy`: signed `/api/link/{user}`
//! URLs for the links in mail), and the key files it and the other secrets
//! derive from (`rave_core::key_file`), at their old paths here.

pub use rave_core::link_proxy::*;

pub use rave_core::key_file::load_or_create_key_file;
pub(crate) use rave_core::key_file::{tighten_secret_file, write_new_secret_file};
