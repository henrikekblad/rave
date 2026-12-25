-- Colour palette of the app (Settings → Display), followed by every device.
ALTER TABLE display_preferences ADD COLUMN palette TEXT NOT NULL DEFAULT 'rave';
ALTER TABLE display_preferences ADD COLUMN custom_accent TEXT NOT NULL DEFAULT '#d9772b';
ALTER TABLE display_preferences ADD COLUMN custom_tint TEXT NOT NULL DEFAULT 'warm';
