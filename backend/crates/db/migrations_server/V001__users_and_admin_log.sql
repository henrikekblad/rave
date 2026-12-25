-- Server-level data (DATA_DIR/server.sqlite), next to the per-user databases.
-- Its own migration set: refinery numbers these independently of migrations/.

-- Rave's view of the users. The mail server stays the authority for who can
-- sign in; a row is added the first time someone signs in to Rave (or by an
-- administrator, later).
CREATE TABLE users (
    login                TEXT PRIMARY KEY,
    -- DATA_DIR/<user_hash>: hash_email(login).
    user_hash            TEXT NOT NULL,
    created_at           INTEGER,
    created_by           TEXT,
    must_change_password INTEGER NOT NULL DEFAULT 0,
    disabled_at          INTEGER,
    last_login_at        INTEGER
);

CREATE INDEX users_user_hash ON users (user_hash);

-- Every administrator action, append-only.
CREATE TABLE admin_log (
    id     INTEGER PRIMARY KEY,
    at     INTEGER NOT NULL,
    admin  TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    detail TEXT
);
