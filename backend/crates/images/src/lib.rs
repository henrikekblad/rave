//! Images from outside the mailbox (#241), as the server's modules were:
//!
//! - [`image_proxy`]: the privacy image proxy for remote images in mail (the
//!   rewritten HTML, signed `/api/img/...` URLs, the per-user cache and its
//!   prune, prefetching new mail's images, the guarded fetch other images use).
//! - [`avatars`]: sender images (BIMI, Gravatar/Libravatar, website icons),
//!   looked up and cached per user with the proxy's client.
//! - [`remote_images`]: the user's choice of what loads by itself (proxy,
//!   known senders, never) and the allow list.
//!
//! They need the link proxy's signatures and key files (rave-core), the
//! per-user databases and the deleted users' gate (rave-db), and the guarded
//! resolver, registrable domains and DNS lookups (rave-mail). The server
//! re-exports each at its old path, keeps the routes (`routes::image_proxy`,
//! `routes::avatars`, `routes::remote_images`) and installs the proxy and the
//! sender images' service in `main` (`IMAGE_PROXY_ENABLED`, `AVATARS_ENABLED`).

pub mod avatars;
pub mod image_proxy;
pub mod remote_images;
