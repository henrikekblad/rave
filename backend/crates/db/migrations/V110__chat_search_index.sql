-- Chat search (feature `matrix`, search/chat.rs, matrix/index.rs): what the
-- chat search index still has to do. The text itself lives only in the
-- index (DATA_DIR/<user>/tantivy-chat/).
--
-- chat_index_rooms: history read backwards per joined room, resumable:
-- `token` is where the next page starts (NULL: from the newest event),
-- `done` once the start of the room's history was reached. Sync does not
-- deliver every event of a room that is not open (sliding sync sends a
-- room's latest events only), so a room whose activity (`last_ts`) is newer
-- than `synced_ts` is read again from its newest event down to there.
CREATE TABLE IF NOT EXISTS chat_index_rooms (
    account TEXT NOT NULL,
    room_id TEXT NOT NULL,
    token TEXT,
    done INTEGER NOT NULL DEFAULT 0,
    events INTEGER NOT NULL DEFAULT 0,
    last_ts INTEGER NOT NULL DEFAULT 0,
    synced_ts INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, room_id)
) WITHOUT ROWID;

-- Messages that could not be decrypted yet: indexed when their room key
-- arrives (or a later retry finds it), never as ciphertext.
CREATE TABLE IF NOT EXISTS chat_index_utd (
    account TEXT NOT NULL,
    event_id TEXT NOT NULL,
    room_id TEXT NOT NULL,
    session_id TEXT NOT NULL DEFAULT '',
    attempts INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, event_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS chat_index_utd_session ON chat_index_utd (account, session_id);

-- Files posted in chats whose text goes to Tika: state 0 to do, 1 done,
-- 2 failed (retry at retry_at), 3 given up (as db/attachment_index.rs).
CREATE TABLE IF NOT EXISTS chat_index_files (
    account TEXT NOT NULL,
    event_id TEXT NOT NULL,
    room_id TEXT NOT NULL,
    ts INTEGER NOT NULL DEFAULT 0,
    state INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, event_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS chat_index_files_todo ON chat_index_files (account, state, retry_at);
