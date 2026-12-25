-- A Google account's calendar can be turned off without disconnecting the
-- account (its mail, contacts, tasks or Drive import stay): 0 = not synced,
-- its events kept in a calendar of the user's own or removed when turned off
-- (calendar::google::keep).
ALTER TABLE google_accounts ADD COLUMN calendar INTEGER NOT NULL DEFAULT 1;
