-- People outside Rave who see Files shared with them (crate::files::external):
-- an account with an email address, a password and nothing else. No mailbox,
-- no data directory: what they see are file_shares rows whose recipient_hash
-- is 'ext-' || id (never a data directory's hex hash), read from the owner's
-- Files.

CREATE TABLE external_users (
    -- Random (32 hex characters).
    id               TEXT PRIMARY KEY,
    -- Lower case; one account per address on this server.
    email            TEXT NOT NULL UNIQUE,
    name             TEXT NOT NULL,
    -- Argon2id (PHC string); NULL until the person has chosen a password.
    password_hash    TEXT,
    created_at       INTEGER NOT NULL,
    password_set_at  INTEGER,
    last_login_at    INTEGER,
    -- The sign-in before the last: what is "new since the last visit".
    previous_login_at INTEGER,
    -- Disabled by an administrator: no sign-in, sessions end.
    disabled_at      INTEGER,
    -- The one live onboarding link (hex SHA-256 of its token; the token is
    -- only in the email). Cleared when used, replaced when sent again,
    -- cleared when the account is disabled.
    invite_sha256    TEXT UNIQUE,
    invite_expires_at INTEGER
);

-- Who invited them. Each inviter's shares are visible only while their row
-- is here and not disabled; with no row left the account goes.
CREATE TABLE external_user_inviters (
    user_id       TEXT NOT NULL,
    inviter_hash  TEXT NOT NULL,
    inviter_login TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    disabled_at   INTEGER,
    PRIMARY KEY (user_id, inviter_hash)
);

CREATE INDEX external_user_inviters_inviter ON external_user_inviters (inviter_hash);

-- Wrong passwords per account and source address (as mfa_lockout_sources
-- in a user's database): a source is locked for a while after a few.
CREATE TABLE external_user_lockouts (
    user_id      TEXT NOT NULL,
    source       TEXT NOT NULL,
    failed_count INTEGER NOT NULL DEFAULT 0,
    last_failure INTEGER NOT NULL,
    locked_until INTEGER,
    PRIMARY KEY (user_id, source)
);

-- Which of the owner's tags the recipient of a share may put on and take
-- off the files in it (none unless the owner picks some). The tags stay
-- the owner's (tag_id in the owner's database); every change goes to
-- file_share_log.
CREATE TABLE file_share_tags (
    share_id TEXT NOT NULL,
    tag_id   TEXT NOT NULL,
    PRIMARY KEY (share_id, tag_id)
);

-- Files a person outside Rave marked as seen (or downloaded), per owner's
-- file: their own state, never the owner's.
CREATE TABLE external_user_seen (
    user_id    TEXT NOT NULL,
    owner_hash TEXT NOT NULL,
    file_id    INTEGER NOT NULL,
    seen_at    INTEGER NOT NULL,
    PRIMARY KEY (user_id, owner_hash, file_id)
);
