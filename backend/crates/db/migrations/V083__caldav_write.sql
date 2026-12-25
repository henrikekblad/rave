-- CalDAV accounts become writable (calendar::caldav_edit): a calendar is
-- written to when the server grants the user write access (can_write), and
-- each stored instance remembers which occurrence of its object it is, so
-- changing or deleting "this occurrence" can name it (RECURRENCE-ID, EXDATE).
--
-- cal_events.recurrence_id: the occurrence's original start as the feed
-- reader keys it (`T<utc>`, `F<wall clock>`, `D<date>`) for instances of a
-- recurring object, NULL for a single event. cal_events.rrule: the series'
-- RRULE, shown in the event form.

ALTER TABLE cal_events ADD COLUMN recurrence_id TEXT;
ALTER TABLE cal_events ADD COLUMN rrule TEXT;

UPDATE cal_calendars SET writable = can_write, expanded_at = 0
WHERE source_id IN (SELECT id FROM cal_sources WHERE kind = 'caldav');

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
       e.guest_copy AS guest_copy,
       NULL AS recurrence_id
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
       e.rrule AS recurrence,
       CASE WHEN e.recurrence_id IS NULL THEN NULL ELSE e.calendar_id || ':' || e.object_href END AS series_id,
       0 AS guest_copy,
       e.recurrence_id AS recurrence_id
FROM cal_events e
JOIN cal_calendars c ON c.id = e.calendar_id
JOIN cal_sources s ON s.id = c.source_id;
