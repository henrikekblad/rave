-- Meeting polls (#328, `crate::polls`): a poll lives in its organiser's
-- database; this maps its public address to the organiser, so a visitor's
-- request opens the one database it is for. `due_at` is when the sweep
-- looks at the poll next (a reminder, the deadline, or its removal).
-- Deleting a row is the whole revocation.
CREATE TABLE poll_links (
    -- The poll's slug (/p/<slug>).
    slug        TEXT PRIMARY KEY,
    owner_hash  TEXT NOT NULL,
    owner_login TEXT NOT NULL,
    due_at      INTEGER,
    created_at  INTEGER NOT NULL
);
CREATE INDEX poll_links_owner ON poll_links (owner_hash);
CREATE INDEX poll_links_due ON poll_links (due_at) WHERE due_at IS NOT NULL;
