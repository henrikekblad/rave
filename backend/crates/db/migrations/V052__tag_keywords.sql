-- Tags become IMAP keywords on the mail server (see src/tag_keywords.rs).
-- The keyword is filled in by the backend (it needs IMAP modified UTF-7) the
-- first time the tags are read; it stays the same when a tag is renamed.
ALTER TABLE tags ADD COLUMN keyword TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_tags_keyword ON tags(keyword COLLATE NOCASE);

-- message_tags now only holds tags on folders whose server refuses new
-- keywords. Rows from before are pushed to the server as keywords on the next
-- sync (and removed once stored there).
INSERT OR REPLACE INTO user_meta (key, value)
    SELECT 'tags_to_push', '1' WHERE EXISTS (SELECT 1 FROM message_tags);
