-- The threaded message list walks a folder newest-first until it has a page of
-- distinct threads, then aggregates only those threads. Both steps need the
-- thread key COALESCE(thread_id, CAST(uid AS TEXT)) in an index (the queries
-- must spell the expression exactly like this for SQLite to use it).

-- Newest-first walk, index only, no temp B-tree for the uid tie-break. It
-- starts with (folder, date_epoch DESC), so it replaces idx_messages_folder_date.
CREATE INDEX IF NOT EXISTS idx_messages_folder_date_thread
    ON messages(folder, date_epoch DESC, uid DESC, COALESCE(thread_id, CAST(uid AS TEXT)));
DROP INDEX IF EXISTS idx_messages_folder_date;

-- Per-thread counts (total, unread) and the folder's thread count.
CREATE INDEX IF NOT EXISTS idx_messages_folder_thread
    ON messages(folder, COALESCE(thread_id, CAST(uid AS TEXT)), flags);
