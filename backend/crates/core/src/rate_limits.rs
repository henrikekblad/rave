//! The per-address rate limits of the routes (`GovernorLayer::new(limits.config(...))`),
//! keyed by the client address as `TRUSTED_PROXIES` says ([`crate::client_ip`]).

use std::time::Duration;

use tower_governor::governor::{GovernorConfig, GovernorConfigBuilder};

use crate::client_ip::RealIpKeyExtractor;

/// Per-address rate limits (`GovernorLayer::new(limits.config(...))`),
/// keyed by the client address as `TRUSTED_PROXIES` says.
#[derive(Clone)]
pub struct RateLimits {
    keys: RealIpKeyExtractor,
}

impl RateLimits {
    pub fn new(keys: RealIpKeyExtractor) -> Self {
        RateLimits { keys }
    }

    /// A bucket of `burst` requests per address, one more every `period`.
    pub fn config(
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
