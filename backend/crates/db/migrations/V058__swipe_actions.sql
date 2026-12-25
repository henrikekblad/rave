-- What swiping a message row right or left does on a phone (Settings → Display).
ALTER TABLE display_preferences ADD COLUMN swipe_right TEXT NOT NULL DEFAULT 'read';
ALTER TABLE display_preferences ADD COLUMN swipe_left TEXT NOT NULL DEFAULT 'archive';
