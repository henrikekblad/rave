-- Sending read, starred and answered back to the source (#176, V169): which
-- ledger rows a run looks at. flags_dirty = 1: the state here of the row's
-- message may have changed since it was last looked at (every row once
-- now, and each new row); fetch_flags::candidates reads only these and
-- clears those with nothing to send, so a run no longer works out the
-- state here of every message the account ever fetched.
ALTER TABLE fetch_ledger ADD COLUMN flags_dirty INTEGER NOT NULL DEFAULT 1;
CREATE INDEX IF NOT EXISTS idx_fetch_ledger_flags_dirty ON fetch_ledger(account_id, id) WHERE flags_dirty = 1;

-- A copy of the message cached, changed, moved or removed here, while an
-- account sends flags back at all.
CREATE TRIGGER IF NOT EXISTS fetch_flags_dirty_ins AFTER INSERT ON messages
WHEN NEW.message_id IS NOT NULL AND EXISTS (SELECT 1 FROM fetch_accounts WHERE flags_to_source = 1)
BEGIN
    UPDATE fetch_ledger SET flags_dirty = 1 WHERE message_key = NEW.message_id AND flags_dirty = 0;
END;

CREATE TRIGGER IF NOT EXISTS fetch_flags_dirty_upd AFTER UPDATE OF flags, folder, message_id ON messages
WHEN (NEW.flags IS NOT OLD.flags OR NEW.folder IS NOT OLD.folder OR NEW.message_id IS NOT OLD.message_id)
    AND EXISTS (SELECT 1 FROM fetch_accounts WHERE flags_to_source = 1)
BEGIN
    UPDATE fetch_ledger SET flags_dirty = 1 WHERE message_key IN (NEW.message_id, OLD.message_id) AND flags_dirty = 0;
END;

CREATE TRIGGER IF NOT EXISTS fetch_flags_dirty_del AFTER DELETE ON messages
WHEN OLD.message_id IS NOT NULL AND EXISTS (SELECT 1 FROM fetch_accounts WHERE flags_to_source = 1)
BEGIN
    UPDATE fetch_ledger SET flags_dirty = 1 WHERE message_key = OLD.message_id AND flags_dirty = 0;
END;
