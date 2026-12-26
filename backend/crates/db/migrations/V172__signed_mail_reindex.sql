-- Search reads only the signed part of a multipart/signed message: S/MIME
-- since V171, OpenPGP now (`parse_body` in rave-mail). The search index still
-- has the text and the files of parts beside the signed part of messages
-- indexed before (V171 dropped the cached S/MIME bodies but left them
-- indexed). Index those messages again, their attachments too, found by the
-- signature their attachment list names or by their headers.
UPDATE messages
SET indexed = 0, index_failures = 0,
    attachment_state = 0, attachment_attempts = 0, attachment_retry_at = 0, attachments_indexed = 0
WHERE attachments_json LIKE '%pkcs7-signature%'
   OR attachments_json LIKE '%pgp-signature%'
   OR (raw_headers LIKE '%multipart/signed%'
       AND (raw_headers LIKE '%pkcs7-signature%' OR raw_headers LIKE '%pgp-signature%'));

-- OpenPGP signed bodies cached with the parts beside the signed one (the
-- reader fetches PGP/MIME mail again anyway, but the deep indexer would read
-- the cached copy): dropped, as V171 did for S/MIME, so they are fetched again.
UPDATE messages
SET body_cached = 0, body_html = NULL, body_text = NULL, raw_headers = NULL, inline_key = NULL
WHERE body_cached = 1
  AND raw_headers LIKE '%multipart/signed%'
  AND raw_headers LIKE '%pgp-signature%';
