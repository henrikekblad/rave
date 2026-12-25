-- Bookings found in mail (#264): flights, trains, buses, hotels, restaurant
-- tables, tickets and rental cars that senders describe with schema.org
-- (JSON-LD or microdata), read when a message's body is fetched or opened.
--
-- One row per booking in a message, by its Message-ID (a message moved to
-- another folder keeps its bookings). `data` is the booking as Rave read it
-- (JSON, `bookings::Booking`); `starts_at`/`ends_at` are epoch seconds for
-- ordering and the "Happening soon" window (times without a UTC offset taken
-- as UTC). `item_key` names the booking itself across mails, so a changed or
-- cancelled booking mailed again is the same item.
CREATE TABLE IF NOT EXISTS mail_bookings (
    message_id TEXT NOT NULL,
    idx INTEGER NOT NULL,
    item_key TEXT NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL,
    starts_at INTEGER NOT NULL,
    ends_at INTEGER NOT NULL,
    PRIMARY KEY (message_id, idx)
);

CREATE INDEX IF NOT EXISTS idx_mail_bookings_starts ON mail_bookings(starts_at);
CREATE INDEX IF NOT EXISTS idx_mail_bookings_key ON mail_bookings(item_key);

-- Messages whose HTML was read for bookings, with how many were found and
-- the reader's version (a newer reader reads them again). Only mail that
-- mentions schema.org at all gets a row.
CREATE TABLE IF NOT EXISTS mail_booking_scans (
    message_id TEXT PRIMARY KEY,
    found INTEGER NOT NULL,
    version INTEGER NOT NULL,
    scanned_at INTEGER NOT NULL
);

-- What the user did with a booking (`item_key`): the calendar event made
-- from it (adding again updates that event), and whether it was dismissed
-- from "Happening soon".
CREATE TABLE IF NOT EXISTS mail_booking_links (
    item_key TEXT PRIMARY KEY,
    event_id TEXT,
    dismissed INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);
