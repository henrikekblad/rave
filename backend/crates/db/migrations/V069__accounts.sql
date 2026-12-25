-- Accounts (Settings → Accounts): a connected account's sender identity, its
-- fetching, its SMTP and its Google calendar connection belong together.

-- Fetched mail goes into this local folder instead of INBOX (NULL: INBOX).
-- With LMTP and filters on, the user's Sieve script decides instead.
ALTER TABLE fetch_accounts ADD COLUMN deliver_folder TEXT;

-- The connected account an identity belongs to (NULL: an address of the
-- user's own mailbox).
ALTER TABLE identities ADD COLUMN account_id INTEGER REFERENCES fetch_accounts(id) ON DELETE SET NULL;
-- Reply-To for mail sent as this identity ('' = none).
ALTER TABLE identities ADD COLUMN reply_to TEXT NOT NULL DEFAULT '';

-- The connected account a Google calendar connection belongs to.
ALTER TABLE google_accounts ADD COLUMN fetch_account_id INTEGER REFERENCES fetch_accounts(id) ON DELETE SET NULL;

-- Identities that send through an account belong to it.
UPDATE identities SET account_id = (
    SELECT s.account_id FROM identity_smtp s
    WHERE s.identity_id = identities.id AND s.mode = 'account' AND s.account_id IS NOT NULL
)
WHERE EXISTS (
    SELECT 1 FROM identity_smtp s
    WHERE s.identity_id = identities.id AND s.mode = 'account' AND s.account_id IS NOT NULL
);

-- So does the identity with the account's own address (its login).
UPDATE identities SET account_id = (
    SELECT f.id FROM fetch_accounts f WHERE lower(f.username) = lower(identities.email) ORDER BY f.id LIMIT 1
)
WHERE account_id IS NULL
  AND EXISTS (SELECT 1 FROM fetch_accounts f WHERE lower(f.username) = lower(identities.email));

-- A Google calendar connection belongs to the account with the same address.
UPDATE google_accounts SET fetch_account_id = (
    SELECT f.id FROM fetch_accounts f WHERE lower(f.username) = lower(google_accounts.email)
    ORDER BY (f.auth = 'google') DESC, f.id LIMIT 1
)
WHERE fetch_account_id IS NULL
  AND EXISTS (SELECT 1 FROM fetch_accounts f WHERE lower(f.username) = lower(google_accounts.email));

CREATE INDEX IF NOT EXISTS idx_identities_account ON identities(account_id);
