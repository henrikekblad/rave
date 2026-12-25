-- Settings → Reading: the keyboard shortcut set (gmail, outlook, thunderbird
-- or off). Gmail's keys are the default.
ALTER TABLE display_preferences ADD COLUMN keyboard_shortcuts TEXT NOT NULL DEFAULT 'gmail';
