//! Route registration: [`Routes`] and [`Demo`] are rave-core's
//! (`rave_core::routes`, with the demo's declarations and `authed`, whose
//! session check `hosts::install_all` installs), and so are the per-address
//! rate limits (`rave_core::rate_limits`), keyed by its client address rule.

pub(crate) use rave_core::rate_limits::RateLimits;
pub(crate) use rave_core::routes::{Demo, Routes};
