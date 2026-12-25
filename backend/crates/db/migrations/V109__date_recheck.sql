-- Mail whose Date header lies more than a day after its arrival (spam that
-- dates itself weeks ahead) is now listed at its arrival time (INTERNALDATE,
-- db/messages.rs effective_date_epoch). The cache does not keep the arrival
-- time, so rows cached before that and still dated in the future are noted
-- here; the sync worker fetches their headers again and corrects date and
-- date_epoch in place (realtime/sync.rs recheck_dates), keeping the cached
-- body, flags and the rest of the row, and empties the table. One range on
-- the (folder, date_epoch) index per folder, not a scan of the cache.
CREATE TABLE IF NOT EXISTS date_recheck (
    folder TEXT NOT NULL,
    uid INTEGER NOT NULL,
    PRIMARY KEY (folder, uid)
) WITHOUT ROWID;

INSERT OR IGNORE INTO date_recheck (folder, uid)
SELECT folder, uid FROM messages
 WHERE folder IN (SELECT name FROM folders)
   AND date_epoch > CAST(strftime('%s', 'now') AS INTEGER);
