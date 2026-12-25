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
