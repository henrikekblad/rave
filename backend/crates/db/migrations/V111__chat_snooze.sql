-- Chats muted for a while (a room's menu → Mute for 1 hour, 8 hours, until
-- tomorrow 08:00, a week). The room is muted in Matrix (push rules, so other
-- clients see it too) and set back to `previous` when `until_ms` (Unix ms)
-- passes: matrix/mute.rs, also after a restart. `account`: main or external;
-- `previous`: all, mentions or default (no rule of the user's own for the room).
CREATE TABLE IF NOT EXISTS chat_snooze (
    account TEXT NOT NULL,
    room_id TEXT NOT NULL,
    until_ms INTEGER NOT NULL,
    previous TEXT NOT NULL,
    PRIMARY KEY (account, room_id)
) WITHOUT ROWID;
