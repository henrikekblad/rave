-- Booking pages and calendar share links (#263, `crate::booking`).
--
-- A booking page belongs to one of the user's own calendars: people book
-- free times in it (mode 'free': a person's calendar) or fixed slots of a
-- resource (mode 'slots': the sauna, the laundry room). The page's public
-- address is its slug; the server database maps a slug to this user
-- (`booking_links`, server V028), the page itself and its bookings live here,
-- next to the events they become, so a booking is checked and written in one
-- write transaction with the calendar it fills.
CREATE TABLE IF NOT EXISTS booking_pages (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Random 16 bytes, base64url (22 characters): /b/<slug>.
    slug        TEXT NOT NULL UNIQUE,
    calendar_id INTEGER NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    mode        TEXT NOT NULL CHECK (mode IN ('free', 'slots')),
    title       TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    enabled     INTEGER NOT NULL DEFAULT 1,
    -- Who may book: 'public' (anyone with the link, after confirming their
    -- address by mail), 'server' (signed-in users of this Rave), 'both', or
    -- 'listed' (only the logins in `allowed`, signed in).
    audience    TEXT NOT NULL DEFAULT 'both' CHECK (audience IN ('public', 'server', 'both', 'listed')),
    -- JSON array of logins (lower case) for 'listed'.
    allowed     TEXT NOT NULL DEFAULT '[]',
    -- JSON (`booking::Rules`): the zone, the weekly hours or slots,
    -- durations, buffers, notice, how far ahead, capacity, limits, approval,
    -- the calendars whose busy times block.
    rules       TEXT NOT NULL DEFAULT '{}',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS booking_pages_calendar ON booking_pages (calendar_id);

-- One booking of a page. Holds its slot while it is 'unverified' (until
-- `hold_until`: the booker has not confirmed their address yet), 'pending'
-- (the owner approves) or 'confirmed'; 'cancelled', 'declined' and
-- 'expired' hold nothing and are kept for the lists.
CREATE TABLE IF NOT EXISTS bookings (
    -- Random 16 bytes, hex.
    id           TEXT PRIMARY KEY,
    page_id      INTEGER NOT NULL REFERENCES booking_pages(id) ON DELETE CASCADE,
    start_at     INTEGER NOT NULL,
    end_at       INTEGER NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('unverified', 'pending', 'confirmed', 'cancelled', 'declined', 'expired')),
    name         TEXT NOT NULL,
    -- Lower case.
    email        TEXT NOT NULL,
    -- A signed-in booker of this server (else NULL: someone with the link).
    booker_hash  TEXT,
    booker_login TEXT,
    -- The booker's zone, for the mails' times.
    time_zone    TEXT,
    note         TEXT NOT NULL DEFAULT '',
    -- The event in the page's calendar (pending and confirmed bookings).
    event_id     TEXT,
    -- SHA-256 (hex) of the booker's manage token (the cancel and move link)
    -- and of the address confirmation token; the tokens are only mailed.
    secret_hash  TEXT NOT NULL,
    verify_hash  TEXT,
    hold_until   INTEGER,
    -- 'booker' or 'owner', when cancelled.
    cancelled_by TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS bookings_page_time ON bookings (page_id, start_at);
CREATE INDEX IF NOT EXISTS bookings_page_email ON bookings (page_id, email);
CREATE INDEX IF NOT EXISTS bookings_booker ON bookings (booker_hash);

-- Read-only links to a calendar (#263): an ICS feed and a web view at
-- /c/<token>, showing busy times only, titles, or every detail.
CREATE TABLE IF NOT EXISTS calendar_links (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Random 24 bytes, base64url (32 characters).
    token        TEXT NOT NULL UNIQUE,
    calendar_id  INTEGER NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    level        TEXT NOT NULL CHECK (level IN ('busy', 'titles', 'full')),
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX IF NOT EXISTS calendar_links_calendar ON calendar_links (calendar_id);
