-- Document fields for Files (design "documents", part 5; `crate::files::docs`):
-- what Paperless-ngx keeps per document, so Files can replace it and an
-- import from Paperless maps one to one. Per file: the document date (read
-- from its text, or set), a correspondent, a document type, an archive
-- serial number (ASN), custom fields and notes. Per user: the lists of
-- correspondents, document types and custom field definitions, and rules
-- that set them when a file is added.

-- Document types (Invoice, Receipt, ...): one list per user.
CREATE TABLE doc_types (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    -- Lower case of name: unique whatever the case.
    name_key   TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);

-- Correspondents (who a document is from or to): one list per user.
CREATE TABLE doc_correspondents (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    name_key   TEXT NOT NULL UNIQUE,
    -- A contact it stands for (`contacts.id`), when linked; not enforced
    -- (contacts come and go with their sources).
    contact_id TEXT,
    created_at INTEGER NOT NULL
);

-- Custom field definitions.
CREATE TABLE doc_field_defs (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    name_key   TEXT NOT NULL UNIQUE,
    kind       TEXT NOT NULL CHECK (kind IN ('string', 'number', 'monetary', 'date', 'boolean', 'url', 'select')),
    -- `select`: the options, a JSON array of strings.
    options    TEXT NOT NULL DEFAULT '[]',
    -- `monetary`: the currency new values get (ISO 4217, e.g. SEK).
    currency   TEXT NOT NULL DEFAULT '',
    position   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- A file's document fields; no row: none set.
CREATE TABLE file_documents (
    file_id          INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
    -- YYYY-MM-DD (Paperless' "created").
    doc_date         TEXT,
    -- 1: read from the text (not set by hand).
    date_auto        INTEGER NOT NULL DEFAULT 0,
    correspondent_id INTEGER REFERENCES doc_correspondents(id) ON DELETE SET NULL,
    type_id          INTEGER REFERENCES doc_types(id) ON DELETE SET NULL,
    -- Archive serial number: the number on the paper in the binder.
    asn              INTEGER,
    -- When the date was read and the rules ran (once, after the text was read).
    processed_at     INTEGER,
    updated_at       INTEGER NOT NULL
);

CREATE UNIQUE INDEX file_documents_asn ON file_documents (asn) WHERE asn IS NOT NULL;
CREATE INDEX file_documents_correspondent ON file_documents (correspondent_id) WHERE correspondent_id IS NOT NULL;
CREATE INDEX file_documents_type ON file_documents (type_id) WHERE type_id IS NOT NULL;

-- Custom field values: `value` as text (number and monetary as decimals,
-- date YYYY-MM-DD, boolean true/false, select the option), `num` for
-- comparisons (number, monetary), `currency` for monetary.
CREATE TABLE file_field_values (
    file_id  INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    field_id INTEGER NOT NULL REFERENCES doc_field_defs(id) ON DELETE CASCADE,
    value    TEXT NOT NULL,
    num      REAL,
    currency TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (file_id, field_id)
);

CREATE INDEX file_field_values_field ON file_field_values (field_id);

-- Notes on a file (plain text), oldest first.
CREATE TABLE file_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    -- Who wrote it: the user's address, `mcp:<token>`, `import`.
    author     TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX file_notes_file ON file_notes (file_id, created_at);

-- Rules run once on each file added (after its text is read): conditions
-- (JSON array: folder, name, text, regex, sender) and actions (JSON array:
-- type, correspondent, tag, move, field), in `position` order.
CREATE TABLE doc_rules (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    enabled    INTEGER NOT NULL DEFAULT 1,
    position   INTEGER NOT NULL DEFAULT 0,
    -- 1: every condition must hold; 0: any one.
    match_all  INTEGER NOT NULL DEFAULT 1,
    conditions TEXT NOT NULL DEFAULT '[]',
    actions    TEXT NOT NULL DEFAULT '[]',
    -- 1: later rules do not run on a file this one matched.
    stop       INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Files added from now on get their date read and the rules run; files
-- from before keep what they have (nothing is changed behind the user's back).
INSERT OR REPLACE INTO user_meta (key, value) VALUES ('doc_fields_since', CAST(strftime('%s', 'now') AS TEXT));
