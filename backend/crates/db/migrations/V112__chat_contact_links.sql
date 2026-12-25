-- People in chats the user linked to one of their contacts (a chat row's or
-- a sender's menu → Link to contact…): `user_id` is the person's Matrix ID
-- (a bridge ghost, or anyone on Matrix), `contact_id` the contact whose name
-- Rave shows for them everywhere in chat. The user's own statement, so it
-- wins over the name the network gives (matrix/names.rs). Kept in Rave, not
-- written to the contact: Google and CardDAV contacts have no field Rave
-- writes for it, and a ghost's ID means nothing outside this server.
CREATE TABLE IF NOT EXISTS chat_contact_links (
    user_id TEXT PRIMARY KEY,
    contact_id TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS chat_contact_links_contact ON chat_contact_links (contact_id);
