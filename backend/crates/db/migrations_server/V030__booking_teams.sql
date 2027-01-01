-- Booking pages for teams (#331, `crate::booking::team`): the users of this
-- server a page's owner invited as hosts, and whether they accepted. Across
-- users, so here and not in the owner's database (as `calendar_shares`).
-- Until a host accepts, nothing of theirs is read; deleting the row (they
-- leave, the owner removes them, the page goes) is the whole revocation.
CREATE TABLE booking_team_members (
    -- The page (its slug, `booking_links.token`) and its owner.
    page_slug    TEXT NOT NULL,
    owner_hash   TEXT NOT NULL,
    owner_login  TEXT NOT NULL,
    -- The page's title, for the host's list (refreshed when the page is saved).
    page_title   TEXT NOT NULL DEFAULT '',
    member_hash  TEXT NOT NULL,
    member_login TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('invited', 'accepted')),
    -- The host's own calendar bookings go into (their database), once accepted.
    calendar_id  INTEGER,
    -- The host's other calendars block times too (else only that calendar).
    busy_all     INTEGER NOT NULL DEFAULT 1,
    invited_at   INTEGER NOT NULL,
    accepted_at  INTEGER,
    PRIMARY KEY (page_slug, member_hash)
);
CREATE INDEX booking_team_members_member ON booking_team_members (member_hash);
CREATE INDEX booking_team_members_owner ON booking_team_members (owner_hash);
