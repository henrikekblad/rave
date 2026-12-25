-- Previews that show a link are rebuilt (links are now left out of previews);
-- the snippet backfill fills rows with an empty snippet from the cached body.
UPDATE messages SET snippet = ''
WHERE body_cached = 1 AND (snippet LIKE '%http://%' OR snippet LIKE '%https://%' OR snippet LIKE '%www.%');
