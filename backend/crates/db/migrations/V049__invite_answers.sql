-- The answer given to an invitation in Rave, so the invitation card shows it
-- (the invitation itself always says "not answered").
CREATE TABLE IF NOT EXISTS invite_answers (
    ical_uid    TEXT PRIMARY KEY,
    partstat    TEXT NOT NULL,
    answered_at INTEGER NOT NULL
);
