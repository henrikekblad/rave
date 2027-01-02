-- The interface language a booker booked in, or a meeting poll's participant
-- last answered in, on the public page (one of the interface languages,
-- `rave_core::lang::LANGS`): the mails to them are in it
-- (`rave_calendar_app::mail_text`). NULL (bookings and answers from before,
-- people invited to a poll who never opened it): the owner's own language.
ALTER TABLE bookings ADD COLUMN language TEXT;
ALTER TABLE poll_participants ADD COLUMN language TEXT;
