-- Failed sign-in steps per source (an IPv4 address or an IPv6 /64) for this
-- account. A source that fails five times in a row is locked out for 15
-- minutes; other sources are not (anyone can send a wrong password with any
-- code, and that must not lock the account's owner out). The account-wide
-- lock in mfa_lockout counts only wrong second factors after a correct
-- password. Rows of sources quiet for a day are pruned.
CREATE TABLE IF NOT EXISTS mfa_lockout_sources (
    source       TEXT    PRIMARY KEY,
    failed_count INTEGER NOT NULL DEFAULT 0,
    locked_until INTEGER,
    last_failure INTEGER NOT NULL
);
