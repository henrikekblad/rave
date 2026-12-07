-- A contact of Rave's own that an address book's card took over (same
-- address): its own fields as they were (JSON), put back when the card goes
-- away or its book is switched off. NULL: not taken over.
ALTER TABLE contacts ADD COLUMN local_fields TEXT;
