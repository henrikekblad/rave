-- The searches a user last ran, shown under the search field.
CREATE TABLE IF NOT EXISTS recent_searches (
    query   TEXT PRIMARY KEY,
    used_at INTEGER NOT NULL
);
