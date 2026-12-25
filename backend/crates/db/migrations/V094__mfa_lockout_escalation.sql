-- Locks in a row (account and per source): each lock lasts twice as long as
-- the one before (15 minutes, then 30, 60, ... up to a day), so guessing
-- codes with the right password does not get five more tries every quarter
-- of an hour. Starts over after a successful sign-in, and for a source when
-- it was quiet for a day.
ALTER TABLE mfa_lockout ADD COLUMN lock_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE mfa_lockout_sources ADD COLUMN lock_count INTEGER NOT NULL DEFAULT 0;
