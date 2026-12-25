-- Sending through another server per identity (Settings → Identities → Send
-- through). No row: Rave's configured SMTP server, as before.
CREATE TABLE IF NOT EXISTS identity_smtp (
    identity_id  INTEGER PRIMARY KEY REFERENCES identities(id) ON DELETE CASCADE,
    -- 'account' (a connected other account's login) or 'custom'
    mode         TEXT    NOT NULL,
    account_id   INTEGER REFERENCES fetch_accounts(id) ON DELETE SET NULL,
    host         TEXT    NOT NULL,
    port         INTEGER NOT NULL,
    -- 'tls' (implicit, 465) or 'starttls' (587)
    security     TEXT    NOT NULL,
    username     TEXT    NOT NULL DEFAULT '',
    -- Custom servers: AES-256-GCM ciphertext (nonce first) under data_dir/identity_smtp.key.
    password_enc BLOB,
    updated_at   INTEGER NOT NULL
);
