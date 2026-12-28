//! What the calendar needs of the server, which installs it at start and
//! with its router ([`install`], `hosts::install_all`): the mail side of an
//! invitation's answer (`messages::invite::mail_reply`: the iMIP REPLY sent
//! to the organizer as one of the user's identities, through the server's
//! send path). Mail queued in the outbox wakes the user's outbox worker
//! through `Services::outbox` (rave-app) instead, which every
//! `AppServices` carries for its own worker.

use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use rave_app::Services;

use crate::auth::session::SessionState;
use crate::calendar::events::MailGate;
use crate::calendar::invite::PartStat;
use crate::error::AppError;

/// The server's side of the calendar.
pub trait CalendarHost: Send + Sync {
    /// Mail the iMIP REPLY for `ics` (an event in a CalDAV calendar whose
    /// server does not schedule) to its organizer, as the identity
    /// `attendee`; an agent's answer passes `gate` first. The organizer's
    /// address.
    fn mail_reply<'a>(
        &'a self,
        services: &'a Services,
        session: &'a SessionState,
        ics: &'a str,
        attendee: &'a str,
        answer: PartStat,
        gate: Option<&'a MailGate>,
    ) -> BoxFuture<'a, Result<String, AppError>>;
}

static HOST: OnceLock<Arc<dyn CalendarHost>> = OnceLock::new();

/// Set the server's side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn CalendarHost>) {
    let _ = HOST.set(h);
}

/// Whether the server's side was installed (the server refuses to start
/// without it, `hosts::missing`).
pub fn installed() -> bool {
    HOST.get().is_some()
}

pub(crate) fn host() -> &'static dyn CalendarHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// No server: no mail goes out (the answer is refused).
struct NoServer;

impl CalendarHost for NoServer {
    fn mail_reply<'a>(
        &'a self,
        _: &'a Services,
        _: &'a SessionState,
        _: &'a str,
        _: &'a str,
        _: PartStat,
        _: Option<&'a MailGate>,
    ) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async { Err(AppError::ServiceUnavailable("No server to send the reply".to_string())) })
    }
}
