-- CardDAV address books of CalDAV accounts (calendar::carddav), two-way:
-- the account's Contacts switch, the address books found under its
-- addressbook-home-set, each book's vCards (raw, kept for surgical edits),
-- and the contacts made from them.

-- The Contacts switch (0 off), where the address books live, and how the
-- last contacts sync went (an account's own status is its calendars').
ALTER TABLE cal_sources ADD COLUMN contacts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE cal_sources ADD COLUMN card_home_url TEXT;
ALTER TABLE cal_sources ADD COLUMN card_status TEXT;
ALTER TABLE cal_sources ADD COLUMN card_error TEXT;
ALTER TABLE cal_sources ADD COLUMN card_error_detail TEXT;
ALTER TABLE cal_sources ADD COLUMN card_last_ok_at INTEGER;

CREATE TABLE IF NOT EXISTS card_books (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER NOT NULL REFERENCES cal_sources(id) ON DELETE CASCADE,
    -- The collection's URL.
    remote_id TEXT NOT NULL,
    name TEXT NOT NULL,
    -- The server lets the user write (`current-user-privilege-set`).
    can_write INTEGER NOT NULL DEFAULT 0,
    sync_token TEXT,
    ctag TEXT,
    UNIQUE (source_id, remote_id)
);

-- `href` is the path compared percent-decoded; `url_path` as the server wrote it.
CREATE TABLE IF NOT EXISTS card_objects (
    book_id INTEGER NOT NULL REFERENCES card_books(id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    url_path TEXT NOT NULL,
    etag TEXT,
    uid TEXT,
    raw TEXT NOT NULL,
    PRIMARY KEY (book_id, href)
);

-- A contact that comes from a vCard: its book and object. Contacts without
-- a book are Rave's own. Phones and the addresses after the first as JSON arrays.
ALTER TABLE contacts ADD COLUMN book_id INTEGER;
ALTER TABLE contacts ADD COLUMN card_href TEXT;
ALTER TABLE contacts ADD COLUMN phones TEXT NOT NULL DEFAULT '[]';
ALTER TABLE contacts ADD COLUMN emails TEXT NOT NULL DEFAULT '[]';

CREATE INDEX IF NOT EXISTS idx_contacts_card ON contacts(book_id, card_href);
