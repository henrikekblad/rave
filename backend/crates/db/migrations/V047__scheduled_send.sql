-- Send later: an outbox entry the user scheduled for a chosen time, rather
-- than one waiting out the few-second undo-send window. Both are drained by
-- the same worker at send_after; the flag lets the Outbox show the send time
-- and offer "Send now", and lets the background watch keep the login (and
-- the worker) alive until the message has gone, also across restarts.
ALTER TABLE outbox ADD COLUMN scheduled INTEGER NOT NULL DEFAULT 0;
