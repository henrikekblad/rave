-- Meeting polls (#328, `crate::polls`): the organiser proposes times, people
-- answer Yes, If need be or No to each, and the time picked becomes an event
-- in the poll's calendar. The poll lives here, next to the events it
-- becomes; the server database maps its slug to this user (`poll_links`,
-- server V031).
CREATE TABLE IF NOT EXISTS polls (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Random 16 bytes, base64url (22 characters): /p/<slug>.
    slug          TEXT NOT NULL UNIQUE,
    calendar_id   INTEGER NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    description   TEXT NOT NULL DEFAULT '',
    location      TEXT NOT NULL DEFAULT '',
    -- IANA zone the times are shown in to the organiser and in mails.
    time_zone     TEXT NOT NULL,
    -- 'link': anyone with the link answers; 'invited': only the people
    -- invited, each with a personal link (or signed in to this Rave).
    audience      TEXT NOT NULL CHECK (audience IN ('link', 'invited')),
    -- Participants see each other's names and answers (else only counts).
    show_votes    INTEGER NOT NULL DEFAULT 1,
    -- Voting closes at this instant (reminders a day before).
    deadline      INTEGER,
    -- The time is picked by itself (`polls::auto_pick`).
    auto_pick     INTEGER NOT NULL DEFAULT 0,
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed', 'decided')),
    chosen_option INTEGER,
    -- The event the picked time became (in `calendar_id`).
    event_id      TEXT,
    reminded_at   INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS poll_options (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    poll_id  INTEGER NOT NULL REFERENCES polls(id) ON DELETE CASCADE,
    start_at INTEGER NOT NULL,
    end_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS poll_options_poll ON poll_options (poll_id, start_at);

CREATE TABLE IF NOT EXISTS poll_participants (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    poll_id       INTEGER NOT NULL REFERENCES polls(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    -- Where the event's invitation goes: typed by the organiser, confirmed
    -- by a voter with the link, or a user's login. NULL: nowhere.
    email         TEXT,
    -- An address a voter with the link typed, until they confirm it
    -- (the mailed link's token, hashed).
    email_pending TEXT,
    verify_hash   TEXT,
    -- Invited by the organiser (a personal link was mailed).
    invited       INTEGER NOT NULL DEFAULT 0,
    -- Counts for picking the time by itself.
    required      INTEGER NOT NULL DEFAULT 0,
    -- SHA-256 of the personal link's token, or of the browser's edit token.
    token_hash    TEXT,
    -- A user of this server (their data directory and login).
    user_hash     TEXT,
    user_login    TEXT,
    -- A user's Yes times are held as tentative events in their calendar.
    hold          INTEGER NOT NULL DEFAULT 0,
    answered_at   INTEGER,
    reminded_at   INTEGER,
    created_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS poll_participants_poll ON poll_participants (poll_id);
CREATE UNIQUE INDEX IF NOT EXISTS poll_participants_user ON poll_participants (poll_id, user_hash) WHERE user_hash IS NOT NULL;

CREATE TABLE IF NOT EXISTS poll_votes (
    participant_id INTEGER NOT NULL REFERENCES poll_participants(id) ON DELETE CASCADE,
    option_id      INTEGER NOT NULL REFERENCES poll_options(id) ON DELETE CASCADE,
    answer         TEXT NOT NULL CHECK (answer IN ('yes', 'maybe', 'no')),
    PRIMARY KEY (participant_id, option_id)
);
CREATE INDEX IF NOT EXISTS poll_votes_option ON poll_votes (option_id);

CREATE TABLE IF NOT EXISTS poll_comments (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    poll_id        INTEGER NOT NULL REFERENCES polls(id) ON DELETE CASCADE,
    -- NULL: the organiser.
    participant_id INTEGER REFERENCES poll_participants(id) ON DELETE CASCADE,
    body           TEXT NOT NULL,
    created_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS poll_comments_poll ON poll_comments (poll_id, id);
