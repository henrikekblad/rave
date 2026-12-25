-- Settings → Reading: which quick filter chips are shown above the message
-- list. NULL = the default (all of them), '' = none, otherwise a comma list
-- of unread, flagged and attachments.
ALTER TABLE display_preferences ADD COLUMN quick_filters TEXT;
