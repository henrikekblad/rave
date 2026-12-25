-- More of each Google event: conference (Meet link, phone numbers, PIN),
-- guests with names and answers, attachments. Calendars are synced in full
-- once more to fill them in.
ALTER TABLE google_events ADD COLUMN conference TEXT;
ALTER TABLE google_events ADD COLUMN guests TEXT;
ALTER TABLE google_events ADD COLUMN attachments TEXT;
UPDATE google_calendars SET sync_token = NULL;

-- Which mail carried the invitation to which event (iCalendar UID), so the
-- calendar can link to it.
CREATE TABLE IF NOT EXISTS invite_messages (
    ical_uid TEXT NOT NULL,
    message_id TEXT NOT NULL,
    PRIMARY KEY (ical_uid, message_id)
);
