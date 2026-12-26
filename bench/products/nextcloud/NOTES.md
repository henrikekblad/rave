# Nextcloud: settings used in the benchmark

Fairness rule 1 (design §7): defaults plus the product's own documented
recommendations, nothing more. Nextcloud is a suite, and it is measured as
one: Mail, Talk, Deck and Files, in the install Nextcloud recommends,
**Nextcloud All-in-One (AIO)**.
<https://github.com/nextcloud/all-in-one>

## The install

- **AIO 15.3.2**, mastercontainer `ghcr.io/nextcloud-releases/all-in-one`
  tag `20261218_164617` (`compose.yml`, the README's `compose.yaml` with the
  reverse-proxy settings below). AIO refuses a digest in the
  mastercontainer's image line, so its digest, and those of the containers
  it starts with the same tag, are in `pins.txt`; `run.sh` checks every one
  before a run and `setup.sh` checks that each running `nextcloud-aio-*`
  container uses one of them. With that tag AIO installs **Nextcloud 35.0.4**.
- **Reverse-proxy mode** (`reverse-proxy.md`), because the bench host has no
  public domain for AIO's own certificate: `APACHE_PORT=11000`,
  `APACHE_IP_BINDING=127.0.0.1`, and Caddy in front (`proxy.yml`,
  `Caddyfile`), the proxy that page recommends, with a local certificate
  (`tls internal`) for the domain `nextcloud.bench.test`. The domain check
  needs a public domain, so it is skipped (`SKIP_DOMAIN_VALIDATION=true`,
  as the README describes for such cases). The containers reach the domain
  through the proxy (`AIO_EXTRA_HOSTS=<domain>:host-gateway`), and the
  proxy's local CA is imported into Nextcloud (`occ
  security:certificates:import`) so its own requests to the domain (Talk
  signaling, notify_push, the office suite) are trusted. The browser maps
  the domain to 127.0.0.1 and accepts the local certificate.
  **The proxy is not counted in Nextcloud's memory** (its own compose
  project), as there is no front proxy in Rave's sum either; it is Caddy
  2.11.9.
- **The AIO interface** is driven by `aio-interface.mjs` as an admin does it
  by hand: the generated passphrase, the domain, the optional containers
  left at their defaults, "Download and start containers". AIO 15.3.2's
  defaults: office suite **Euro-Office**, **Imaginary**, **Talk** (with its
  high-performance backend container), **Whiteboard** on; ClamAV,
  Fulltextsearch, Talk recording, Docker socket proxy and HaRP off; no
  community containers; time zone UTC. So the measured set is
  mastercontainer, Apache, Nextcloud (PHP-FPM, with cron for background
  jobs, as AIO sets it: `backgroundjobs_mode` cron), PostgreSQL, Redis,
  notify_push, Talk, Euro-Office, Imaginary and Whiteboard. All of them
  count in Nextcloud's sum, as every container a product needs does.
- **Apps**: `NEXTCLOUD_STARTUP_APPS` is AIO's default list plus `mail`
  (README, "How to change the Nextcloud apps that are installed on the first
  startup"): deck, twofactor_totp, tasks, calendar, contacts, notes, mail.
  Talk (spreed) comes with the Talk container. Versions of every app are
  written to the result (`components`).
- No PHP, database or cache tuning beyond what AIO sets (AIO's defaults,
  e.g. `NEXTCLOUD_MEMORY_LIMIT` 512M per PHP process).

## Users and mail accounts

- `setup.sh` adds `user01` ... `user50` with `occ user:add` (the test
  password) and their address `userNN@example.com`, and one **Mail
  provisioning** configuration (`occ mail:provisioning:create`, the admin's
  documented way to give every user an account): address and IMAP login
  `%EMAIL%`, the user's own Nextcloud password for IMAP, `dovecot:143`
  without TLS, no Sieve. The shared Dovecot joins AIO's `nextcloud-aio`
  network as `dovecot`. Each account is created when its user first opens
  Mail, as in production.
- The first-run wizard (a dialog over every app until it is closed) is set
  to the state closing it leaves (`firstrunwizard show` = the server
  version), so it does not cover the app during the timings.
- Sign-in through the login form with "Remember me" ticked.

## What differs from Rave in the measurements

- **First sync**: Nextcloud Mail keeps its own copy of the headers in the
  database. It syncs the inbox, Sent and Trash in the background, and any
  other folder when it is first opened ("Indexing your messages"). So the
  client opens every folder of `user01`'s mailbox once (largest last) and
  waits until Mail's database holds all its messages; that whole time is
  `server.first_sync`. Mail has no API for its sync state, so the adapter
  reads it from the database (`docker exec` into AIO's PostgreSQL); the
  client must run on the bench host.
- **Search**: the search field above the list ("Search in folder") searches
  the current folder; plain text is sent as sender, recipient or subject
  (`to: from: subject:`, any of them). The fixed queries are typed as they
  are: Mail's search field has no operators for dates, attachments or file
  names (the "advanced search" dialog has some; not used). Mail shows no
  result count: `web.search_count` is "did not finish" with that reason.
  Before each search the client opens Mail again (a reload, untimed):
  clearing the field or switching folders after a search leaves the list
  empty.
- **Scroll**: Mail's list loads more rows as it is scrolled, so the scroll
  metrics apply.
- **Open a message**: a click opens the thread view; the time ends when the
  body text and the seven attachment names are shown.
- **Users**: each user signs in, opens Mail and opens every folder as above.
  Users 2-50 have many folders (up to about 190), so the users suite takes
  much longer than Rave's.
