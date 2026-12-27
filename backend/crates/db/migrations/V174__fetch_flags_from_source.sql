-- Other accounts: bring read, starred and answered changed at the source
-- here (fetch/flags_in.rs, #176), the other way of V169's flags_to_source.
-- flags_from_source: 0 (the default, also for existing accounts) or 1.
ALTER TABLE fetch_accounts ADD COLUMN flags_from_source INTEGER NOT NULL DEFAULT 0;

-- Per ledger row, as bits (1 read, 2 starred, 4 answered): the state at the
-- source when Rave last saw it or set it there (bringing changes here, and
-- sending them back after the STORE). A change at the source is what
-- differs from it; NULL: what the message had when fetched (flags_fetched).
ALTER TABLE fetch_ledger ADD COLUMN flags_source INTEGER;

-- Where looking for changes at the source stands, per folder there: its
-- UIDVALIDITY and the HIGHESTMODSEQ seen last (CONDSTORE; 0 without it),
-- and when its flags were last scanned (servers without CONDSTORE).
-- Forgotten when the option is turned off or the account's server or
-- login changes; the account's removal takes it along.
CREATE TABLE IF NOT EXISTS fetch_flags_marks (
    account_id     INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    remote_folder  TEXT    NOT NULL,
    uid_validity   INTEGER NOT NULL,
    highest_modseq INTEGER NOT NULL DEFAULT 0,
    scanned_at     INTEGER,
    PRIMARY KEY (account_id, remote_folder)
);
