-- Recurring events: creating and editing series (one occurrence, this and
-- the following ones, or all of them).

-- Rave's own calendar. A series keeps its rule on the master row; a changed
-- occurrence is its own row (an override, as a VEVENT with RECURRENCE-ID):
-- id `<master id>_<original start, compact>`, series_id the master's id,
-- recurrence_id the original start as stored (`2026-03-26T09:00:00`). The
-- master's `exdates` lists removed occurrences the same way (JSON array).
ALTER TABLE calendar_events ADD COLUMN series_id TEXT;
ALTER TABLE calendar_events ADD COLUMN recurrence_id TEXT;
ALTER TABLE calendar_events ADD COLUMN exdates TEXT;
CREATE INDEX IF NOT EXISTS idx_calendar_events_series ON calendar_events(series_id);

-- Google: the instance's series (recurringEventId) and original start
-- (originalStartTime, as stored times), and whether you only have a guest's
-- copy (someone else organizes it and guests may not change it).
ALTER TABLE google_events ADD COLUMN recurring_event_id TEXT;
ALTER TABLE google_events ADD COLUMN original_start TEXT;
ALTER TABLE google_events ADD COLUMN guest_copy INTEGER NOT NULL DEFAULT 0;

-- The rule of a Google series (its master, which singleEvents=true never
-- lists), fetched when instances of it are synced.
CREATE TABLE IF NOT EXISTS google_series (
    account_id INTEGER NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    -- The RRULE value (`FREQ=WEEKLY;BYDAY=MO`), NULL when the master has none.
    rule TEXT,
    fetched_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, event_id)
);

-- Instances synced before these columns existed have no series: sync every
-- calendar again from the start.
UPDATE google_calendars SET sync_token = NULL;

DROP VIEW IF EXISTS remote_events;
CREATE VIEW remote_events AS
SELECT 'google:' || e.account_id || ':' || e.event_id AS id,
       'google' AS kind,
       e.ical_uid, e.summary, e.description, e.location, e.start_time, e.end_time, e.all_day,
       e.status, e.organizer, e.attendees, e.html_link, e.meeting_url, e.guests,
       c.color AS color,
       (c.access_role IN ('owner', 'writer')) AS writable,
       c.is_primary AS is_primary,
       (c.access_role = 'owner') AS is_owner,
       c.selected AS visible,
       COALESCE(e.reminders, c.default_reminders) AS reminders,
       c.summary AS calendar_name,
       s.rule AS recurrence,
       e.recurring_event_id AS series_id,
       e.guest_copy AS guest_copy
FROM google_events e
JOIN google_calendars c ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
LEFT JOIN google_series s ON s.account_id = e.account_id AND s.event_id = e.recurring_event_id
UNION ALL
SELECT 'cal:' || e.calendar_id || ':' || e.event_id AS id,
       s.kind AS kind,
       e.ical_uid, e.summary, e.description, e.location, e.start_time, e.end_time, e.all_day,
       e.status, e.organizer, e.attendees, NULL AS html_link, e.meeting_url, NULL AS guests,
       c.color AS color,
       c.writable AS writable,
       0 AS is_primary,
       0 AS is_owner,
       c.visible AS visible,
       CASE WHEN c.reminder_minutes IS NULL THEN NULL ELSE '[' || c.reminder_minutes || ']' END AS reminders,
       c.name AS calendar_name,
       NULL AS recurrence,
       NULL AS series_id,
       0 AS guest_copy
FROM cal_events e
JOIN cal_calendars c ON c.id = e.calendar_id
JOIN cal_sources s ON s.id = c.source_id;
