-- The confirmation mails a meeting poll sent to addresses typed with its
-- link (`crate::polls::flow::vote`), for the caps per poll and per mailbox:
-- a participant waits with one address at a time, so counting the waiting
-- addresses let one voter who kept changing theirs mail without end. A row
-- goes once its address is confirmed, or a day after it was sent.
CREATE TABLE IF NOT EXISTS poll_confirmation_mails (
    poll_id        INTEGER NOT NULL REFERENCES polls(id) ON DELETE CASCADE,
    -- Not a reference: a participant removed and back again still counts.
    participant_id INTEGER NOT NULL,
    -- `booking::address_key` of the address (`a.lice+x@` is `alice@`).
    mailbox        TEXT NOT NULL,
    sent_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS poll_confirmation_mails_poll ON poll_confirmation_mails (poll_id, sent_at);
