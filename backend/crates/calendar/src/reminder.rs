//! A reminder that is due, as the calendar and the tasks hand it to the
//! push (the server's `calendar::reminders` collects them).

/// A reminder that is due: the event and how long before its start it fires.
#[derive(Debug, Clone, PartialEq)]
pub struct DueReminder {
    /// The event's id in Rave (`google:<account>:<event>`, `cal:<calendar>:<event>`
    /// or a local id).
    pub id: String,
    /// iCalendar UID, to remind once for a meeting seen in two calendars.
    pub ical_uid: Option<String>,
    pub title: String,
    /// Start, UTC RFC 3339 (`2026-12-03T09:00:00Z`).
    pub start: String,
    pub location: String,
    pub meeting_url: Option<String>,
    pub minutes_before: i64,
}

impl DueReminder {
    /// Identifies one reminder of one occurrence.
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.id, self.start, self.minutes_before)
    }
}
