-- Inline (cid:) images of cached message bodies, stored once instead of as
-- base64 data: URIs inside messages.body_html. The cached HTML keeps the
-- original cid: references; the message response points them at
-- /api/inline/{inline_key}/{part}/{filename}.
--
-- inline_key is a hash of the message's inline parts (index, type, name and
-- bytes): the same mail in another folder (moved, or a copy in Sent) shares the
-- rows, and a forged duplicate Message-ID cannot replace another mail's images.
CREATE TABLE IF NOT EXISTS inline_parts (
    inline_key   TEXT    NOT NULL,
    part         INTEGER NOT NULL,
    content_id   TEXT    NOT NULL,
    content_type TEXT    NOT NULL,
    filename     TEXT,
    data         BLOB    NOT NULL,
    PRIMARY KEY (inline_key, part)
);

-- NULL: cached before V056 (the HTML may still carry data: images; converted
-- the next time the message is opened). '': no inline parts.
ALTER TABLE messages ADD COLUMN inline_key TEXT;
CREATE INDEX IF NOT EXISTS idx_messages_inline_key ON messages(inline_key) WHERE inline_key IS NOT NULL AND inline_key != '';

-- Parts go when the last cached message that uses them goes (deleted, or
-- re-cached with other parts).
CREATE TRIGGER IF NOT EXISTS inline_parts_gc_delete
AFTER DELETE ON messages
WHEN OLD.inline_key IS NOT NULL AND OLD.inline_key != ''
BEGIN
    DELETE FROM inline_parts
    WHERE inline_key = OLD.inline_key
      AND NOT EXISTS (SELECT 1 FROM messages WHERE inline_key = OLD.inline_key);
END;

CREATE TRIGGER IF NOT EXISTS inline_parts_gc_update
AFTER UPDATE OF inline_key ON messages
WHEN OLD.inline_key IS NOT NULL AND OLD.inline_key != '' AND OLD.inline_key IS NOT NEW.inline_key
BEGIN
    DELETE FROM inline_parts
    WHERE inline_key = OLD.inline_key
      AND NOT EXISTS (SELECT 1 FROM messages WHERE inline_key = OLD.inline_key);
END;
