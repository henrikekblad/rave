-- Updates held back while a meeting is dragged in the calendar (#270): an
-- outgoing REQUEST that waits a minute in the outbox for more changes to
-- the same event, so its guests get one update with the final time. The
-- event as its guests last had it (its iCalendar object and their answers,
-- JSON), carried from one held-back update to the next: when the event
-- comes back to it before the update goes out, nothing is sent and the
-- answers are restored. NULL for every other message.
ALTER TABLE itip_log ADD COLUMN baseline TEXT;
