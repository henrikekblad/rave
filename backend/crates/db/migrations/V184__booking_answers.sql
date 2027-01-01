-- What a booker gives besides their name, address and message (#330,
-- `crate::booking::questions`): the answers to the page's own questions, the
-- guests they invite too, and when they accepted the page's policy. The
-- questions, the guest limit and the policy are in the page's rules (JSON).
-- The answers and guests are emptied when the booking is cancelled or
-- declined, or a week after an unconfirmed one ran out, and go with the page.
--
-- JSON array of {"question", "answer", "service"?}: the question's label as
-- it was, so a later change of the page's questions leaves it readable.
ALTER TABLE bookings ADD COLUMN answers TEXT NOT NULL DEFAULT '[]';
-- JSON array of addresses (lower case), invited with the booker once the
-- booking counts.
ALTER TABLE bookings ADD COLUMN guests TEXT NOT NULL DEFAULT '[]';
-- The policy accepted (its link text and address then) and when.
ALTER TABLE bookings ADD COLUMN consent_at INTEGER;
ALTER TABLE bookings ADD COLUMN consent_text TEXT;
ALTER TABLE bookings ADD COLUMN consent_url TEXT;
