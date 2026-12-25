-- Snoozed messages: moved to the Snoozed folder until `wake_at`, then moved
-- back to `original_folder` (unread). Messages are tracked by Message-ID
-- because their UIDs change with every move.
CREATE TABLE IF NOT EXISTS snoozed_messages (
    message_id      TEXT    NOT NULL,
    snoozed_folder  TEXT    NOT NULL,
    original_folder TEXT    NOT NULL,
    -- Unix seconds (UTC).
    wake_at         INTEGER NOT NULL,
    subject         TEXT    NOT NULL DEFAULT '',
    -- The messages of one conversation snoozed together share a group, so
    -- they wake with one notification.
    group_id        TEXT    NOT NULL,
    created_at      INTEGER NOT NULL,
    PRIMARY KEY (message_id, snoozed_folder)
);

CREATE INDEX IF NOT EXISTS idx_snoozed_messages_wake ON snoozed_messages(wake_at);
