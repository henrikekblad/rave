-- Reminders of Google events: the event's own popup reminders (minutes before
-- start, JSON array), or NULL to use its calendar's default reminders.
ALTER TABLE google_events ADD COLUMN reminders TEXT;
ALTER TABLE google_calendars ADD COLUMN default_reminders TEXT;
UPDATE google_calendars SET sync_token = NULL;
