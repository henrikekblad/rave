-- Task boards, phase 1 (crate::tasks::board, docs/tasks.md): any task list can
-- be shown as a Kanban board. Nothing here talks to Matrix yet; the shapes
-- are the ones a shared board will use (docs/design/task-boards.md §4, §6.1),
-- so sharing later adds tables and does not change these.
--
-- V116 is left unused on purpose (taken by another branch).

-- The board layout of a list, as JSON in the shape of the shared board's
-- state event: {"format": 1, "columns": [{"id", "name", "role"}], ...}.
-- Unknown keys are kept. NULL: the default columns (To do, In progress, Done).
ALTER TABLE task_lists ADD COLUMN board TEXT;
-- What the list opens as.
ALTER TABLE task_lists ADD COLUMN view_mode TEXT NOT NULL DEFAULT 'list' CHECK (view_mode IN ('list', 'board'));

-- A card's place on its list's board.
-- column_id: for Rave's own and CalDAV tasks the VTODO's X-RAVE-COLUMN (a
--   column without a STATUS of its own), read from `raw` like the other
--   columns; for Google tasks the column as Rave keeps it (Google holds only
--   needsAction/completed). The STATUS decides when it disagrees.
-- order_key: a fractional index (base 62, at most 50 characters, compared
--   byte-wise); '' sorts after every key, in the list's own order.
-- archived: left off the board (kept in the list, the calendar and search).
ALTER TABLE tasks ADD COLUMN column_id TEXT;
ALTER TABLE tasks ADD COLUMN order_key TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
