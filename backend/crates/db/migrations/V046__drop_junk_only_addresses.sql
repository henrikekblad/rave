-- Addresses seen only in junk or trash (spam senders) are no longer collected;
-- remove the ones collected before. Kept: anyone written to or heard from
-- elsewhere, and anyone in To/Cc of mail outside junk and trash.
CREATE TEMP TABLE junk_folders AS
SELECT name FROM folders
WHERE flags LIKE '%\Junk%' OR flags LIKE '%\Trash%'
   OR lower(name) IN ('spam', 'junk', 'trash')
   OR lower(name) LIKE '%/spam' OR lower(name) LIKE '%/junk' OR lower(name) LIKE '%/trash';

CREATE TEMP TABLE kept_addresses AS
SELECT DISTINCT lower(json_extract(j.value, '$.address')) AS a
FROM messages m, json_each(CASE WHEN json_valid(m.to_addresses) THEN m.to_addresses ELSE '[]' END) j
WHERE m.folder NOT IN (SELECT name FROM junk_folders)
UNION
SELECT DISTINCT lower(json_extract(j.value, '$.address'))
FROM messages m, json_each(CASE WHEN json_valid(m.cc_addresses) THEN m.cc_addresses ELSE '[]' END) j
WHERE m.folder NOT IN (SELECT name FROM junk_folders)
UNION
SELECT DISTINCT lower(from_address) FROM messages WHERE folder NOT IN (SELECT name FROM junk_folders);

DELETE FROM known_addresses
WHERE last_sent = 0 AND last_received = 0
  AND lower(email) NOT IN (SELECT a FROM kept_addresses WHERE a IS NOT NULL)
  AND lower(email) NOT IN (SELECT lower(email) FROM contacts);

DROP TABLE kept_addresses;
DROP TABLE junk_folders;
