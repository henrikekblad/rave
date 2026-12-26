-- Other accounts: send read, starred and answered back to the source after
-- each fetch run (fetch/flags.rs, #176). One way only: changes made at the
-- source are not brought here.
-- flags_to_source: 0 (the default, also for existing accounts) or 1.
-- flags_since: when it was turned on; only what changes here from then on
-- is sent (the state of older mail stays as it was at the source).
ALTER TABLE fetch_accounts ADD COLUMN flags_to_source INTEGER NOT NULL DEFAULT 0;
ALTER TABLE fetch_accounts ADD COLUMN flags_since INTEGER;

-- Per ledger row, as bits (1 read, 2 starred, 4 answered):
--   flags_fetched  what the message had at the source when it was fetched
--                  (it arrives here with the same, see deliver.rs)
--   flags_sent     its state here when last sent to the source, or when it
--                  was first looked at after the option was turned on (the
--                  starting point); NULL: not looked at yet
ALTER TABLE fetch_ledger ADD COLUMN flags_fetched INTEGER;
ALTER TABLE fetch_ledger ADD COLUMN flags_sent INTEGER;
