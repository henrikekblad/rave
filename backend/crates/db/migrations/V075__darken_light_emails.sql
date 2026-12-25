-- Automatic email theme in the dark app theme: 0 (default) shows a message
-- designed for a light background as designed (light); 1 inverts it to dark,
-- the earlier behaviour (dark logos and images on transparent backgrounds
-- could vanish).
ALTER TABLE display_preferences ADD COLUMN darken_light_emails INTEGER NOT NULL DEFAULT 0;
