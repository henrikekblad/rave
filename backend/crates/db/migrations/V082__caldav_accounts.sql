-- CalDAV accounts (calendar::caldav_accounts), read-only for now: a server
-- URL, a user name and an app password (sealed), the calendars found there,
-- and each calendar's objects (raw iCalendar, kept to expand recurring events
-- again as the window moves and for later edits).
--
-- cal_sources' kind CHECK cannot be changed in place: the three tables are
-- copied out, created again and filled (children dropped first, so no
-- ON DELETE CASCADE fires), with the same ids.

DROP VIEW IF EXISTS remote_events;

CREATE TEMP TABLE keep_cal_sources AS SELECT * FROM cal_sources;
CREATE TEMP TABLE keep_cal_calendars AS SELECT * FROM cal_calendars;
CREATE TEMP TABLE keep_cal_events AS SELECT * FROM cal_events;

DROP TABLE cal_events;
DROP TABLE cal_calendars;
DROP TABLE cal_sources;

CREATE TABLE cal_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('ics', 'caldav')),
    name TEXT NOT NULL,
    -- ICS: the feed URL; CalDAV: the server URL the user gave. Sealed.
    url_enc BLOB NOT NULL,
    host TEXT NOT NULL DEFAULT '',
    refresh_minutes INTEGER NOT NULL DEFAULT 360,
    etag TEXT,
    last_modified TEXT,
    body_hash TEXT,
    -- ok | error | pending (never fetched) | needs_auth (CalDAV: password refused)
    status TEXT NOT NULL DEFAULT 'pending',
    last_ok_at INTEGER,
    last_attempt_at INTEGER,
    last_error TEXT,
    last_error_detail TEXT,
    last_warning TEXT,
    parsed_at INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    next_sync_at INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    -- CalDAV: the user name, the password (sealed like the URL, with its own
    -- AAD), the calendar home URL, the origins credentials may go to (JSON
    -- array, found at setup), basic | digest, and the preset it was added with.
    login TEXT,
    secret_enc BLOB,
    home_url TEXT,
    origins TEXT,
    auth_scheme TEXT,
    preset TEXT
);

CREATE TABLE cal_calendars (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER NOT NULL REFERENCES cal_sources(id) ON DELETE CASCADE,
    -- ICS: ''; CalDAV: the collection's URL.
    remote_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT 'blue',
    visible INTEGER NOT NULL DEFAULT 1,
    -- Whether Rave writes to it (not yet for CalDAV: see can_write).
    writable INTEGER NOT NULL DEFAULT 0,
    reminder_minutes INTEGER,
    -- CalDAV: the server's sync token and ctag of the stored copy, whether
    -- the server lets the user write (for write support), when the objects
    -- were last expanded, and the colour the server gave.
    sync_token TEXT,
    ctag TEXT,
    can_write INTEGER NOT NULL DEFAULT 0,
    expanded_at INTEGER NOT NULL DEFAULT 0,
    remote_color TEXT,
    UNIQUE (source_id, remote_id)
);

CREATE TABLE cal_events (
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
    -- CalDAV: the object (cal_objects.href) the instance comes from.
    object_href TEXT,
    PRIMARY KEY (calendar_id, event_id)
);

INSERT INTO cal_sources (id, kind, name, url_enc, host, refresh_minutes, etag, last_modified, body_hash, status, last_ok_at,
                         last_attempt_at, last_error, last_error_detail, last_warning, parsed_at, failures, next_sync_at, created_at)
SELECT id, kind, name, url_enc, host, refresh_minutes, etag, last_modified, body_hash, status, last_ok_at,
       last_attempt_at, last_error, last_error_detail, last_warning, parsed_at, failures, next_sync_at, created_at
FROM keep_cal_sources;
INSERT INTO cal_calendars (id, source_id, remote_id, name, color, visible, writable, reminder_minutes)
SELECT id, source_id, remote_id, name, color, visible, writable, reminder_minutes FROM keep_cal_calendars;
INSERT INTO cal_events (calendar_id, event_id, ical_uid, summary, description, location, start_time, end_time, all_day, status,
                        organizer, attendees, meeting_url)
SELECT calendar_id, event_id, ical_uid, summary, description, location, start_time, end_time, all_day, status,
       organizer, attendees, meeting_url FROM keep_cal_events;

DROP TABLE keep_cal_events;
DROP TABLE keep_cal_calendars;
DROP TABLE keep_cal_sources;

CREATE INDEX IF NOT EXISTS idx_cal_events_time ON cal_events(start_time, end_time);
CREATE INDEX IF NOT EXISTS idx_cal_events_object ON cal_events(calendar_id, object_href);

-- The iCalendar objects of a CalDAV calendar. `href` is the path compared
-- percent-decoded; `url_path` the path as the server wrote it.
CREATE TABLE IF NOT EXISTS cal_objects (
    calendar_id INTEGER NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    url_path TEXT NOT NULL,
    etag TEXT,
    ical_uid TEXT,
    raw TEXT NOT NULL,
    PRIMARY KEY (calendar_id, href)
);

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
