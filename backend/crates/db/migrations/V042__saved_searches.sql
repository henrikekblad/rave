-- Searches pinned to the folder list under a name.
CREATE TABLE IF NOT EXISTS saved_searches (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT NOT NULL,
    query    TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0
);
