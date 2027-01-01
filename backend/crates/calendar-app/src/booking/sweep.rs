//! The booking pages' background work: every hour, each page owner's
//! unconfirmed bookings whose hold ran out are expired, and a week after
//! that lose what their bookers wrote and their confirmation link
//! ([`super::store::expire`]). Booking and the owner's list of bookings do
//! it too, but a page nobody books or looks at again would otherwise keep
//! the answers and guests for good. Not in the demo.

use std::time::Duration;

use chrono::Utc;

use super::store;
use crate::db;
use rave_app::Services;

/// How often the sweep looks.
const EVERY: Duration = Duration::from_secs(3600);

/// Start the sweep.
pub fn spawn(services: Services) {
    if services.config.demo.mode {
        return;
    }
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            run_once(&services).await;
        }
    });
}

/// One pass: every owner of a booking page.
pub async fn run_once(services: &Services) {
    let owners = match db::server::with_server_db(&services.server_db, store::page_owners).await {
        Ok(o) => o,
        Err(e) => {
            tracing::warn!(error = %e, "Booking sweep: reading the pages' owners failed");
            return;
        }
    };
    let now = Utc::now().timestamp();
    for owner in owners {
        if let Err(e) = db::pool::with_user_db(&services.db_pool_manager, &owner, move |c| db::write_atomic(c, |c| store::expire(c, now))).await {
            tracing::warn!(error = %e, "Booking sweep: expiring bookings failed");
        }
    }
}
