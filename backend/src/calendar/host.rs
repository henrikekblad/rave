//! The server's side of the calendar (rave-calendar-app's `CalendarHost`),
//! installed by `hosts::install_all`: an answer to an invitation of a
//! CalDAV calendar whose server does not schedule goes to the organizer by
//! mail (`messages::invite::mail_reply`).

use futures::future::BoxFuture;
use rave_app::Services;

use crate::auth::session::SessionState;
use crate::calendar::events::MailGate;
use crate::calendar::invite::PartStat;
use crate::error::AppError;

pub struct CalendarHost;

impl rave_calendar_app::host::CalendarHost for CalendarHost {
    fn mail_reply<'a>(
        &'a self,
        services: &'a Services,
        session: &'a SessionState,
        ics: &'a str,
        attendee: &'a str,
        answer: PartStat,
        gate: Option<&'a MailGate>,
    ) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(crate::messages::invite::mail_reply(services, session, ics, attendee, answer, gate))
    }
}
