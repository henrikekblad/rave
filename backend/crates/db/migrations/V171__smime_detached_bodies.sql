-- Detached S/MIME (multipart/signed) shows only its signed part since the
-- reader takes the signed part out (`rave_smime::signed_part`); a body
-- cached before still has the parts beside it. Drop those bodies, as the
-- body cache does when it prunes, so they are fetched and cached again.
UPDATE messages
SET body_cached = 0, body_html = NULL, body_text = NULL, raw_headers = NULL, inline_key = NULL
WHERE body_cached = 1
  AND raw_headers LIKE '%multipart/signed%'
  AND raw_headers LIKE '%pkcs7-signature%';
