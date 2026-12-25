-- Attachment contents in Rave's own search index (text extracted by Apache
-- Tika, TIKA_URL). Per message: whether its attachments have been indexed, so
-- messages cached before this (and ones whose extraction failed) are filled in
-- by a background pass that resumes after restarts. The text itself is only in
-- the search index, never here.
--   attachment_state: 0 = not looked at yet, 1 = indexed, 2 = failed (tried
--   again after attachment_retry_at), 3 = given up after repeated failures.
-- A header re-sync replaces the row (INSERT OR REPLACE), which resets these
-- along with body_cached: the message is then indexed again anyway.
ALTER TABLE messages ADD COLUMN attachment_state INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN attachment_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN attachment_retry_at INTEGER NOT NULL DEFAULT 0;
-- Attachments whose text went into the index.
ALTER TABLE messages ADD COLUMN attachments_indexed INTEGER NOT NULL DEFAULT 0;

-- The backfill asks every sync for the newest messages still to do; like
-- idx_messages_unindexed (V063) this only holds those rows.
CREATE INDEX IF NOT EXISTS idx_messages_attachments_pending
    ON messages(date_epoch DESC)
    WHERE has_attachments = 1 AND body_cached = 1 AND attachment_state IN (0, 2);
