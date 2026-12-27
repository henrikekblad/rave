//! The privacy image proxy (rave-images' `image_proxy`, `crates/images`), at
//! its old path here. The routes are `routes::image_proxy`; `main` builds the
//! proxy (with the deleted users' gate), installs it when
//! `IMAGE_PROXY_ENABLED` is on and prunes its cache daily.

pub use rave_images::image_proxy::*;
