-- How dates are written: 'browser' (the browser's language) or 'iso'.
ALTER TABLE display_preferences ADD COLUMN date_format TEXT NOT NULL DEFAULT 'browser';
