-- An absolute end for app tokens of every kind (agent tokens, OAuth
-- connections, app passwords, badge tokens): Settings → Apps & access.
--
-- When the token stops working whatever its use; NULL: never (agent tokens
-- and app passwords still stop after their idle limit). For an OAuth
-- connection, the connection's end: its access tokens never outlive it and
-- a refresh after it is refused.
ALTER TABLE app_tokens ADD COLUMN expires_at INTEGER;

-- When the user was told the token stops working soon (one Web Push, three
-- days before expires_at); cleared when the date changes.
ALTER TABLE app_tokens ADD COLUMN expiry_warned_at INTEGER;

-- The end the user chose on the consent screen, carried to the connection
-- the code makes (NULL: never).
ALTER TABLE oauth_codes ADD COLUMN grant_expires_at INTEGER;

-- The hourly sweep looks for tokens near or long past their end.
CREATE INDEX app_tokens_expires_at ON app_tokens (expires_at) WHERE expires_at IS NOT NULL;
