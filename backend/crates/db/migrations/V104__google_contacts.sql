-- Google Contacts (contacts::google): "My Contacts" of a connected Google
-- account through the People API, two-way, as one address book per account.

-- The account's Contacts switch and how its last contacts sync went.
ALTER TABLE google_accounts ADD COLUMN contacts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE google_accounts ADD COLUMN contact_status TEXT;
ALTER TABLE google_accounts ADD COLUMN contact_error TEXT;
ALTER TABLE google_accounts ADD COLUMN contact_last_ok_at INTEGER;
-- How the first sync went ({"linked": contacts of Rave's own now linked to
-- a Google contact, "added": new ones}), shown on the account's card until
-- the user dismisses it.
ALTER TABLE google_accounts ADD COLUMN contact_summary TEXT;

-- Cards are matched to contacts by address in any case.
CREATE INDEX IF NOT EXISTS idx_contacts_email_nocase ON contacts(email COLLATE NOCASE);

-- Address books belong to a CalDAV account (`source_id`) or to a Google
-- account (`google_id`), one of them. SQLite cannot change a column's
-- foreign key, so the two tables are made again (children first, so that
-- dropping the old book table cascades to nothing) and renamed back; the
-- rename carries the foreign key of `card_objects` with it.
CREATE TABLE card_books_v104 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id INTEGER REFERENCES cal_sources(id) ON DELETE CASCADE,
    google_id INTEGER REFERENCES google_accounts(id) ON DELETE CASCADE,
    -- The collection's URL (CardDAV), `people/me` (Google).
    remote_id TEXT NOT NULL,
    name TEXT NOT NULL,
    can_write INTEGER NOT NULL DEFAULT 0,
    sync_token TEXT,
    ctag TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    -- When the sync token was handed out (Google's expire after 7 days).
    synced_at INTEGER,
    CHECK ((source_id IS NULL) <> (google_id IS NULL)),
    UNIQUE (source_id, remote_id),
    UNIQUE (google_id, remote_id)
);
INSERT INTO card_books_v104 (id, source_id, remote_id, name, can_write, sync_token, ctag, enabled)
    SELECT id, source_id, remote_id, name, can_write, sync_token, ctag, enabled FROM card_books;

-- Google: `href` and `url_path` are the person's resource name, `raw` a
-- vCard made by Rave from the person; `person` is the person as Google
-- sent it (the fields Rave asks for, for writes that keep what Rave does not
-- show), `photo_src` the URL of its photo (none: no photo, or Google's
-- placeholder) and `photo_url` the URL the photo in `raw` was fetched from.
CREATE TABLE card_objects_v104 (
    book_id INTEGER NOT NULL REFERENCES card_books_v104(id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    url_path TEXT NOT NULL,
    etag TEXT,
    uid TEXT,
    raw TEXT NOT NULL,
    person TEXT,
    photo_src TEXT,
    photo_url TEXT,
    PRIMARY KEY (book_id, href)
);
INSERT INTO card_objects_v104 (book_id, href, url_path, etag, uid, raw)
    SELECT book_id, href, url_path, etag, uid, raw FROM card_objects;

DROP TABLE card_objects;
DROP TABLE card_books;
ALTER TABLE card_books_v104 RENAME TO card_books;
ALTER TABLE card_objects_v104 RENAME TO card_objects;

-- Photos of contacts of Rave's own: those of synced contacts kept in Rave
-- when their address book went (Google Contacts switched off or the account
-- removed, keeping its contacts). `version` is `contacts.photo`'s.
CREATE TABLE IF NOT EXISTS contact_photos (
    contact_id TEXT PRIMARY KEY REFERENCES contacts(id) ON DELETE CASCADE,
    mime TEXT NOT NULL,
    data BLOB NOT NULL,
    version TEXT NOT NULL
);
