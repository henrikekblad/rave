-- Tasks (crate::tasks): task lists of Rave's own, CalDAV task lists (VTODO
-- collections of a calendar & contacts account) and Google Tasks lists, and
-- their tasks.
--
-- Every task keeps its iCalendar object (`raw`, a VCALENDAR with one VTODO):
-- the one on the server for CalDAV, one made by Rave for its own and Google
-- tasks. Rave edits it line by line, so what other clients wrote stays; the
-- columns are what Rave read from it (for lists, sorting and the calendar).

CREATE TABLE IF NOT EXISTS task_lists (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- local | caldav | google
    kind TEXT NOT NULL CHECK (kind IN ('local', 'caldav', 'google')),
    -- cal_sources.id (caldav) or google_accounts.id (google); NULL for local.
    -- No foreign key: removing an account detaches its lists first (their
    -- tasks stay in Rave as a local list unless the user asks otherwise).
    source_id INTEGER,
    -- The collection's URL (caldav) or the tasklist id (google).
    remote_id TEXT,
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT 'blue',
    can_write INTEGER NOT NULL DEFAULT 1,
    -- A synced list's switch (0: listed on the account's card, not synced, no tasks kept).
    enabled INTEGER NOT NULL DEFAULT 1,
    sync_token TEXT,
    ctag TEXT,
    -- A list that came from an account and was kept when it went away.
    detached INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    UNIQUE (kind, source_id, remote_id)
);

CREATE TABLE IF NOT EXISTS tasks (
    -- Rave's id (a UUID).
    id TEXT PRIMARY KEY,
    list_id INTEGER NOT NULL REFERENCES task_lists(id) ON DELETE CASCADE,
    -- The VTODO's UID (a Google task's id for Google lists).
    uid TEXT NOT NULL,
    -- CalDAV: the object's path compared percent-decoded, as the server wrote
    -- it, and its etag. Google: the task's id in `href`, its etag.
    href TEXT,
    url_path TEXT,
    etag TEXT,
    raw TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    -- YYYY-MM-DD (all day), YYYY-MM-DDTHH:MM:SS (wall time in due_zone, or
    -- floating) or YYYY-MM-DDTHH:MM:SSZ.
    due TEXT,
    due_all_day INTEGER NOT NULL DEFAULT 0,
    due_zone TEXT,
    -- VTODO PRIORITY: 0 none, 1 highest .. 9 lowest.
    priority INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    completed_at TEXT,
    status TEXT,
    -- RELATED-TO;RELTYPE=PARENT (a Google task's parent id).
    parent_uid TEXT,
    -- X-RAVE-MESSAGE: the mail the task was made from.
    mail_message_id TEXT,
    mail_folder TEXT,
    mail_uid INTEGER,
    -- The first VALARM: minutes before DUE (when relative to it) and when it
    -- fires (unix seconds).
    reminder_minutes INTEGER,
    reminder_at INTEGER,
    position TEXT NOT NULL DEFAULT '',
    created_at TEXT,
    updated_at TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_tasks_href ON tasks(list_id, href) WHERE href IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_list ON tasks(list_id, completed);
CREATE INDEX IF NOT EXISTS idx_tasks_due ON tasks(due) WHERE due IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_reminder ON tasks(reminder_at) WHERE reminder_at IS NOT NULL;

-- The Tasks switch of a calendar & contacts account and how its last tasks sync went.
ALTER TABLE cal_sources ADD COLUMN tasks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE cal_sources ADD COLUMN task_status TEXT;
ALTER TABLE cal_sources ADD COLUMN task_error TEXT;
ALTER TABLE cal_sources ADD COLUMN task_error_detail TEXT;
ALTER TABLE cal_sources ADD COLUMN task_last_ok_at INTEGER;

-- Google: the scopes the account's grant holds (from Google's token answers;
-- NULL before this version: the calendar only), and its Tasks switch.
ALTER TABLE google_accounts ADD COLUMN scopes TEXT;
ALTER TABLE google_accounts ADD COLUMN tasks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE google_accounts ADD COLUMN task_status TEXT;
ALTER TABLE google_accounts ADD COLUMN task_error TEXT;
ALTER TABLE google_accounts ADD COLUMN task_last_ok_at INTEGER;
