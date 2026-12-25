-- Outgoing webhooks (Settings → Webhooks; crate::webhooks, docs/webhooks.md).
--
-- `webhooks`: the user's hooks. The URL and the signing secret are sealed
-- (SecretBox, key file webhook.key): a Home Assistant webhook URL is itself a
-- secret. `url_display` is scheme://host[:port] only. `events` and `scopes` are
-- space-separated; `options` is JSON (chat_filter, chat_accounts).
CREATE TABLE IF NOT EXISTS webhooks (
    id                 TEXT PRIMARY KEY,
    name               TEXT NOT NULL,
    url_sealed         BLOB NOT NULL,
    url_display        TEXT NOT NULL,
    secret_sealed      BLOB NOT NULL,
    prev_secret_sealed BLOB,
    prev_secret_until  INTEGER,
    scopes             TEXT NOT NULL,
    events             TEXT NOT NULL,
    options            TEXT NOT NULL DEFAULT '{}',
    token_id           TEXT,
    enabled            INTEGER NOT NULL DEFAULT 1,
    -- gone | failing | password_changed | token_revoked | account_reset
    disabled_reason    TEXT,
    fail_streak        INTEGER NOT NULL DEFAULT 0,
    first_fail_at      INTEGER,
    last_success_at    INTEGER,
    last_error         TEXT,
    last_attempt_at    INTEGER,
    -- message.received only for inbox mail newer than this baseline: the
    -- INBOX UIDVALIDITY and highest cached UID when the hook was created,
    -- turned on or given the event (0/0: not known yet; the folder's first
    -- load then sets it and gives no events).
    mail_uid_validity  INTEGER NOT NULL DEFAULT 0,
    mail_after_uid     INTEGER NOT NULL DEFAULT 0,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL
);

-- The delivery queue: one row per (event, hook), delivered in `id` order per
-- hook. `body` is the exact JSON sent (the same bytes on every attempt).
-- state: queued | delivered | failed | dropped.
CREATE TABLE IF NOT EXISTS webhook_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    hook_id         TEXT NOT NULL,
    event_id        TEXT NOT NULL,
    delivery_id     TEXT NOT NULL,
    event_type      TEXT NOT NULL,
    dedupe_key      TEXT NOT NULL,
    body            BLOB NOT NULL,
    state           TEXT NOT NULL,
    attempts        INTEGER NOT NULL DEFAULT 0,
    -- 4xx answers other than 408/425/429 get two more attempts.
    client_errors   INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER,
    created_at      INTEGER NOT NULL,
    finished_at     INTEGER,
    UNIQUE (hook_id, dedupe_key)
);
CREATE INDEX IF NOT EXISTS webhook_events_due ON webhook_events (state, next_attempt_at);

-- The delivery log: one row per attempt. Never a request or response body,
-- never the URL. error: timeout | connect | refused_host | redirect | tls | gone.
CREATE TABLE IF NOT EXISTS webhook_attempts (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    hook_id     TEXT NOT NULL,
    event_id    TEXT NOT NULL,
    event_type  TEXT NOT NULL,
    at          INTEGER NOT NULL,
    attempt     INTEGER NOT NULL,
    status      INTEGER,
    error       TEXT,
    duration_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS webhook_attempts_hook_at ON webhook_attempts (hook_id, at);
