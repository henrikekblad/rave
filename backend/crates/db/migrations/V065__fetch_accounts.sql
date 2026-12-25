-- Other accounts: IMAP accounts whose new mail Rave fetches into this mailbox
-- (Settings → Mail → Other accounts).
CREATE TABLE IF NOT EXISTS fetch_accounts (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name            TEXT    NOT NULL,
    host            TEXT    NOT NULL,
    port            INTEGER NOT NULL DEFAULT 993,
    -- 'tls' (implicit TLS), 'starttls', or 'plain' (only with FETCH_ALLOW_PLAIN_IMAP, for tests)
    security        TEXT    NOT NULL DEFAULT 'tls',
    username        TEXT    NOT NULL,
    -- How to log in: 'password' (password or app password), or 'google' /
    -- 'microsoft' (OAuth 2.0, IMAP login with SASL XOAUTH2).
    auth            TEXT    NOT NULL DEFAULT 'password',
    -- The password, or the OAuth refresh token: AES-256-GCM ciphertext (nonce
    -- first) under the server key data_dir/fetch_account.key.
    password_enc    BLOB    NOT NULL,
    fetch_spam      INTEGER NOT NULL DEFAULT 0,
    enabled         INTEGER NOT NULL DEFAULT 1,
    apply_filters   INTEGER NOT NULL DEFAULT 1,
    -- Keep this many days at the source, then move to its trash; NULL = never.
    cleanup_days    INTEGER,
    -- "Also fetch existing mail from the last N days": done on the next run, then cleared.
    backfill_days   INTEGER,
    -- The user's login here (the LMTP recipient).
    local_login     TEXT    NOT NULL DEFAULT '',
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    last_ok_at      INTEGER,
    last_error      TEXT,
    last_error_code TEXT,
    last_error_at   INTEGER,
    last_cleanup_at INTEGER,
    last_cleanup_moved INTEGER
);

-- Where fetching stands in each remote folder ('inbox' or 'spam').
CREATE TABLE IF NOT EXISTS fetch_folders (
    account_id   INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    role         TEXT    NOT NULL,
    remote_name  TEXT    NOT NULL,
    uid_validity INTEGER NOT NULL,
    last_uid     INTEGER NOT NULL,
    PRIMARY KEY (account_id, role)
);

-- Every message fetched (or found already here), so nothing is fetched twice
-- and cleanup at the source knows what reached this server.
-- message_key: the Message-ID with <>, or 'hash:' + SHA-256 of Date, From,
-- Subject and size for mail without one.
CREATE TABLE IF NOT EXISTS fetch_ledger (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id    INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    remote_folder TEXT    NOT NULL,
    remote_uid    INTEGER NOT NULL,
    uid_validity  INTEGER NOT NULL,
    message_key   TEXT    NOT NULL,
    size          INTEGER NOT NULL,
    fetched_at    INTEGER NOT NULL,
    -- 'lmtp', 'append', 'local' (was already here), or 'rejected: <reply>'
    result        TEXT    NOT NULL,
    -- Spam report-back: where the message was last seen here, 'spam' (in
    -- Junk) or 'ham' (elsewhere); NULL until first seen. Only a change is
    -- reported to the source (remote_folder/remote_uid then follow it there).
    local_state   TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_fetch_ledger_key ON fetch_ledger(account_id, message_key);
CREATE INDEX IF NOT EXISTS idx_fetch_ledger_fetched ON fetch_ledger(account_id, fetched_at);
CREATE INDEX IF NOT EXISTS idx_fetch_ledger_message ON fetch_ledger(message_key);
