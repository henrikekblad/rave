-- Swiping an opened message: right goes back to the list and left to the next
-- message (V059 had them the other way round). Rows still on the old defaults
-- get the new ones. SQLite cannot change a column default, so new rows get
-- theirs from the INSERT in db/display_preferences.rs.
UPDATE display_preferences
   SET reader_swipe_right = 'back', reader_swipe_left = 'next'
 WHERE reader_swipe_right = 'next' AND reader_swipe_left = 'back';
