-- The AI agent token that queued a send (`send_draft`, `crate::mcp`): its
-- id, to check again when the message goes whether the agent may still send
-- as a shared mailbox (`shared_mailbox::agents`), and its name for the
-- mailbox's activity log. NULL: queued by the user.
ALTER TABLE outbox ADD COLUMN agent_token_id TEXT;
ALTER TABLE outbox ADD COLUMN agent_token_name TEXT;
