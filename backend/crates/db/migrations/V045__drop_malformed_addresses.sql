-- Addresses the IMAP server could not parse (Dovecot fills in MISSING_DOMAIN or
-- SYNTAX_ERROR, encoded words left undecoded, display names without an address)
-- were offered as recipients. New ones are no longer stored.
DELETE FROM known_addresses
WHERE email LIKE '%MISSING_DOMAIN%'
   OR email LIKE '%SYNTAX_ERROR%'
   OR email LIKE '%=?%'
   OR email NOT LIKE '_%@_%._%'
   OR email LIKE '% %'
   OR email LIKE '%"%'
   OR email LIKE '%<%'
   OR email LIKE '%>%';
