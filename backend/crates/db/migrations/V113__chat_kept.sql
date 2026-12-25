-- Chat messages others deleted, kept on the user's request (feature
-- `matrix`, Settings → Chat → "Keep messages others delete", user_meta
-- `chat.keep_deleted`; db/chat_kept.rs, matrix/index.rs).
--
-- A row with `kind` NULL is a file message noted when it arrived (its
-- content JSON in `media`: the homeserver prunes the content of a deleted
-- event, so the file could not be found again). `kind` is set when someone
-- else deletes the message: `deleted` (by its sender or a moderator) or
-- `disappeared` (a disappearing-message timer). The text and names are a
-- copy of the chat search index's, so a kept message survives a new index.
-- Leaving a chat or disconnecting an account removes its rows, as the
-- index's.
CREATE TABLE IF NOT EXISTS chat_kept (
    account TEXT NOT NULL,
    event_id TEXT NOT NULL,
    room_id TEXT NOT NULL,
    room_name TEXT NOT NULL DEFAULT '',
    network TEXT NOT NULL DEFAULT '',
    sender TEXT NOT NULL DEFAULT '',
    sender_name TEXT NOT NULL DEFAULT '',
    ts INTEGER NOT NULL DEFAULT 0,
    msgtype TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    filename TEXT NOT NULL DEFAULT '',
    media TEXT,
    kind TEXT,
    deleted_by TEXT NOT NULL DEFAULT '',
    deleted_at INTEGER NOT NULL DEFAULT 0,
    noted_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, event_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS chat_kept_room ON chat_kept (account, room_id);
CREATE INDEX IF NOT EXISTS chat_kept_kind ON chat_kept (kind, noted_at);
