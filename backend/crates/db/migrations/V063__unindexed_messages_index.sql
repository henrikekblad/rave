-- The deep indexer asks every sync (30 s) for the newest messages without a
-- cached body. Without an index that was a scan of the whole messages table,
-- hundreds of MB read per sync on a large mailbox even when nothing was left
-- to index. This partial index only holds those rows, so the question costs
-- next to nothing once the mailbox is indexed.
CREATE INDEX IF NOT EXISTS idx_messages_unindexed
    ON messages(date_epoch DESC)
    WHERE body_cached = 0 AND index_failures < 3;
