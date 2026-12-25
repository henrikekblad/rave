-- Show ISO week numbers in the calendar.
ALTER TABLE calendar_settings ADD COLUMN show_week_numbers INTEGER NOT NULL DEFAULT 1;
