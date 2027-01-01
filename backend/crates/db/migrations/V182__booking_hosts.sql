-- The hosts a booking of a team page went to (#331, `crate::booking::team`):
-- the owner and, on a collective page, every host who had accepted, or on a
-- round-robin page the one chosen. A host other than the owner gets a copy
-- of the booking in their own calendar (`event_id`, in their database); the
-- owner's row has none (the booking's own event). A booking without rows
-- was made while its page had no team.
CREATE TABLE IF NOT EXISTS booking_hosts (
    booking_id  TEXT NOT NULL REFERENCES bookings(id) ON DELETE CASCADE,
    host_hash   TEXT NOT NULL,
    host_login  TEXT NOT NULL,
    -- The host's calendar the copy is in (their database), and the copy.
    calendar_id INTEGER NOT NULL,
    event_id    TEXT,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (booking_id, host_hash)
);
CREATE INDEX IF NOT EXISTS booking_hosts_host ON booking_hosts (host_hash);
