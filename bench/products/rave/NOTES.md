# Rave: settings used in the benchmark

Fairness rule 1 (design §7): defaults plus the product's own documented
recommendations, nothing more. For Rave that is `deploy/stack` as shipped.

- `compose.yml` is the stack's `rave` service with only these changes:
  - the shared Dovecot (`dovecot:143`, ManageSieve `dovecot:4190`) instead of
    the stack's own one, so every product reads the same mail store;
  - no LMTP, doveadm API, user directory or SSO wiring: the benchmark does not
    fetch other accounts or administer users (`FETCH_ACCOUNTS_ENABLED=false`);
  - `COOKIE_SECURE=false` and an `http://localhost` WebAuthn origin, because
    the bench host serves plain http;
  - setup A: `FILES_ENABLED=false`.
- No memory limits, no tuning of caches, indexers or worker counts.
- The shared Dovecot has fts-flatcurve on; Rave runs with the stack's
  `SERVER_SEARCH=off` and answers searches from its own index.

## Setups B-D

- B: the stack's `--profile chat` as shipped (chat-init, matrix-admin,
  Continuwuity, WhatsApp and Signal bridges, `CHAT_BRIDGES=whatsapp,signal`,
  backfill 1000) with `MATRIX_MODE=internal` for Rave, as `.env.example`
  documents it. The bridges are not signed in to any network (design §12).
- C: `FILES_ENABLED=true` and `compose.convert.yml` as shipped (its memory,
  CPU and process limits included). OCR is Rave's default (on).
- D: `rave-aio:<version>-full` with `RAVE_CHAT=on` and `RAVE_EDITORS=on`
  (`deploy/aio/README.md`); `OFFICE_EDITOR_URL` and `RAVE_ORIGIN` point at
  the bench host over plain http, which the editors need to be served. Users
  are added with `rave-aio adduser`, the documented way without a shell.
