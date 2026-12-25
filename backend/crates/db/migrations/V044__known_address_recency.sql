-- When mail was last sent to / received from each known address, so recipient
-- suggestions can put the people you write to first.
ALTER TABLE known_addresses ADD COLUMN last_sent INTEGER NOT NULL DEFAULT 0;
ALTER TABLE known_addresses ADD COLUMN last_received INTEGER NOT NULL DEFAULT 0;

-- Received: newest mail from each sender, junk and trash left out.
UPDATE known_addresses SET last_received = r.t
FROM (
    SELECT lower(from_address) AS a, MAX(date_epoch) AS t
    FROM messages
    WHERE lower(folder) NOT IN ('trash', 'junk', 'spam')
      AND folder NOT IN (SELECT name FROM folders WHERE flags LIKE '%\Junk%' OR flags LIKE '%\Trash%')
    GROUP BY lower(from_address)
) AS r
WHERE lower(known_addresses.email) = r.a;

-- Sent: newest mail to each recipient (To and Cc) in the sent folder(s).
UPDATE known_addresses SET last_sent = s.t
FROM (
    SELECT a, MAX(t) AS t FROM (
        SELECT lower(json_extract(j.value, '$.address')) AS a, m.date_epoch AS t
        FROM messages m, json_each(CASE WHEN json_valid(m.to_addresses) THEN m.to_addresses ELSE '[]' END) j
        WHERE m.folder IN (SELECT name FROM folders WHERE flags LIKE '%\Sent%')
           OR lower(m.folder) IN ('sent', 'sent items', 'sent messages', 'sent mail', 'inbox.sent', 'inbox/sent', 'skickat', 'skickade objekt')
        UNION ALL
        SELECT lower(json_extract(j.value, '$.address')), m.date_epoch
        FROM messages m, json_each(CASE WHEN json_valid(m.cc_addresses) THEN m.cc_addresses ELSE '[]' END) j
        WHERE m.folder IN (SELECT name FROM folders WHERE flags LIKE '%\Sent%')
           OR lower(m.folder) IN ('sent', 'sent items', 'sent messages', 'sent mail', 'inbox.sent', 'inbox/sent', 'skickat', 'skickade objekt')
    )
    WHERE a IS NOT NULL
    GROUP BY a
) AS s
WHERE lower(known_addresses.email) = s.a;

CREATE INDEX IF NOT EXISTS idx_known_addresses_recency ON known_addresses(last_sent DESC, last_received DESC);
