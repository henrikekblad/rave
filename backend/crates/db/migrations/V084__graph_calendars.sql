-- Outlook.com / Microsoft 365 calendars through Microsoft Graph
-- (calendar::graph_accounts): a source of kind `graph` linked to a Microsoft
-- connected account (fetch_accounts), whose refresh token it borrows; its
-- calendars in cal_calendars and their events (occurrences of a series
-- expanded by Graph) in cal_events; the series masters in graph_series.
--
-- cal_sources' kind CHECK cannot be changed in place: the tables are copied
-- out, created again and filled (children dropped first, so no ON DELETE
-- CASCADE fires), with the same ids, as in V082.

DROP VIEW IF EXISTS remote_events;

CREATE TEMP TABLE keep_cal_sources AS SELECT * FROM cal_sources;
CREATE TEMP TABLE keep_cal_calendars AS SELECT * FROM cal_calendars;
CREATE TEMP TABLE keep_cal_events AS SELECT * FROM cal_events;
CREATE TEMP TABLE keep_cal_objects AS SELECT * FROM cal_objects;

DROP TABLE cal_objects;
DROP TABLE cal_events;
DROP TABLE cal_calendars;
DROP TABLE cal_sources;

CREATE TABLE cal_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('ics', 'caldav', 'graph')),
    name TEXT NOT NULL,
    -- ICS: the feed URL; CalDAV: the server URL the user gave; Graph: empty. Sealed.
    url_enc BLOB NOT NULL,
    host TEXT NOT NULL DEFAULT '',
    refresh_minutes INTEGER NOT NULL DEFAULT 360,
    etag TEXT,
    last_modified TEXT,
    body_hash TEXT,
    -- ok | error | pending (never fetched) | needs_auth (CalDAV: password
    -- refused) | needs_consent (Graph: the account has not granted calendar access)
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
    login TEXT,
    secret_enc BLOB,
    home_url TEXT,
    origins TEXT,
    auth_scheme TEXT,
    preset TEXT,
    -- Graph: the connected account (fetch_accounts.id) whose sign-in it uses.
    fetch_account_id INTEGER
);

CREATE TABLE cal_calendars (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER NOT NULL REFERENCES cal_sources(id) ON DELETE CASCADE,
    -- ICS: ''; CalDAV: the collection's URL; Graph: the calendar's id.
    remote_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT 'blue',
    visible INTEGER NOT NULL DEFAULT 1,
    writable INTEGER NOT NULL DEFAULT 0,
    reminder_minutes INTEGER,
    -- CalDAV: sync token and ctag. Graph: sync_token is the delta link (or
    -- `calendarView` when the calendar is read in full each time) and
    -- expanded_at when its window was anchored.
    sync_token TEXT,
    ctag TEXT,
    can_write INTEGER NOT NULL DEFAULT 0,
    expanded_at INTEGER NOT NULL DEFAULT 0,
    remote_color TEXT,
    -- Graph: the account's default calendar, and its owner's address.
    is_primary INTEGER NOT NULL DEFAULT 0,
    owner TEXT,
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
    object_href TEXT,
    recurrence_id TEXT,
    rrule TEXT,
    -- Graph: the event's (immutable) id, its series master's id, its type
    -- (singleInstance, occurrence, exception), whether someone else
    -- organizes it, the user's answer (accepted, tentative, declined,
    -- needsAction), its reminders (JSON minutes, [] when off) and web link.
    graph_id TEXT,
    series_master_id TEXT,
    event_type TEXT,
    guest_copy INTEGER NOT NULL DEFAULT 0,
    my_response TEXT,
    reminders TEXT,
    html_link TEXT,
    PRIMARY KEY (calendar_id, event_id)
);

CREATE TABLE cal_objects (
    calendar_id INTEGER NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    url_path TEXT NOT NULL,
    etag TEXT,
    ical_uid TEXT,
    raw TEXT NOT NULL,
    PRIMARY KEY (calendar_id, href)
);

