-- One-time invitation links to onboard a user onto SSO. Only the SHA-256 of
-- the token is kept; the raw token exists only in the email link.
CREATE TABLE sso_invitations (
    id                   TEXT PRIMARY KEY,
    token_sha256         TEXT NOT NULL UNIQUE,
    login                TEXT NOT NULL,
    created_by           TEXT NOT NULL,
    created_at           INTEGER NOT NULL,
    expires_at           INTEGER NOT NULL,
    last_sent_at         INTEGER,
    accepted_at          INTEGER,
    accepted_provider_id TEXT,
    accepted_subject     TEXT,
    revoked_at           INTEGER
);

CREATE INDEX sso_invitations_login ON sso_invitations (login);
