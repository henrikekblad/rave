//! The polls' background work: every five minutes, the polls whose time
//! has come (`poll_links.due_at` in the server database) get their
//! reminders, close at their deadline (picking the time by themselves where
//! they do), or go [`super::KEEP_DAYS`] after their last time
//! ([`super::flow::tick`]). Not in the demo.

use std::time::Duration;

use chrono::Utc;

use super::{flow, store};
use crate::db;
use rave_app::Services;

/// How often the sweep looks.
const EVERY: Duration = Duration::from_secs(300);
/// Polls looked at in one pass (the rest in the next).
const BATCH: usize = 200;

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

/// One pass: every poll due by now.
pub async fn run_once(services: &Services) {
    let now = Utc::now().timestamp();
    let due = match db::server::with_server_db(&services.server_db, move |c| store::due(c, now, BATCH)).await {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(error = %e, "Poll sweep: reading the polls due failed");
            return;
        }
    };
    for (slug, owner_hash, owner_login) in due {
        flow::tick(services, &slug, &owner_hash, &owner_login).await;
    }
}