INSERT INTO cal_sources (id, kind, name, url_enc, host, refresh_minutes, etag, last_modified, body_hash, status, last_ok_at,
                         last_attempt_at, last_error, last_error_detail, last_warning, parsed_at, failures, next_sync_at, created_at,
                         login, secret_enc, home_url, origins, auth_scheme, preset)
SELECT id, kind, name, url_enc, host, refresh_minutes, etag, last_modified, body_hash, status, last_ok_at,
       last_attempt_at, last_error, last_error_detail, last_warning, parsed_at, failures, next_sync_at, created_at,
       login, secret_enc, home_url, origins, auth_scheme, preset
FROM keep_cal_sources;
INSERT INTO cal_calendars (id, source_id, remote_id, name, color, visible, writable, reminder_minutes, sync_token, ctag, can_write,
                           expanded_at, remote_color)
SELECT id, source_id, remote_id, name, color, visible, writable, reminder_minutes, sync_token, ctag, can_write,
       expanded_at, remote_color
FROM keep_cal_calendars;
INSERT INTO cal_events (calendar_id, event_id, ical_uid, summary, description, location, start_time, end_time, all_day, status,
                        organizer, attendees, meeting_url, object_href, recurrence_id, rrule)
SELECT calendar_id, event_id, ical_uid, summary, description, location, start_time, end_time, all_day, status,
       organizer, attendees, meeting_url, object_href, recurrence_id, rrule
FROM keep_cal_events;
INSERT INTO cal_objects (calendar_id, href, url_path, etag, ical_uid, raw)
SELECT calendar_id, href, url_path, etag, ical_uid, raw FROM keep_cal_objects;

DROP TABLE keep_cal_objects;
DROP TABLE keep_cal_events;
DROP TABLE keep_cal_calendars;
DROP TABLE keep_cal_sources;

CREATE INDEX IF NOT EXISTS idx_cal_events_time ON cal_events(start_time, end_time);
CREATE INDEX IF NOT EXISTS idx_cal_events_object ON cal_events(calendar_id, object_href);
CREATE INDEX IF NOT EXISTS idx_cal_events_graph ON cal_events(calendar_id, graph_id);
CREATE INDEX IF NOT EXISTS idx_cal_sources_account ON cal_sources(fetch_account_id);

-- Graph series masters (calendarView lists only their occurrences): the
-- rule as an RRULE value, and the master as Graph gave it (JSON, for
-- occurrences that come without their own subject and the like).
CREATE TABLE IF NOT EXISTS graph_series (
    calendar_id INTEGER NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
    master_id TEXT NOT NULL,
    rule TEXT,
    data TEXT NOT NULL DEFAULT '{}',
    fetched_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (calendar_id, master_id)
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
       e.guest_copy AS guest_copy,
       NULL AS recurrence_id,
       NULL AS my_response
FROM google_events e
JOIN google_calendars c ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
LEFT JOIN google_series s ON s.account_id = e.account_id AND s.event_id = e.recurring_event_id
UNION ALL
SELECT 'cal:' || e.calendar_id || ':' || e.event_id AS id,
       s.kind AS kind,
       e.ical_uid, e.summary, e.description, e.location, e.start_time, e.end_time, e.all_day,
       e.status, e.organizer, e.attendees, e.html_link, e.meeting_url, NULL AS guests,
       c.color AS color,
       c.writable AS writable,
       c.is_primary AS is_primary,
       c.is_primary AS is_owner,
       c.visible AS visible,
       COALESCE(e.reminders, CASE WHEN c.reminder_minutes IS NULL THEN NULL ELSE '[' || c.reminder_minutes || ']' END) AS reminders,
       c.name AS calendar_name,
       e.rrule AS recurrence,
       CASE WHEN e.series_master_id IS NOT NULL THEN e.calendar_id || ':' || e.series_master_id
            WHEN e.recurrence_id IS NULL THEN NULL
            ELSE e.calendar_id || ':' || e.object_href END AS series_id,
       e.guest_copy AS guest_copy,
       e.recurrence_id AS recurrence_id,
       e.my_response AS my_response
FROM cal_events e
JOIN cal_calendars c ON c.id = e.calendar_id
JOIN cal_sources s ON s.id = c.source_id;
