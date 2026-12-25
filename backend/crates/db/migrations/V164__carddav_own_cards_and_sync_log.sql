-- The CardDAV server (#15), Rave's own address book and sync tokens.
--
-- What a phone wrote on a contact of Rave's own (`contacts.book_id` NULL)
-- that Rave does not model (a nickname, a website, other apps' X-
-- properties...): its card as sent, without its photo (`contact_photos`
-- keeps that), and its UID when it is not the contact's id. The card served
-- is the contact's fields as Rave has them, with this card's other lines
-- carried through. No row: nothing to carry.
CREATE TABLE IF NOT EXISTS own_cards (
    contact_id TEXT PRIMARY KEY REFERENCES contacts(id) ON DELETE CASCADE ON UPDATE CASCADE,
    uid TEXT,
    raw TEXT NOT NULL
);

-- Sync tokens that outlive a restart: per address book (`contacts`,
-- `book-<id>`), the last change number handed out and the oldest one a token
-- may still name (`floor`: removals before it were pruned). `epoch` is new
-- each time a book's log starts, so a token of an earlier log is refused.
CREATE TABLE IF NOT EXISTS carddav_sync (
    coll TEXT PRIMARY KEY,
    epoch TEXT NOT NULL,
    seq INTEGER NOT NULL DEFAULT 0,
    floor INTEGER NOT NULL DEFAULT 0
);

-- Each card's last change: its ETag, or NULL once removed (kept until
-- pruned), at change number `seq`.
CREATE TABLE IF NOT EXISTS carddav_changes (
    coll TEXT NOT NULL REFERENCES carddav_sync(coll) ON DELETE CASCADE,
    name TEXT NOT NULL,
    etag TEXT,
    seq INTEGER NOT NULL,
    changed_at INTEGER NOT NULL,
    PRIMARY KEY (coll, name)
);

CREATE INDEX IF NOT EXISTS idx_carddav_changes_seq ON carddav_changes(coll, seq);
