-- Layout options (Settings → Display → Reading), followed by every device:
-- where the reading pane sits (right, bottom or off), whether the list groups
-- messages into conversations, and when an opened message is marked read
-- (0 = when opened, 1-60 = after that many seconds, -1 = never automatically).
ALTER TABLE display_preferences ADD COLUMN reading_pane TEXT NOT NULL DEFAULT 'right';
ALTER TABLE display_preferences ADD COLUMN conversation_view INTEGER NOT NULL DEFAULT 1;
ALTER TABLE display_preferences ADD COLUMN mark_read_delay INTEGER NOT NULL DEFAULT 0;
