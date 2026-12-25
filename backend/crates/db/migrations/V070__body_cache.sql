-- Message bodies are no longer kept for ever (see crate::body_cache): the
-- body of recent and recently opened mail stays cached, the rest is dropped
-- once it is in the search index and fetched from IMAP again when opened.
--
-- indexed: the search index has what it needs from this message (body text
-- and, with Tika, attachment text), whether or not the body is still cached.
-- The deep indexer's cursor, which used to be body_cached = 0.
--
-- DEFAULT 1 so that no cached row is rewritten here: adding a column does not
-- touch existing rows, but an UPDATE of a row with a cached body rewrites the
-- whole row (several GB on a large mailbox, all of it through the WAL). Only
-- rows without a body (small) are set to 0 below. New rows are inserted with
-- indexed = 0 explicitly (db::messages::upsert_message).
ALTER TABLE messages ADD COLUMN indexed INTEGER NOT NULL DEFAULT 1;
UPDATE messages SET indexed = 0 WHERE body_cached = 0;

-- When the message was last opened (Unix seconds; 0 = not since V070). The
-- cache keeps the bodies of mail opened in the last BODY_CACHE_RECENT_OPEN_DAYS.
ALTER TABLE messages ADD COLUMN body_opened_at INTEGER NOT NULL DEFAULT 0;

-- The deep indexer's queue and the attachment backfill follow `indexed`.
DROP INDEX IF EXISTS idx_messages_unindexed;
CREATE INDEX IF NOT EXISTS idx_messages_unindexed
    ON messages(date_epoch DESC)
    WHERE indexed = 0 AND index_failures < 3;

DROP INDEX IF EXISTS idx_messages_attachments_pending;
CREATE INDEX IF NOT EXISTS idx_messages_attachments_pending
    ON messages(date_epoch DESC)
    WHERE has_attachments = 1 AND indexed = 1 AND attachment_state IN (0, 2);

-- The rows with a cached body, oldest first: what the pruning looks at (a
-- few thousand rows once pruned, instead of a scan of the whole table).
CREATE INDEX IF NOT EXISTS idx_messages_body_cached
    ON messages(date_epoch)
    WHERE body_cached = 1;

-- A search index rebuild in progress (one row): it survives a restart and
-- resumes after the last message indexed. Bodies that are not cached are
-- fetched again by the deep indexer (indexed = 0).
CREATE TABLE IF NOT EXISTS search_rebuild (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    -- The index was cleared (a restart before that clears it again).
    cleared     INTEGER NOT NULL DEFAULT 0,
    after_rowid INTEGER NOT NULL DEFAULT 0,
    started_at  INTEGER NOT NULL
);
