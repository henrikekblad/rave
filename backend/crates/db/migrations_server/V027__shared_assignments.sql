-- Shared mailboxes: who a conversation is assigned to, and who answered it
-- (board #262; `crate::shared_mailbox::assign`). Both are the mailbox's, not
-- one member's: every member sees them, so they live here next to the
-- members and not in a member's own database. A conversation is its thread
-- key (`messages.thread_id`: the root Message-ID of the thread), which every
-- member's copy of the mailbox computes the same from the headers.
-- Who is reading or writing a reply is never stored (in memory only).

-- One assignee per conversation. Gone with the mailbox; an assignee who is
-- removed from the mailbox loses theirs.
CREATE TABLE shared_assignments (
    mailbox_id  INTEGER NOT NULL REFERENCES shared_mailboxes(id) ON DELETE CASCADE,
    thread_id   TEXT NOT NULL,
    -- The member it is assigned to (lower case), and who assigned it.
    assignee    TEXT NOT NULL,
    assigned_by TEXT NOT NULL,
    assigned_at INTEGER NOT NULL,
    PRIMARY KEY (mailbox_id, thread_id)
);
CREATE INDEX shared_assignments_assignee ON shared_assignments (mailbox_id, assignee);

-- A member's reply sent from Rave as the mailbox: the message it answered
-- (`in_reply_to`, its Message-ID) in which conversation, and when. Kept
-- when the member leaves (as the mailbox's activity log keeps their name).
CREATE TABLE shared_answers (
    mailbox_id  INTEGER NOT NULL REFERENCES shared_mailboxes(id) ON DELETE CASCADE,
    thread_id   TEXT NOT NULL,
    in_reply_to TEXT NOT NULL,
    member      TEXT NOT NULL,
    -- The AI agent's token name when an agent sent it for the member.
    agent       TEXT,
    answered_at INTEGER NOT NULL,
    PRIMARY KEY (mailbox_id, in_reply_to, member)
);
CREATE INDEX shared_answers_thread ON shared_answers (mailbox_id, thread_id);
