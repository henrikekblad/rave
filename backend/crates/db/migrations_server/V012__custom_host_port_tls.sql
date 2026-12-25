-- A custom mail server is the host, port and TLS together (users::login_case):
-- another port on the same host may be another server, run by someone else.
-- Rows from before (NULL port) bound a directory to the host alone; they are
-- no longer used for sign-in (`server-db bind-host` binds such a directory to
-- the whole server again), and are kept to tell which directories were used
-- with another mail server (`server_meta`, below).
ALTER TABLE custom_host_dirs ADD COLUMN imap_port INTEGER;
ALTER TABLE custom_host_dirs ADD COLUMN imap_tls INTEGER;

-- One-time steps at start, by key, with when they ran.
CREATE TABLE server_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Data directories left behind when their login was removed (`server-db
-- forget|purged`, the purge of a user deleted in the web): another spelling's
-- directory that was not removed with the one sign-in used. Never attributed
-- to the login again (a new user with the same login must not get the old
-- one's data or two-step verification): sign-in refuses while one exists
-- (ACCOUNT_NEEDS_ADMIN), until an administrator removes it.
CREATE TABLE orphaned_dirs (
    user_hash  TEXT PRIMARY KEY,
    login      TEXT NOT NULL,
    orphaned_at INTEGER NOT NULL
);
