-- AI agents (MCP, see crate::mcp): every tool call an app token made, for
-- Settings → AI agents. No message bodies; kept 30 days (pruned on insert).
-- V088, not V087: V087 is taken by a change made in parallel (refinery
-- allows the gap).
CREATE TABLE mcp_audit (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Unix seconds.
    at           INTEGER NOT NULL,
    token_id     TEXT NOT NULL,
    -- The token's name when the call was made (the token may be revoked since).
    token_name   TEXT NOT NULL,
    tool         TEXT NOT NULL,
    -- JSON: the arguments with strings cut short and bodies replaced by their length.
    args_summary TEXT NOT NULL,
    -- "ok" or "error".
    outcome      TEXT NOT NULL,
    -- Rows, messages or events the tool returned or acted on, when it says.
    result_count INTEGER,
    error        TEXT,
    duration_ms  INTEGER NOT NULL
);

CREATE INDEX mcp_audit_at ON mcp_audit (at);
