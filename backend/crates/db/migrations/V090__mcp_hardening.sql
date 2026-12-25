-- AI agents (MCP, see crate::mcp), tightened:
-- - draft_staging.mcp_token_id: the agent token that created the draft, so
--   send_draft sends only drafts an agent made (NULL: made in Rave by the user).
-- - mcp_audit.detail: what a send or an invitation answer went to (recipient
--   addresses, the subject cut short, the outbox id; the organizer and how the
--   answer went). Never a body.
-- - mcp_suspension: one row while agents are suspended because the mail
--   server rejected the kept login; cleared when the user signs in to Rave.
ALTER TABLE draft_staging ADD COLUMN mcp_token_id TEXT;

ALTER TABLE mcp_audit ADD COLUMN detail TEXT;

CREATE TABLE mcp_suspension (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    -- Unix seconds.
    since INTEGER NOT NULL
);
