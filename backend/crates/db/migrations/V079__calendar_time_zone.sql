-- The IANA time zone of a local event's floating times (the browser's zone when
-- it was saved, or the TZID of an imported event), so reminders fire at the
-- right instant. calendar_settings keeps the zone last seen, for events saved
-- before this column existed.
ALTER TABLE calendar_events ADD COLUMN time_zone TEXT;
ALTER TABLE calendar_settings ADD COLUMN time_zone TEXT;
