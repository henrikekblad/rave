-- What an MCP agent working with the user's own account changed on lists
-- that are not shared boards since the user last looked (#313;
-- crate::tasks::seen, docs/tasks.md "Changes since you last looked"). Shared
-- boards keep theirs per card in board_changes (V136).

-- What was noted: one row per task and kind (created | assigned | moved |
-- edited) and one per comment. Opening the task takes its rows away,
-- "Mark all as seen" the list's.
CREATE TABLE task_changes (
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('created', 'assigned', 'moved', 'edited', 'comment')),
    -- The comment's id; '' for the other kinds.
    ref TEXT NOT NULL DEFAULT '',
    -- moved: the column the task was in before its first move since then.
    from_column TEXT,
    -- When the latest such change was made (ms).
    ts INTEGER NOT NULL,
    PRIMARY KEY (task_id, kind, ref)
);

-- How a task was before the agent's first change to it that is not
-- compared yet (the JSON of tasks::hooks::Snap; NULL: the agent made it).
-- Written before the task is, so it cannot refer to it; the trigger takes it
-- away with the task.
CREATE TABLE task_change_before (
    task_id TEXT PRIMARY KEY,
    list_id INTEGER NOT NULL REFERENCES task_lists(id) ON DELETE CASCADE,
    before TEXT,
    -- When the agent last changed it (ms).
    ts INTEGER NOT NULL
);

CREATE TRIGGER task_change_before_gone AFTER DELETE ON tasks
BEGIN
    DELETE FROM task_change_before WHERE task_id = OLD.id;
END;
