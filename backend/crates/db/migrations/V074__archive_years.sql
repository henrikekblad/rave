-- Archive by year: the archive folder lists its years in the folder tree
-- ("2025 (3,104)"), each with the unread messages of that year.
--
-- Messages per year are counted from idx_messages_folder_date_thread (V043),
-- which starts with (folder, date_epoch). The unread ones come from this
-- partial index: only unread messages, so it stays small in an archive where
-- nearly everything is read. The count query must spell the WHERE term
-- exactly like this for SQLite to use it.
CREATE INDEX IF NOT EXISTS idx_messages_folder_unread_date
    ON messages(folder, date_epoch) WHERE flags NOT LIKE '%\Seen%';

-- Settings → Reading: show the archive's years in the folder tree (on by default).
ALTER TABLE display_preferences ADD COLUMN archive_by_year INTEGER NOT NULL DEFAULT 1;
