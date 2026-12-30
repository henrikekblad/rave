-- Sign in with Microsoft with a code (the device code flow): the account
-- signed in with a public client (no secret), whose client id and tenant are
-- kept here, since Microsoft renews a refresh token only for the client it was
-- issued to, and at the tenant it signed in at. NULL: the admin's own app
-- (MICROSOFT_CLIENT_ID and its secret), as every OAuth account so far.
ALTER TABLE fetch_accounts ADD COLUMN oauth_client_id TEXT;
ALTER TABLE fetch_accounts ADD COLUMN oauth_tenant TEXT;
