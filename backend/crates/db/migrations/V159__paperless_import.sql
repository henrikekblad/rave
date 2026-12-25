-- Files import from Paperless-ngx (crate::files_import::paperless,
-- docs/files.md): a Paperless-ngx server's documents, through its REST API,
-- into a Files folder, as a job of the Files imports (V149).
--
-- files_import_jobs' kind CHECK cannot be changed in place: the jobs and
-- their ledger are copied out, created again and filled with the same ids
-- (the ledger dropped first, so no ON DELETE CASCADE fires), as V117 did for
-- the task lists. The ledger's own schema is unchanged.

CREATE TEMP TABLE keep_files_import_jobs AS SELECT * FROM files_import_jobs;
CREATE TEMP TABLE keep_files_import_items AS SELECT * FROM files_import_items;

DROP TABLE files_import_items;
DROP TABLE files_import_jobs;

-- One import: a Google account's Drive (one job per account address, run
-- again to bring what is new or changed), one uploaded Takeout archive, or
-- a Paperless-ngx server (one job per server address, run again to bring
-- the documents it did not bring; a dry run is a job of its own).
CREATE TABLE files_import_jobs (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    kind              TEXT NOT NULL CHECK (kind IN ('drive', 'takeout', 'paperless')),
    -- drive: 'gdrive:<address, lower case>'; takeout: 'takeout';
    -- paperless: 'paperless:<server address as checked>'.
    source            TEXT NOT NULL,
    -- drive: google_accounts.id when started (no reference: the summary stays
    -- when the account is disconnected) and its address.
    google_account_id INTEGER,
    account_email     TEXT,
    -- takeout: the uploaded file's name and size (the archive itself is
    -- DATA_DIR/<user>/files/import/<id>.zip until the import ends).
    archive_name      TEXT,
    archive_size      INTEGER,
    -- drive: also bring "Shared with me" (into a folder of its own).
    shared            INTEGER NOT NULL DEFAULT 0,
    -- running | stopped | done | error
    state             TEXT NOT NULL,
    -- list (reading what there is) | files (bringing it)
    phase             TEXT NOT NULL DEFAULT 'list',
    -- drive: where the listing stands (Drive's nextPageToken);
    -- paperless: the next page of documents to list.
    page_token        TEXT,
    -- drive: Drive's id of My Drive (its top folder).
    drive_root        TEXT,
    -- Each run (a first one, or a run again) counts up; items listed in it
    -- carry the number.
    run               INTEGER NOT NULL DEFAULT 0,
    -- The Files folder "Google Drive (imported YYYY-MM-DD)" (paperless: the
    -- folder the user chose, or one of that kind) and, for "Shared with me",
    -- the folder of that name in it.
    root_id           INTEGER,
    shared_root_id    INTEGER,
    -- Their names (in the user's language, from the browser that started it).
    root_name         TEXT,
    shared_name       TEXT,
    created_at        INTEGER NOT NULL,
    started_at        INTEGER,
    finished_at       INTEGER,
    updated_at        INTEGER NOT NULL,
    wait_until        INTEGER,
    wait_reason       TEXT,
    last_error        TEXT,
    last_error_code   TEXT,
    -- Items found outside My Drive and left out (Shared with me not chosen).
    shared_left_out   INTEGER NOT NULL DEFAULT 0,
    -- paperless: the server's address (shown; `source` is its key).
    source_url        TEXT,
    -- paperless: the choices, JSON ({"archive_current": true, "per_type": false}).
    options           TEXT NOT NULL DEFAULT '{}',
    -- paperless: the API token, sealed (AES-256-GCM, as fetch_accounts'
    -- password_enc), for Resume and the restart; NULL once the job is done,
    -- when the server refused it, and never kept longer than the job.
    token_enc         BLOB,
    -- paperless: what the dry run found, or what the import created, skipped
    -- and could not bring (JSON, `files_import::paperless::Report`).
    report            TEXT,
    -- 1: a dry run (reads the server, writes nothing into Files).
    dry_run           INTEGER NOT NULL DEFAULT 0
);

INSERT INTO files_import_jobs (id, kind, source, google_account_id, account_email, archive_name, archive_size, shared, state, phase,
    page_token, drive_root, run, root_id, shared_root_id, root_name, shared_name, created_at, started_at, finished_at, updated_at,
    wait_until, wait_reason, last_error, last_error_code, shared_left_out)
SELECT id, kind, source, google_account_id, account_email, archive_name, archive_size, shared, state, phase,
    page_token, drive_root, run, root_id, shared_root_id, root_name, shared_name, created_at, started_at, finished_at, updated_at,
    wait_until, wait_reason, last_error, last_error_code, shared_left_out
FROM keep_files_import_jobs;

CREATE UNIQUE INDEX files_import_jobs_drive ON files_import_jobs (source) WHERE kind = 'drive';
CREATE UNIQUE INDEX files_import_jobs_paperless ON files_import_jobs (source) WHERE kind = 'paperless' AND dry_run = 0;

-- The ledger, as V149 made it: every folder and file of the source, once,
-- and what became of it (paperless: 'doc:<document id>').
CREATE TABLE files_import_items (
    job_id            INTEGER NOT NULL REFERENCES files_import_jobs(id) ON DELETE CASCADE,
    item_id           TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
    name              TEXT NOT NULL,
    parent_item       TEXT,
    mime              TEXT NOT NULL DEFAULT '',
    size              INTEGER,
    md5               TEXT,
    modified          TEXT,
    modified_at       INTEGER,
    shared            INTEGER NOT NULL DEFAULT 0,
    seen_run          INTEGER NOT NULL DEFAULT 0,
    -- pending | done | skipped | failed | left_out
    state             TEXT NOT NULL DEFAULT 'pending',
    reason            TEXT,
    tries             INTEGER NOT NULL DEFAULT 0,
    local_id          INTEGER,
    local_version_id  INTEGER,
    imported_modified TEXT,
    imported_md5      TEXT,
    bytes             INTEGER NOT NULL DEFAULT 0,
    updated_at        INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (job_id, item_id)
);

INSERT INTO files_import_items SELECT * FROM keep_files_import_items;

CREATE INDEX files_import_items_state ON files_import_items (job_id, state, kind);
CREATE INDEX files_import_items_md5 ON files_import_items (item_id, md5) WHERE state = 'done';

DROP TABLE keep_files_import_items;
DROP TABLE keep_files_import_jobs;
