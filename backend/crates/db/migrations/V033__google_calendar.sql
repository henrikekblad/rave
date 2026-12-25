-- Google accounts connected for calendars (OAuth). The refresh token is
-- stored encrypted (see calendar::google).
CREATE TABLE IF NOT EXISTS google_accounts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email TEXT NOT NULL UNIQUE,
    refresh_token_enc BLOB NOT NULL,
    access_token TEXT,
    access_expires INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Calendars of each account, and whether they are shown in Rav.
CREATE TABLE IF NOT EXISTS google_calendars (
    account_id INTEGER NOT NULL REFERENCES google_accounts(id) ON DELETE CASCADE,
    calendar_id TEXT NOT NULL,
    summary TEXT NOT NULL,
    color TEXT,
    access_role TEXT NOT NULL DEFAULT 'reader',
    is_primary INTEGER NOT NULL DEFAULT 0,
    selected INTEGER NOT NULL DEFAULT 1,
    sync_token TEXT,
    synced_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, calendar_id)
);

-- Events of the selected calendars, recurring ones expanded to instances.
-- Times are stored as RFC 3339 UTC (timed) or YYYY-MM-DD (all day, end exclusive).
CREATE TABLE IF NOT EXISTS google_events (
    account_id INTEGER NOT NULL,
    calendar_id TEXT NOT NULL,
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
    html_link TEXT,
    meeting_url TEXT,
    PRIMARY KEY (account_id, calendar_id, event_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES google_calendars(account_id, calendar_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_google_events_time ON google_events(start_time, end_time);
