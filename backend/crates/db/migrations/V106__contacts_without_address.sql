-- Contacts without an email address (a phone number, a name or a company
-- is enough): `email` is '' for them. The column stays NOT NULL and the
-- table is not made again: SQLite cannot drop NOT NULL in place, and making
-- `contacts` again inside the migration's transaction (foreign keys on)
-- would cascade to `contact_group_members` and `contact_photos` when the
-- old table is dropped. Addresses stay unique when there is one; any number
-- of contacts have none.
DROP INDEX IF EXISTS idx_contacts_email;
CREATE UNIQUE INDEX IF NOT EXISTS idx_contacts_email ON contacts(email) WHERE email <> '';
