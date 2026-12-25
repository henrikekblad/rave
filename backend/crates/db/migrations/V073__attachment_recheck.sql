-- Reading attachments again after the attachment reader changed (TIKA_OCR
-- switched on, TIKA_GENERATION bumped, other types or limits): `extractor` is
-- the setup (search::tika::Tika::extractor_key) the messages were last read
-- with. When it differs, the messages read before are checked in rowid order
-- (resumable from after_rowid), and those with an attachment that gave no
-- text, or was not sent then, are queued again (attachment_state = 0).
-- Attachments that gave text are not sent again.
CREATE TABLE IF NOT EXISTS attachment_recheck (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    extractor   TEXT NOT NULL,
    after_rowid INTEGER NOT NULL DEFAULT 0,
    -- Messages with attachments checked, and of those queued again.
    checked     INTEGER NOT NULL DEFAULT 0,
    requeued    INTEGER NOT NULL DEFAULT 0,
    finished    INTEGER NOT NULL DEFAULT 0
);
