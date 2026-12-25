-- Messages that carry a meeting invitation, for the has:invite search (finding
-- them by their attachment list read the bodies of every cached message).
ALTER TABLE messages ADD COLUMN is_invite INTEGER NOT NULL DEFAULT 0;

UPDATE messages SET is_invite = 1
WHERE message_id IN (SELECT message_id FROM invite_messages)
   OR attachments_json LIKE '%text/calendar%'
   OR lower(attachments_json) LIKE '%.ics"%';

CREATE INDEX IF NOT EXISTS idx_messages_invite ON messages(date_epoch DESC) WHERE is_invite = 1;
