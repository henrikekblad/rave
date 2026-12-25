-- V104 made `card_books` again; its AUTOINCREMENT counter then started at
-- the largest id kept, so the id of a book removed before could be handed
-- out again. The counter goes to at least the largest id a book or a
-- contact still names (best effort: higher ids used before are not known).
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'card_books', 0 WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'card_books');
UPDATE sqlite_sequence
   SET seq = MAX(seq, COALESCE((SELECT MAX(id) FROM card_books), 0), COALESCE((SELECT MAX(book_id) FROM contacts), 0))
 WHERE name = 'card_books';

-- Contacts that name a book that is gone are Rave's own, as they are now
-- (as when a book goes keeping its contacts); none is removed.
UPDATE contacts
   SET book_id = NULL, card_href = NULL, local_fields = NULL, card_read = 0,
       photo = COALESCE((SELECT version FROM contact_photos p WHERE p.contact_id = contacts.id), '')
 WHERE book_id IS NOT NULL AND book_id NOT IN (SELECT id FROM card_books);

-- Google photos that could not be fetched: how often, and not before when
-- to try again, so failing ones neither block the others nor are asked for
-- at every sync.
ALTER TABLE card_objects ADD COLUMN photo_tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE card_objects ADD COLUMN photo_retry_at INTEGER;
