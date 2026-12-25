-- Where this mailbox is signed in, for Settings → Security → Sessions.
-- The sessions themselves stay in the session store (memory, plus encrypted
-- files with SESSION_PERSIST); this only describes them, so they can be listed
-- and signed out also before their browser comes back after a restart.
-- No session token is stored: `id` is a hash of it (shown to the browser),
-- `file` the name of the session's persisted file (another hash of it).
CREATE TABLE IF NOT EXISTS sessions (
    id          TEXT PRIMARY KEY,
    file        TEXT,
    user_agent  TEXT NOT NULL DEFAULT '',
    ip          TEXT NOT NULL DEFAULT '',
    -- Unknown (NULL) for sessions from before this table.
    created_at  INTEGER,
    last_active INTEGER NOT NULL
);
