-- Shared mailboxes for AI agents (phase 2 of board #122; `crate::shared_mailbox::agents`).
-- An agent reaches a shared mailbox only when all of these hold: the
-- mailbox allows agents (an administrator's choice, off by default), the
-- member ticked it on the token (off by default), and the token's user is
-- an active member; it does there what the member's role allows, no more.

-- Set by an administrator: agents of the members may reach the mailbox.
ALTER TABLE shared_mailboxes ADD COLUMN agents_allowed INTEGER NOT NULL DEFAULT 0;

-- The shared mailboxes an agent token (or an app's OAuth connection, which
-- is an app_tokens row too) may reach, ticked by its user. Gone with the
-- token or the mailbox; cleared for a member who is removed.
CREATE TABLE app_token_shared_mailboxes (
    token_id   TEXT NOT NULL REFERENCES app_tokens(id) ON DELETE CASCADE,
    mailbox_id INTEGER NOT NULL REFERENCES shared_mailboxes(id) ON DELETE CASCADE,
    PRIMARY KEY (token_id, mailbox_id)
);
CREATE INDEX app_token_shared_mailboxes_mailbox ON app_token_shared_mailboxes (mailbox_id);
