-- Tag administration (Settings -> Tags): whether a tag is listed in the
-- sidebar, and the background jobs that change tags on many messages
-- (merge two tags, archive a folder as tags, restore a tag as a folder).
ALTER TABLE tags ADD COLUMN show_in_sidebar INTEGER NOT NULL DEFAULT 1;

CREATE TABLE IF NOT EXISTS tag_jobs (
    id               TEXT PRIMARY KEY,
    -- archive_folder | merge | restore
    kind             TEXT NOT NULL,
    -- running | done | failed | cancelled
    state            TEXT NOT NULL DEFAULT 'running',
    -- What the job works on (JSON, see crate::tag_jobs::JobPlan); the steps
    -- done so far are marked in it, so a restart resumes where it stopped.
    plan             TEXT NOT NULL,
    -- Shown to the user: the folder or tag the job is about.
    title            TEXT NOT NULL DEFAULT '',
    total            INTEGER NOT NULL DEFAULT 0,
    done             INTEGER NOT NULL DEFAULT 0,
    failed           INTEGER NOT NULL DEFAULT 0,
    -- The folder being worked on.
    current          TEXT,
    -- Why the job stopped (state failed).
    error            TEXT,
    -- Messages left in place, JSON [{folder, uid, error}] (the first ones).
    failures         TEXT NOT NULL DEFAULT '[]',
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    created_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    finished_at      TEXT
);
