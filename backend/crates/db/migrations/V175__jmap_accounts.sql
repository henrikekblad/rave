-- Other accounts on JMAP servers (RFC 8620/8621: Fastmail, Stalwart, Cyrus), #259.
-- protocol: 'imap' (every account so far) or 'jmap'. jmap_url: a 'jmap'
-- account's JMAP session resource (found through /.well-known/jmap when it
-- was added); host and port are that URL's, security 'tls'.
-- auth gains 'token' for a JMAP account signed in with an API token (sent as
-- Bearer); 'password' is a password (Basic).
ALTER TABLE fetch_accounts ADD COLUMN protocol TEXT NOT NULL DEFAULT 'imap';
ALTER TABLE fetch_accounts ADD COLUMN jmap_url TEXT;

-- JMAP names messages with string ids, the fetch code works with IMAP's UIDs
-- per folder. Each mailbox at the source that a JMAP account's fetch opened
-- gets synthetic UIDs, counting up in the order Rave first saw its emails
-- there (those already there when it was first opened by their arrival), so
-- the ledger, deletions passed on and flags sent back work as for IMAP.
-- email_state: the JMAP Email state the mapping is up to date with
-- (Email/changes goes on from it). modseq: raised by every change Rave saw
-- (a message added, or its flags or mailboxes changed), standing in for
-- CONDSTORE's mod-sequences when changes at the source are brought here.
CREATE TABLE IF NOT EXISTS jmap_mailboxes (
    account_id   INTEGER NOT NULL REFERENCES fetch_accounts(id) ON DELETE CASCADE,
    mailbox_id   TEXT    NOT NULL,
    uid_validity INTEGER NOT NULL,
    next_uid     INTEGER NOT NULL,
    email_state  TEXT    NOT NULL,
    modseq       INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (account_id, mailbox_id)
);

-- One row per email in such a mailbox: its synthetic UID there, the modseq
-- of the last change Rave saw to it, and its Message-ID (with <>) once Rave
-- read it: a server's own header search may find nothing (Stalwart indexes
-- no headers by default), and deletions passed on, spam reports and flags
-- look fetched mail up by its Message-ID.
CREATE TABLE IF NOT EXISTS jmap_uids (
    account_id INTEGER NOT NULL,
    mailbox_id TEXT    NOT NULL,
    uid        INTEGER NOT NULL,
    email_id   TEXT    NOT NULL,
    modseq     INTEGER NOT NULL DEFAULT 0,
    message_id TEXT,
    PRIMARY KEY (account_id, mailbox_id, uid),
    FOREIGN KEY (account_id, mailbox_id) REFERENCES jmap_mailboxes(account_id, mailbox_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_jmap_uids_email ON jmap_uids(account_id, mailbox_id, email_id);
CREATE INDEX IF NOT EXISTS idx_jmap_uids_modseq ON jmap_uids(account_id, mailbox_id, modseq);
CREATE INDEX IF NOT EXISTS idx_jmap_uids_message ON jmap_uids(account_id, message_id) WHERE message_id IS NOT NULL;
