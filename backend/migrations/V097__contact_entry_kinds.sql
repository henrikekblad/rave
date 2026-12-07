-- What kind of address a contact's first address is ({"types":["work"],
-- "label":"..."}): vCard TYPEs Rave knows and a label of the user's own.
-- Phones and the other addresses (`phones`, `emails`) keep theirs in their
-- JSON entries ({"value","types","label"}; plain strings are read as
-- entries without a kind).
ALTER TABLE contacts ADD COLUMN email_kind TEXT NOT NULL DEFAULT '{}';
