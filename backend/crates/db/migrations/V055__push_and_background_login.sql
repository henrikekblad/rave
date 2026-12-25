-- Web Push subscriptions of this user (were data_dir/<user>/push.json).
CREATE TABLE IF NOT EXISTS push_subscriptions (
    endpoint   TEXT PRIMARY KEY,
    p256dh     TEXT NOT NULL,
    auth       TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
);

-- The background watch's IMAP login (was data_dir/<user>/background.bin):
-- AES-256-GCM ciphertext (nonce first) under the server key in
-- data_dir/background.key, and the last time a Rav client was connected.
CREATE TABLE IF NOT EXISTS background_login (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    ciphertext BLOB NOT NULL,
    last_seen  INTEGER NOT NULL
);
