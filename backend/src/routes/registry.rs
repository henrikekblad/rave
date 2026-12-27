//! Route registration: [`Routes`] and [`Demo`] are rave-core's
//! (`rave_core::routes`, with the demo's declarations and `authed`, whose
//! session check `hosts::install_all` installs); the per-address rate limits are
//! the server's, keyed by its client address rule.

use std::time::Duration;

use tower_governor::governor::{GovernorConfig, GovernorConfigBuilder};

pub(crate) use rave_core::routes::{Demo, Routes};

use super::RealIpKeyExtractor;

/// Per-address rate limits (`GovernorLayer::new(limits.config(...))`),
/// keyed by the client address as `TRUSTED_PROXIES` says.
#[derive(Clone)]
pub(crate) struct RateLimits {
    keys: RealIpKeyExtractor,
}

impl RateLimits {
    pub(crate) fn new(keys: RealIpKeyExtractor) -> Self {
        RateLimits { keys }
    }

    /// A bucket of `burst` requests per address, one more every `period`.
    pub(crate) fn config(
        &self,
        period: Duration,
        burst: u32,
    ) -> GovernorConfig<RealIpKeyExtractor, ::governor::middleware::NoOpMiddleware> {
        GovernorConfigBuilder::default()
            .key_extractor(self.keys.clone())
            .period(period)
            .burst_size(burst)
            .finish()
            .expect("valid governor config")
    }
}
