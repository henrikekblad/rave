-- Data directories of logins on a mail server other than IMAP_HOST
-- (ALLOW_CUSTOM_MAIL_SERVERS). Such a login's directory is bound to the
-- login and that server (users::login_case): someone signing in with the
-- same address against another server gets a directory of their own.
-- Recorded at each sign-in, and by `rav-email-server server-db bind-host`
-- for a directory made before the binding existed (named by the login
-- alone), so its owner keeps it.
CREATE TABLE custom_host_dirs (
    user_hash TEXT PRIMARY KEY,
    login     TEXT NOT NULL,
    -- Lower case.
    imap_host TEXT NOT NULL,
    bound_at  INTEGER
);
