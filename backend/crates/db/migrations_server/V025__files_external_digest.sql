-- Daily mail about new files to people outside Rave (crate::files::external).
-- Set when they turned it off (guest Settings, or the link in the mail);
-- NULL = on, the default.
ALTER TABLE external_users ADD COLUMN digest_off_at INTEGER;

-- When this inviter's last daily mail went to them: what is "new" is what was
-- added to this inviter's shares since then (and not seen); one per day.
ALTER TABLE external_user_inviters ADD COLUMN digest_sent_at INTEGER;
