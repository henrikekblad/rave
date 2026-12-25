-- Other accounts: "Import the whole account" (Gmail only, fetch/import.rs).
--
-- The import reads Gmail's All Mail once and APPENDs every message here. Its
-- ledger rows go in fetch_ledger next to the ongoing fetch's, keyed on Gmail's
-- stable message id: message_key = 'gm:' || gm_msgid (unique per account),
-- with the message's Message-ID in message_id (to tell the ongoing fetch and
-- cleanup at the source about it), and where it was put here.
-- result: 'import' (appended here), 'local' (already here), 'pending'
-- (APPEND begun), 'skipped: draft', 'skipped: too large (..)',
-- 'skipped: deleted here' (a deletion record says the user deleted it here),
-- 'failed: <reason>'.
-- Imported mail is never eligible for cleanup at the source: 'import' is not a
-- delivered result there, and cleanup's local-copy branch leaves out every
-- Message-ID an import row has.
ALTER TABLE fetch_ledger ADD COLUMN gm_msgid TEXT;
ALTER TABLE fetch_ledger ADD COLUMN message_id TEXT;
ALTER TABLE fetch_ledger ADD COLUMN local_folder TEXT;
ALTER TABLE fetch_ledger ADD COLUMN local_uid INTEGER;
CREATE INDEX IF NOT EXISTS idx_fetch_ledger_gm ON fetch_ledger(account_id, gm_msgid) WHERE gm_msgid IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_fetch_ledger_mid ON fetch_ledger(message_id) WHERE message_id IS NOT NULL;

-- One import per account (one running per user, enforced by the server).
-- state: 'offered' (asked for when the account was added, not started),
-- 'running', 'stopped' (by the user; Start resumes), 'done', 'error'.
-- The counts shown come from the ledger; these are the estimate and why the
-- import waits (wait_until, wait_reason: 'budget', 'lockout', 'backoff',
-- 'login', 'sign_in', 'indexing').
CREATE TABLE IF NOT EXISTS import_jobs (
    account_id      INTEGER PRIMARY KEY REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    state           TEXT    NOT NULL,
    created_at      INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER,
    updated_at      INTEGER NOT NULL,
    total_estimate  INTEGER,
    bytes_estimate  INTEGER,
    -- Tags can be stored here (the folders here allow new keywords, PERMANENTFLAGS \*).
    tags_ok         INTEGER,
    wait_until      INTEGER,
    wait_reason     TEXT,
    last_error      TEXT,
    last_error_code TEXT
);

-- Where an import stands in each source folder (v1: All Mail only).
-- The import goes from top_uid (UIDNEXT - 1 when it started) downwards
-- (cursor: the highest UID not looked at yet, 0 when done), then once
-- upwards from top_uid (asc_after: the highest UID above top_uid looked at).
CREATE TABLE IF NOT EXISTS import_folders (
    account_id   INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    folder       TEXT    NOT NULL,
    uid_validity INTEGER NOT NULL,
    top_uid      INTEGER NOT NULL,
    cursor       INTEGER NOT NULL,
    asc_after    INTEGER NOT NULL,
    PRIMARY KEY (account_id, folder)
);

-- Bytes downloaded from an account (import and ongoing fetch), for the rolling
-- 24-hour budget (Gmail allows about 2.5 GB a day per account across all
-- clients). Rows older than a day are dropped.
CREATE TABLE IF NOT EXISTS import_bytes (
    account_id INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    bytes      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_import_bytes ON import_bytes(account_id, at);

-- Imported messages here, so they are not new mail: no notification, no
-- Rave-side rules or vacation reply, no invitation handling. By UID (from
-- APPENDUID) or, noted before the APPEND, by Message-ID. Dropped after 30 days.
CREATE TABLE IF NOT EXISTS import_quiet (
    folder     TEXT    NOT NULL,
    uid        INTEGER,
    message_id TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_import_quiet_uid ON import_quiet(folder, uid) WHERE uid IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_import_quiet_mid ON import_quiet(folder, message_id) WHERE message_id IS NOT NULL;
