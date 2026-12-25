-- The week's first day follows the language and region unless chosen (-1 =
-- Automatic). Sunday (0) was only the column default, never offered as
-- "automatic", so rows still on it move to Automatic; Monday and Saturday,
-- which someone picked, stay. New rows get -1 from the INSERT in
-- db/calendar.rs (SQLite cannot change a column default).
UPDATE calendar_settings SET week_starts_on = -1 WHERE week_starts_on = 0;
