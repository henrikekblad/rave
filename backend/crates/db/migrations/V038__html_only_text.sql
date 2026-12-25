-- HTML-only mail was cached with a "text" body made by the MIME parser, which
-- keeps the CSS of <style> blocks in the body (shown as the preview). Drop it
-- for single-part HTML messages so the preview is rebuilt from the HTML.
UPDATE messages
SET body_text = NULL, snippet = ''
WHERE body_cached = 1
  AND body_html IS NOT NULL
  AND raw_headers LIKE '%Content-Type: text/html%'
  AND raw_headers NOT LIKE '%multipart/%';
