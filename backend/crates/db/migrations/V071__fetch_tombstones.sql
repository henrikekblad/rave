-- Other accounts, cleanup at the source: mail fetched here that was then
-- deleted here. Cleanup trashes a message at the source only when its copy
-- here is still present or was deleted on purpose (fetch/cleanup.rs); a copy
-- that is simply gone (a bug, a restored backup, a wiped cache) keeps the
-- source copy.
--
-- Only messages the fetch ledger has are recorded (by Message-ID).
-- origin:
--   'user'   deleted for good in Rave (Delete in Trash, delete forever, a
--            deleted folder): counts as deliberate.
--   'trash'  vanished from the Trash folder here (emptied by another mail
--            program, or expired by the server): counts as deliberate.
--   'server' vanished from another folder, seen by Rave's sync (deleted or
--            moved by another mail program): does NOT count; the preview shows
--            it as "deleted elsewhere".
CREATE TABLE IF NOT EXISTS fetch_tombstones (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    message_key  TEXT    NOT NULL,
    folder       TEXT    NOT NULL,
    from_address TEXT    NOT NULL,
    date_epoch   INTEGER NOT NULL,
    size         INTEGER NOT NULL,
    origin       TEXT    NOT NULL,
    deleted_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_fetch_tombstones_key ON fetch_tombstones(message_key);
