-- Passkeys used as a second factor after the password (instead of, or
-- besides, TOTP). Unlike mfa_passkeys (passwordless sign-in, which needs
-- the PRF extension to unwrap the IMAP password) these hold nothing but the
-- WebAuthn credential, so any authenticator works: password managers
-- without PRF, security keys, platform authenticators.
-- passkey_json is the serialized webauthn-rs SecurityKey (sign count included).
CREATE TABLE IF NOT EXISTS mfa_second_factor_keys (
    credential_id TEXT    PRIMARY KEY,
    passkey_json  TEXT    NOT NULL,
    name          TEXT    NOT NULL DEFAULT '',
    created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    last_used_at  INTEGER
);
