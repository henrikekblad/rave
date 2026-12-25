-- S/MIME (#258). Two tables, so the later steps (encrypting to others,
-- signing) need no migration of their own.

-- Other people's certificates, collected from the signed mail the user opens
-- (`crate::smime`): S/MIME has no key lookup like PGP's WKD, the certificate
-- travels in the signature, so it is kept to encrypt to its owner later. One
-- row per address in the certificate (lower case); a renewed certificate is a
-- row of its own, and the newest unexpired one per address is the one to use.
--
-- fingerprint: SHA-256 of the DER, as the details show it (`AB:CD:…`).
-- capabilities: the signature's SMIMECapabilities attribute (DER), the
--   ciphers the sender's program says it reads, newest seen; NULL without one.
-- trust: 0 the certificate led to a trusted root when it was seen (only those
--   are written today); 1 the user trusts it themselves (a later "Trust this
--   certificate" for one from an unknown authority).
-- first_seen / last_seen: Unix seconds, the first and the latest message
--   opened that was signed with it.
CREATE TABLE IF NOT EXISTS smime_certs (
    fingerprint  TEXT    NOT NULL,
    email        TEXT    NOT NULL,
    cert_der     BLOB    NOT NULL,
    subject      TEXT    NOT NULL,
    issuer       TEXT    NOT NULL,
    serial       TEXT    NOT NULL DEFAULT '',
    not_before   INTEGER NOT NULL,
    not_after    INTEGER NOT NULL,
    capabilities BLOB,
    trust        INTEGER NOT NULL DEFAULT 0,
    first_seen   INTEGER NOT NULL DEFAULT (unixepoch()),
    last_seen    INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (fingerprint, email)
);

CREATE INDEX IF NOT EXISTS smime_certs_email_idx ON smime_certs(email, not_after);

-- The user's own certificates with their private keys (imported from a
-- PKCS#12 file in the browser). The private key never reaches the server in
-- clear: private_key_enc is the browser's sealed PKCS#8 (a JSON envelope,
-- PBKDF2-SHA-256 and AES-256-GCM under the user's passphrase), opaque here, as
-- pgp_keys.private_key_enc is.
--
-- id: a UUID made by the browser. identity_id: the sending identity it
--   signs for (later); NULL: any whose address is in the certificate.
-- emails: the certificate's addresses (JSON array, lower case).
-- chain_der: the issuing CAs from the file (the DER certificates one after
--   another), sent along when signing; NULL without them.
CREATE TABLE IF NOT EXISTS smime_identities (
    id              TEXT    PRIMARY KEY,
    identity_id     INTEGER REFERENCES identities(id) ON DELETE SET NULL,
    fingerprint     TEXT    NOT NULL UNIQUE,
    emails          TEXT    NOT NULL,
    cert_der        BLOB    NOT NULL,
    chain_der       BLOB,
    subject         TEXT    NOT NULL,
    issuer          TEXT    NOT NULL,
    serial          TEXT    NOT NULL DEFAULT '',
    not_before      INTEGER NOT NULL,
    not_after       INTEGER NOT NULL,
    private_key_enc TEXT    NOT NULL,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch())
);
