# SnappyMail: settings used in the benchmark

Fairness rule 1 (design §7): defaults plus the product's own documented
recommendations, nothing more.

- **Image**: `djmaze/snappymail` 3.3.3.1, the image SnappyMail's README links
  and builds from its own `.docker/release` (nginx and php-fpm on Alpine;
  the image's labels point at github.com/the-djmaze/snappymail), pinned by
  digest in `compose.yml`.
- **Settings**: the image's defaults: PHP `MEMORY_LIMIT` 128M, upload limit
  25M, SnappyMail's own file cache on (`[cache] enable = On`), contacts off
  (so no database). `SECURE_COOKIES=false` because the bench host serves
  plain http (Rave's `COOKIE_SECURE=false` for the same reason).
- **Mail domain**: `setup.sh` writes `domains/example.com.json` into the data
  volume, the file the admin panel writes for a new domain: SnappyMail's own
  `default.json` with only the IMAP and ManageSieve hosts set to `dovecot`
  (port 143, no TLS). Every other domain setting keeps its default
  (`fast_simple_search` on, `message_list_limit` 10000, ...). The admin
  panel itself is not used.
- Sign-in through the login form with the user's address and the test
  password. On an account's first sign-in SnappyMail asks for the identity's
  name; the client fills in the user name and saves, as a user would.

## What differs from Rave in the measurements

- **No first sync and no own index**: SnappyMail keeps no copy of the mail,
  so `server.first_sync` is not written and searches go to Dovecot (whose
  fts-flatcurve index is in the shared snapshot).
- **Search scope**: the current folder. A plain word searches sender,
  recipients and subject (`fast_simple_search`, the default); with operators
  SnappyMail's own syntax applies (`from:`, `subject:`, `has:attachment`,
  `since:`/`before:`, `text:`), so `after:` is typed as `since:` and
  `filename:` (no equivalent) as `text:`. The note keeps what was typed and
  how many results SnappyMail's list model had. SnappyMail shows no result
  count for a search, only pages: `web.search_count` is "did not finish"
  with that reason. A query that finds nothing is "did not finish" for the
  first result.
- **Scrolling**: the list is paged (20 rows a page, `messages_per_page`), so
  the scroll metrics are "did not finish: paged list". Cold start and folder
  opens end at a full page (20 rows) instead of 25.
- **Open a message**: a click shows the message beside the list; the time
  ends when its body text and the seven attachment names are shown.
- **Users**: every user signs in through the login form; nothing to sync.
