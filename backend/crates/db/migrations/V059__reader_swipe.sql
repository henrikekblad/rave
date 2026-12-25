-- What swiping an opened message right or left does on a phone (Settings → Display).
ALTER TABLE display_preferences ADD COLUMN reader_swipe_right TEXT NOT NULL DEFAULT 'next';
ALTER TABLE display_preferences ADD COLUMN reader_swipe_left TEXT NOT NULL DEFAULT 'back';
