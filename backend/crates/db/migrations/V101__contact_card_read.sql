-- Which reading of vCards a contact from an address book was made with
-- (contacts::address_books::CARD_READ): older ones are read again from
-- their stored vCards at the next sync, so what Rave reads of a card since
-- (kinds, photos, birthdays, postal addresses) is filled in.
ALTER TABLE contacts ADD COLUMN card_read INTEGER NOT NULL DEFAULT 0;
