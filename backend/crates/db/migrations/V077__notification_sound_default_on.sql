-- The sound switch did nothing until now (browsers always played a sound), but it
-- defaulted to off. Now that it works, keep notifications audible for everyone who
-- never chose: turn it on. People can switch it off again in Settings.
UPDATE notification_preferences SET sound = 1;
