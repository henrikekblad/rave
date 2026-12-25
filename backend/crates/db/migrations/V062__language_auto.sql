-- The interface language: 'auto' (the browser's language, else English), 'en'
-- or 'sv'. Until now the setting could not be chosen, so every 'en' is the old
-- default and becomes 'auto'. SQLite cannot change a column default, so new
-- rows get 'auto' from the INSERT in db/display_preferences.rs.
UPDATE display_preferences SET language = 'auto' WHERE language = 'en';
