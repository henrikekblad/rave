-- A forward waiting in the Outbox: the Message-ID of the message it
-- forwards, marked $Forwarded once it has gone out (`send::original`).
ALTER TABLE outbox ADD COLUMN forwarded TEXT;
