-- Calendar sources beyond Rave's own calendar and Google (see
-- calendar::subscriptions): for now ICS subscriptions (`.ics` / `webcal://`
-- URLs), read-only and refreshed in the background. Google keeps its own
-- tables; the `remote_events` view reads both.

-- One source: where the calendars come from. The URL is sealed (it is often a
-- secret address); `host` is shown instead.
CREATE TABLE IF NOT EXISTS cal_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('ics')),
    name TEXT NOT NULL,
    url_enc BLOB NOT NULL,
    host TEXT NOT NULL DEFAULT '',
    -- Minutes between refreshes (the user's choice, 60 .. 10080).
    refresh_minutes INTEGER NOT NULL DEFAULT 360,
    -- HTTP validators of the last copy, and a hash of its body.
    etag TEXT,
    last_modified TEXT,
    body_hash TEXT,
    -- ok | error | pending (never fetched)
    status TEXT NOT NULL DEFAULT 'pending',
    last_ok_at INTEGER,
    last_attempt_at INTEGER,
    -- What went wrong (a code the page words) and its detail.
    last_error TEXT,
    last_error_detail TEXT,
    -- Something to know about the last copy (an unknown time zone, a cut feed).
    last_warning TEXT,
    -- Unix seconds of the last full parse (the expansion window moves).
    parsed_at INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    next_sync_at INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

-- The calendars of a source (an ICS feed has one).
CREATE TABLE IF NOT EXISTS cal_calendars (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER NOT NULL REFERENCES cal_sources(id) ON DELETE CASCADE,
    remote_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    -- One of the calendar's palette names (blue, red, ...).
    color TEXT NOT NULL DEFAULT 'blue',
    visible INTEGER NOT NULL DEFAULT 1,
    writable INTEGER NOT NULL DEFAULT 0,
    -- Remind this many minutes before each timed event (NULL: no reminders;
    -- the feed's own alarms are never used).
    reminder_minutes INTEGER,
    UNIQUE (source_id, remote_id)
);

-- Events of the calendars, recurring ones expanded to instances. Times as in
-- google_events: RFC 3339 UTC (timed), YYYY-MM-DD (all day, end exclusive),
-- or floating YYYY-MM-DDTHH:MM:SS (a feed's times without a zone).
CREATE TABLE IF NOT EXISTS cal_events (
    calendar_id INTEGER NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL,
    ical_uid TEXT,
    summary TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    location TEXT NOT NULL DEFAULT '',
    start_time TEXT NOT NULL,
    end_time TEXT NOT NULL,
    all_day INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'confirmed',
    organizer TEXT NOT NULL DEFAULT '',
    attendees TEXT NOT NULL DEFAULT '[]',
    meeting_url TEXT,
    PRIMARY KEY (calendar_id, event_id)
);
CREATE INDEX IF NOT EXISTS idx_cal_events_time ON cal_events(start_time, end_time);

-- Every event from another calendar, for reading (the calendar views, single
-- events, reminders): Google's and the sources above. `id` is the event's id
-- in the API: google:<account>:<event> or cal:<calendar>:<event>.
CREATE VIEW IF NOT EXISTS remote_events AS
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
       c.summary AS calendar_name
FROM google_events e
JOIN google_calendars c ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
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
       c.name AS calendar_name
FROM cal_events e
JOIN cal_calendars c ON c.id = e.calendar_id
JOIN cal_sources s ON s.id = c.source_id;
