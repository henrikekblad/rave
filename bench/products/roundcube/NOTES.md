# Roundcube: settings used in the benchmark

Fairness rule 1 (design §7): defaults plus the product's own documented
recommendations, nothing more.

- **Image**: the official `roundcube/roundcubemail`, Apache variant (the
  flavour of its `latest` tag), 1.7.7, pinned by digest in `compose.yml`.
- **Database**: MySQL. The image's README says "The recommended way to run
  Roundcube is connected to a MySQL database"; without one it falls back to
  SQLite. The settings follow its `examples/docker-compose-mysql.yaml`
  (`ROUNDCUBEMAIL_DB_TYPE=mysql`, root password, database `roundcubemail`),
  with MySQL at its current LTS release (9.7.4.1) rather than the example's
  floating `mysql:latest`. Its memory counts in Roundcube's sum.
  <https://github.com/roundcube/roundcubemail-docker#connect-to-a-database>
- **Caching**: Roundcube's defaults (`config/defaults.inc.php`):
  `imap_cache` null, `messages_cache` false, sessions in the database. Its
  docs do not recommend turning caches on, so they stay off: Roundcube asks
  Dovecot for every list, search and message.
- **PHP**: the image's own settings (OPcache on, `memory_limit` 64M from its
  `roundcube-defaults.ini`); nothing changed.
- **Mail server**: `ROUNDCUBEMAIL_DEFAULT_HOST=dovecot`, port 143, no TLS
  (the shared Dovecot on the bench network). No mail is sent; the SMTP
  variable points at the same host only so the settings are complete.
- **Plugins and skin**: the image's defaults (`archive`, `zipdownload`;
  Elastic).
- Sign-in through the login form with the user's address and the test
  password. Roundcube has no "keep me signed in"; its sessions end after
  10 minutes without a request (`session_lifetime`), so the web step signs in
  again, untimed, before its iterations (`renewSession` in `adapter.ts`).

## What differs from Rave in the measurements

- **No first sync and no own index**: Roundcube keeps no copy of the mail, so
  `server.first_sync` is not written and searches go to Dovecot (whose
  fts-flatcurve index is in the shared snapshot).
- **Search scope**: Roundcube's quick search looks in the current folder, in
  the subject and sender (`search_mods` default). The client searches from
  the inbox, as for every product. Its quick search understands Gmail-style
  operators (`from:`, `subject:`, `has:attachment`, `since:`/`before:`), so
  the fixed queries are typed with `after:` as `since:`, and `filename:` (no
  equivalent) as `text:` (the whole message, MIME headers included). The
  sample's note keeps what was typed and the count Roundcube showed. A query
  that finds nothing in that scope is "did not finish" for the first result,
  with that reason.
- **Scrolling**: the list is paged (50 rows a page, `mail_pagesize`), so the
  three scroll metrics are "did not finish: paged list".
- **Open a message**: a click shows the message in the preview pane (an
  iframe); the time ends when its body text and the seven attachment names
  are shown there.
- **Users**: every user signs in through the login form (its own IMAP
  login); there is nothing to sync, so the users suite measures the memory
  of N signed-in sessions.
