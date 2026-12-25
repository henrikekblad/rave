-- The inbox's sources are classified by the address mail was sent to first
-- (fetch/source.rs): a message one account forwarded to another belongs to
-- the first. Make them unknown again so the sync worker's backfill sorts
-- them anew (2000 per cycle).
UPDATE messages SET fetched_from = NULL WHERE folder = 'INBOX';
