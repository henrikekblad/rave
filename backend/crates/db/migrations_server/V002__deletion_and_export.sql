-- Deferred deletion and the export notice (Administration → Users).

-- Deleted by an administrator: sign-in is off and Rave's data is gone; the
-- mail is kept until this time plus USER_DELETE_GRACE_DAYS, then purged.
ALTER TABLE users ADD COLUMN deletion_pending_at INTEGER;

-- An administrator exported the mailbox at this time; shown to the user
-- under My account → Mailbox until they dismiss it (then NULL).
ALTER TABLE users ADD COLUMN export_notice_at INTEGER;
