-- Split inbox (inbox tabs, #50): every message gets one category, worked
-- out from a few header fields and the user's own data (`crate::inbox_tabs`).
--
-- category: 0 Primary, 1 Promotions, 2 Social, 3 Updates, 4 Forums (Gmail's
-- five). Mail not classified yet is Primary (the default), so no mail is ever
-- hidden. Which categories have a tab of their own is a setting; a category
-- without a tab is shown under Primary, so a change of tabs changes no row.
ALTER TABLE messages ADD COLUMN category INTEGER NOT NULL DEFAULT 0;

-- The header facts the category came from (`inbox_tabs::signals` bits: list
-- headers, Precedence, Auto-Submitted, bulk-mail service markers, Gmail's
-- category). NULL: the headers were not read yet (cached before V162; the
-- sync worker fills them in while the split inbox is on). A sender rule or a
-- new contact is applied again from these, without asking the server.
ALTER TABLE messages ADD COLUMN mail_signals INTEGER;

-- 1: the user put this message in its tab themselves ("Only this message"),
-- so sender rules, the backfill and reclassifying leave its category alone.
-- Apart from mail_signals, so a message chosen before its headers were read
-- still has them read, and an Undo never touches the facts.
ALTER TABLE messages ADD COLUMN category_manual INTEGER NOT NULL DEFAULT 0;

-- The List-Id of list mail (the id inside the angle brackets), for per-list
-- rules and a list: search later. NULL for other mail.
ALTER TABLE messages ADD COLUMN list_id TEXT;

-- One tab of a folder, newest first: `category = ? AND folder = ?` is one
-- ordered range. Primary is `category IN (the categories without a tab)`: its
-- page walks the folder's list order (idx_messages_folder_date_thread, V043)
-- and skips the other rows, its count reads one range of this index per
-- category. category leads, not folder: an index starting with folder would
-- compete with the older ones for every folder query (a planner without
-- statistics took it over the partial indexes of V074 and V085), while this one
-- is only usable with a category term.
CREATE INDEX IF NOT EXISTS idx_messages_category_folder_date
    ON messages(category, folder, date_epoch DESC, uid DESC, COALESCE(thread_id, CAST(uid AS TEXT)));

-- Unread messages per tab come from V074's partial index of unread messages
-- (idx_messages_folder_unread_date), as the per-account counts do (V085).

-- Inbox messages whose headers were not read yet: what the backfill has left
-- to do there, and the "sorting" count the tabs show. Only the inbox: every
-- message cached before V162 is NULL, and outside the folders with tabs (the
-- inbox and the folders accounts deliver into) none is ever read, so an index
-- of all of them would keep most of the mailbox (Sent, Archive, All Mail) in
-- it for good. A partial index cannot name the delivery folders (they are
-- rows of fetch_accounts); those are few and small, and their own folder
-- indexes serve them. Queries use the literal folder = 'INBOX' to match.
CREATE INDEX IF NOT EXISTS idx_messages_folder_unclassified
    ON messages(folder, uid) WHERE mail_signals IS NULL AND folder = 'INBOX';

-- "Move to tab" teaches the sender: their later mail goes to that tab.
-- sender: a lower-case address. by_agent: set by an AI agent (none yet).
CREATE TABLE IF NOT EXISTS sender_tabs (
    sender     TEXT PRIMARY KEY,
    category   INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    by_agent   INTEGER NOT NULL DEFAULT 0
);
