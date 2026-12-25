-- Signatures kept for signing PDFs (#265): the picture of a signature or of
-- initials, drawn or typed in the web app, stamped onto a PDF's page there
-- (the browser does the stamping; the server only keeps the pictures for
-- reuse). A visual signature, not a cryptographic one.
--
-- kind: 'signature' or 'initials'.
-- source: 'drawn' (on the pad) or 'typed' (a name in a handwriting font).
-- data: the PNG (transparent background), at most 512 KB; width and height
--   its size in pixels, read from the PNG when it was stored.
-- created_at: Unix seconds.
CREATE TABLE IF NOT EXISTS pdf_signatures (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT    NOT NULL CHECK (kind IN ('signature', 'initials')),
    source     TEXT    NOT NULL CHECK (source IN ('drawn', 'typed')),
    data       BLOB    NOT NULL,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
