-- An address book's switch (0: its contacts are not synced or kept; it is
-- listed so it can be turned on again). New books found are on.
ALTER TABLE card_books ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;
