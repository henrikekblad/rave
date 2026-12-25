-- Per-account inbox and quick filters.
--
-- fetched_from: the account a fetched message came from, as the
-- `X-Rave-Fetched-From` header names it (fetch/deliver.rs); '' for mail that
-- arrived directly in this mailbox; NULL while not known yet (cached before
-- V085: the sync worker fills those in from the cached headers or the server,
-- the inbox first, a batch per cycle).
ALTER TABLE messages ADD COLUMN fetched_from TEXT;

-- One account's part of a folder, newest first. Partial (only known sources)
-- so that the planner keeps using the older indexes for queries without a
-- source term (`fetched_from = ?` implies NOT NULL).
CREATE INDEX IF NOT EXISTS idx_messages_folder_source_date
    ON messages(folder, fetched_from, date_epoch DESC, uid DESC, COALESCE(thread_id, CAST(uid AS TEXT))) WHERE fetched_from IS NOT NULL;

-- Messages whose source is not known yet: what the backfill has left to do.
-- Holds the whole cache right after this migration and empties as it runs.
CREATE INDEX IF NOT EXISTS idx_messages_folder_unknown_source
    ON messages(folder, uid) WHERE fetched_from IS NULL;

-- Unread messages per account (the counts in the folder tree) come from V074's
-- partial index of unread messages: one row lookup per unread message.

-- Quick filters (Starred, Attachments): small partial indexes in list order
-- (as idx_messages_folder_date_thread, V043), so a filtered page and its count
-- read only the matching messages.
CREATE INDEX IF NOT EXISTS idx_messages_folder_flagged_date
    ON messages(folder, date_epoch DESC, uid DESC, COALESCE(thread_id, CAST(uid AS TEXT))) WHERE flags LIKE '%\Flagged%';
CREATE INDEX IF NOT EXISTS idx_messages_folder_attachments_date
    ON messages(folder, date_epoch DESC, uid DESC, COALESCE(thread_id, CAST(uid AS TEXT))) WHERE has_attachments = 1;
