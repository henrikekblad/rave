-- Saved searches for the chat list too: `kind` is 'mail' (the folder list's,
-- as before) or 'chat' (chips over the chat list: a filter such as
-- `network:whatsapp is:unread`).
ALTER TABLE saved_searches ADD COLUMN kind TEXT NOT NULL DEFAULT 'mail';
