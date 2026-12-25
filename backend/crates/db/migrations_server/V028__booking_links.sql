-- Booking pages and calendar share links (#263, `crate::booking`). The pages,
-- their bookings and the links live in the owner's database; this maps a
-- public address to its owner, so a visitor's request opens the one
-- database it is for (and nothing is listed or guessed: the tokens are
-- random). Deleting a row is the whole revocation.
CREATE TABLE booking_links (
    -- A page's slug (/b/<slug>) or a share link's token (/c/<token>).
    token       TEXT PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('page', 'calendar')),
    owner_hash  TEXT NOT NULL,
    owner_login TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX booking_links_owner ON booking_links (owner_hash);

-- Bookings that signed-in users of this server made on others' pages, for
-- their "My bookings": which owner's database holds each one.
CREATE TABLE booking_index (
    owner_hash  TEXT NOT NULL,
    booking_id  TEXT NOT NULL,
    booker_hash TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (owner_hash, booking_id)
);
CREATE INDEX booking_index_booker ON booking_index (booker_hash, created_at);
