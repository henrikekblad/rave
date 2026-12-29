-- OAuth clients a signed-in user made in Settings (crate::mcp::oauth, the
-- Home Assistant helper): an MCP client such as Home Assistant's takes a
-- client ID and secret typed in by the user rather than registering itself.
-- The owner's user hash; NULL for clients that registered themselves
-- (RFC 7591). Only the owner may connect with such a client, it is listed
-- and removed in their Settings, and it is never pruned as unused: it may
-- wait a while before the user pastes it into the app.
ALTER TABLE oauth_clients ADD COLUMN owner_hash TEXT;
CREATE INDEX oauth_clients_owner ON oauth_clients (owner_hash);
