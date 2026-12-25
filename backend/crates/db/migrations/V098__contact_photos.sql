-- The version of a contact's photo (from its vCard; a hash of the image,
-- part of the photo's URL): '' none, NULL not read yet (contacts synced
-- before photos were read; filled from the stored vCards at the next sync).
ALTER TABLE contacts ADD COLUMN photo TEXT;
