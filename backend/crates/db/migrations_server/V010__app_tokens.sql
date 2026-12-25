-- App tokens: narrow bearer tokens a user makes for a program of their own
-- (the Linux badge script), so it never needs the mail password. Numbered
-- V010 to leave room for migrations made in parallel; refinery allows gaps.
CREATE TABLE app_tokens (
    -- The public part of the token (rave_<id>_<secret>).
    id            TEXT PRIMARY KEY,
    -- DATA_DIR/<user_hash>: whose mail the token reads.
    user_hash     TEXT NOT NULL,
    login         TEXT NOT NULL,
    name          TEXT NOT NULL,
    -- Space-separated; only "unread:read" for now.
    scope         TEXT NOT NULL,
    -- Hex SHA-256 of the secret part. The secret itself is never stored.
    secret_sha256 TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    last_used_at  INTEGER
);

CREATE INDEX app_tokens_user_hash ON app_tokens (user_hash);
