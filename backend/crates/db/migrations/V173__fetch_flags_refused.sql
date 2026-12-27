-- Sending read, starred and answered back to the source (#176, V169): the
-- folders at the source whose server refused the change (UID STORE answered
-- NO or BAD: a read-only folder, an ACL, a full quota), as a JSON object of
-- folder name -> refusals in a row (#274). A folder refused
-- fetch::flags::GIVE_UP times in a row is no longer sent to, and the
-- account's card says so; turning the option off (and on again) or
-- changing the account's server or login clears it. NULL: none.
ALTER TABLE fetch_accounts ADD COLUMN flags_refused TEXT;
