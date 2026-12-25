-- Unread counts (COUNT of messages without \Seen per folder) are computed on
-- every folder list request; with this covering index they no longer read
-- every message row of every folder.
CREATE INDEX IF NOT EXISTS idx_messages_folder_flags ON messages(folder, flags);
