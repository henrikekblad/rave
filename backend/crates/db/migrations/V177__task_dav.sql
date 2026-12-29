-- Task lists over Rave's CalDAV server (#319): Rave's own lists and shared
-- boards are VTODO collections next to the calendars (docs/calendar.md).

-- The resource name a CalDAV client chose on PUT; NULL -> '<id>.ics'. Kept by
-- every other write of the row (tasks::store::put_task does not name it).
ALTER TABLE tasks ADD COLUMN dav_name TEXT;
CREATE UNIQUE INDEX idx_tasks_dav_name ON tasks(list_id, dav_name) WHERE dav_name IS NOT NULL;

-- The change log for a task list's ctag and sync-collection is the calendars'
-- (calendar_changes, V155) under the negative list id: one log, pruned by
-- calendars::prune_changes with the same "changes pruned" mark, and a list id
-- never meets a calendar id. Kept by triggers, so a change from the web, an
-- agent, a shared board's room or a phone is never missed. Only the object
-- (raw) is served, so only a change of it, of the list or of the name counts.
CREATE TRIGGER tasks_dav_added AFTER INSERT ON tasks
BEGIN
    INSERT INTO calendar_changes (calendar_id, href) VALUES (-NEW.list_id, COALESCE(NEW.dav_name, NEW.id || '.ics'));
END;
CREATE TRIGGER tasks_dav_changed AFTER UPDATE OF raw, list_id, dav_name ON tasks
WHEN OLD.raw IS NOT NEW.raw OR OLD.list_id != NEW.list_id OR OLD.dav_name IS NOT NEW.dav_name
BEGIN
    INSERT INTO calendar_changes (calendar_id, href, removed)
        SELECT -OLD.list_id, COALESCE(OLD.dav_name, OLD.id || '.ics'), 1
        WHERE OLD.list_id != NEW.list_id OR OLD.dav_name IS NOT NEW.dav_name;
    INSERT INTO calendar_changes (calendar_id, href) VALUES (-NEW.list_id, COALESCE(NEW.dav_name, NEW.id || '.ics'));
END;
CREATE TRIGGER tasks_dav_removed AFTER DELETE ON tasks
BEGIN
    INSERT INTO calendar_changes (calendar_id, href, removed) VALUES (-OLD.list_id, COALESCE(OLD.dav_name, OLD.id || '.ics'), 1);
END;
