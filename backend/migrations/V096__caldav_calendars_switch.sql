-- The Calendars switch of a calendar & contacts account (0: only its address
-- books are used; its calendars are not synced or kept). An account has its
-- calendars, its contacts or both.
ALTER TABLE cal_sources ADD COLUMN calendars INTEGER NOT NULL DEFAULT 1;
