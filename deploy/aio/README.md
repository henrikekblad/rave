# Rave all-in-one image

`ghcr.io/henrikekblad/rave-aio` is Rave and its mailbox store (Dovecot 2.4) in one container,
for platforms where an app is one image with a form of settings: [Unraid](../../docs/unraid.md),
[TrueNAS SCALE](../../docs/truenas.md), [Synology DSM](../../docs/synology.md), or a plain `docker run`. It has the same pieces and
configuration as the [Docker stack](../stack/README.md) apart from Tika, which runs beside it.

- **One data folder**, mapped to `/data`.
- **Settings are environment variables**, and nothing else: the platform's form is the only
  place to change them, and a change recreates the container. An empty variable counts as unset
  (Unraid and TrueNAS pass an empty field as `VAR=""`).
- **No default password.** The first administrator is made in the browser with a setup code from
  the container's log ([first-run setup](../../docs/configuration.md#first-run-setup)).
- **Tika is not inside** (Java, several hundred MB). Run the stock `apache/tika` image next to it
  and set `TIKA_URL`. Without it everything works except searching inside attachments; add it
  later and the [attachment backfill](../../docs/attachment-search.md#how-it-works) reads the
  mail you already have by itself.

## Running it

```bash
docker run -d --name rave --restart unless-stopped --stop-timeout 20 \
  -p 3011:3001 -v /srv/rave:/data \
  ghcr.io/henrikekblad/rave-aio:latest
docker logs rave 2>&1 | grep -A4 'first-run setup'    # the setup code
```

Open `http://<host>:3011`, enter the setup code, and create the administrator. With attachment
search:

```bash
docker network create rave
docker run -d --name rave-tika --network rave --restart unless-stopped --memory 1536m apache/tika:3.4.0.0
docker run -d --name rave --network rave --restart unless-stopped --stop-timeout 20 \
  -p 3011:3001 -v /srv/rave:/data -e TIKA_URL=http://rave-tika:9998 \
  ghcr.io/henrikekblad/rave-aio:latest
```

### Office previews

Gotenberg is not inside either (LibreOffice, about 1 GB). Without it Word, Excel, PowerPoint and
OpenDocument attachments download instead of opening in the preview; PDFs and pictures preview
either way. To add it, run the LibreOffice-only Gotenberg on a network of its own with no way out,
which only Rave joins, with the same locked-down settings as the
[Docker stack's](../stack/README.md#office-previews) (no downloads, no macros, nothing a document
links to is fetched):

```bash
docker network create --internal rave-office
docker run -d --name rave-gotenberg --network rave-office --restart unless-stopped \
  --memory 1g --cpus 1 --pids-limit 256 --read-only \
  --tmpfs /tmp:size=512m --tmpfs /home/gotenberg:size=128m \
  --cap-drop ALL --security-opt no-new-privileges:true \
  gotenberg/gotenberg:9.12.0-libreoffice gotenberg --gotenberg-hide-banner=true \
  --api-disable-download-from=true --webhook-disable=true --pdf-disable-routes=true \
  --pdf-disable-stages=true --libreoffice-deny-public-ips=true --libreoffice-deny-private-ips=true \
  '--libreoffice-deny-list=.*' --libreoffice-enable-macros=false --libreoffice-max-memory=700MB \
  --libreoffice-auto-start=false --libreoffice-idle-shutdown-timeout=15m \
  --libreoffice-max-queue-size=8 --libreoffice-restart-after=1 --api-timeout=60s --api-body-limit=30MB
docker network connect rave-office rave
```

and add `-e OFFICE_CONVERTER_URL=http://rave-gotenberg:3000` to Rave's container (on a dashboard:
the variable in its form; then recreate it).

## The data folder

| Path | What | Owner |
|---|---|---|
| `/data/rave` | Rave's `DATA_DIR`: settings, caches, search indexes, `server.sqlite`, and the keys that decrypt connected accounts | root, mode 0700 |
| `/data/mail` | The mailboxes, Maildir++ per user (`mail/<domain>/<name>/Maildir`) | `MAIL_UID:MAIL_GID` |
| `/data/auth` | Dovecot's user list (`passwd`, ARGON2ID hashes) and the doveadm API key | root, mode 0700 |
| `/data/ssl` | The IMAPS certificate, `tls.crt` and `tls.key`, made per install on the first start | root |

Back the whole folder up together, and keep the backup as private as the mail. With the built-in
mail server off only `/data/rave` is made.

## Settings

Rave reads every variable in [docs/configuration.md](../../docs/configuration.md) (OAuth clients,
`FETCH_*`, `WEBAUTHN_*`, ...). The image adds and changes these:

| Variable | Default | |
|---|---|---|
| `RAVE_BUILTIN_IMAP` | `auto` | The built-in Dovecot. `auto`: on unless `IMAP_HOST` is set. `on`: always (`IMAP_HOST` must then be empty). `off`: Rave alone in front of your own IMAP server (`IMAP_HOST` required). A contradiction stops the container at start with a message in the log |
| `TIKA_URL` | none | `http://<tika>:9998` of an `apache/tika` container |
| `OFFICE_CONVERTER_URL` | none | `http://<gotenberg>:3000` of a Gotenberg container, for previews of Word, Excel and PowerPoint attachments ([Office previews](#office-previews)) |
| `MAIL_UID`, `MAIL_GID` | `1000` | Owner of the files in `/data/mail` (Unraid's template uses 99:100, TrueNAS 568:568, Synology 1026:100). A new mail folder is handed to them; an existing one keeps its owner |
| `RAVE_IMAPS_NAME` | `rave` | Host name in the self-signed IMAPS certificate made on the first start |
| `ENVIRONMENT` | `production` | |
| `COOKIE_SECURE` | `auto` | Plain http on the LAN works; https makes the cookies `Secure` |
| `SESSION_PERSIST`, `SESSION_TIMEOUT_HOURS` | `true`, `720` | Signed in across restarts, as in the stack |
| `BACKGROUND_WATCH`, `IMAGE_PROXY_ENABLED`, `FETCH_ACCOUNTS_ENABLED`, `IDENTITY_SMTP_ENABLED` | `true` | As in the stack |
| `TRUSTED_PROXIES` | none | Only a reverse proxy's own address: port 3011 is open to the LAN |
| `DATA_DIR` | `/data/rave` | Fixed |

**Chat (beta):** with `MATRIX_EXTERNAL=on`, users can connect their own Matrix account (matrix.org
or another homeserver) under Settings → Chat; off when unset. The internal homeserver and the
WhatsApp, Signal and other bridges run only in the [Docker stack](../stack/README.md#chat-beta);
see [docs/chat.md](../../docs/chat.md).

With the built-in mail server, the wiring to it is fixed, as in the stack, whatever the
environment says: `IMAP_HOST=127.0.0.1` (port 143, no TLS inside the container), `SIEVE_*`,
`LMTP_*`, the user directory and password helper on `/data/auth/passwd`, the doveadm API,
`LOGIN_CASE=lower`, `ALLOW_CUSTOM_MAIL_SERVERS=false`, and `SERVER_SEARCH=off` unless set. The
storage settings of the stack's `.env` (`MAIL_LAYOUT`, `MAIL_UTF8`, `MAIL_QUOTA`,
`MAIL_FOLDERS_AUTO`, `MAIL_PROXY_*`) work here too, read by the stack's own Dovecot start script.

Without it (`IMAP_HOST` set), set what your server needs as for any Rave install:
`IMAP_PORT`, `TLS_ENABLED`, `SMTP_HOST`, `SMTP_PORT`, and `RAVE_ADMINS` for administrators (there
is no first-run page without a user directory). See
[Rave alone in front of your IMAP server](../../docs/getting-started.md#rave-alone-in-front-of-your-imap-server).

## Ports

| Port | |
|---|---|
| 3001 | The web app, plain http. Put an HTTPS reverse proxy in front for use outside the LAN |
| 993 | IMAPS for other mail apps, only if you publish it. The certificate is self-signed until you put your own `tls.crt` (full chain) and `tls.key` in `/data/ssl` and restart |

Plain IMAP (143), LMTP (24), ManageSieve (4190) and the doveadm API (8080) are for Rave inside
the container. Never publish 143: it accepts passwords in the clear.

## Users without a shell

- The first administrator: the first-run page.
- Everyone else: Settings → Administration → Users (the administrator needs two-step verification
  first, unless `RAVE_ADMIN_REQUIRE_2FA=false`).
- From a console (Unraid's container console, `docker exec -it rave bash`):

  ```bash
  rave-aio users                        # the logins
  rave-aio adduser anna@example.com     # asks for a password (10 characters or more)
  rave-aio passwd anna@example.com      # a new password, e.g. when no administrator can sign in
  ```

  In a script, pipe the password in: `printf '%s\n' "$PW" | docker exec -i rave rave-aio passwd anna@example.com`.

## Processes and health

tini runs `rave-aio`, which prepares `/data`, starts Dovecot (the stack's
[start script](../stack/dovecot/start.sh) and [dovecot.conf](../stack/dovecot/dovecot.conf),
unchanged) and waits for its IMAP port, then starts Rave. Both log to the container's output.
If either ends, `rave-aio` stops the other and the container exits, so the restart policy
(`unless-stopped` in the templates) starts it again. `docker stop` stops Rave, then Dovecot, and
exits with status 0. The healthcheck asks Rave's `/api/health` and, with the built-in mail
server, Dovecot's IMAP port.

## Versions

The tag is Rave's version (`0.11.0`, `0.11`, `latest` for the newest release), and each one
contains the Dovecot that release's stack pins (`deploy/stack/docker-compose.yml`), so the two
move in lockstep. CI builds the image when a release is tagged and again every week for the
newest release, with Debian's security updates and a fresh Dovecot base image, under the same
tags. `docker inspect` shows both versions in the labels `se.sensnology.rave.version` and
`se.sensnology.rave.dovecot-version`.

## Building and testing

From the repository root:

```bash
docker build -f deploy/aio/Dockerfile --build-arg RAVE_IMAGE=ghcr.io/henrikekblad/rave:0.10.2 -t rave-aio .
deploy/aio/test.sh                                     # builds Rave from this checkout first
RAVE_TEST_IMAGE=ghcr.io/henrikekblad/rave:0.10.2 deploy/aio/test.sh
RAVE_AIO_TEST_IMAGE=rave-aio deploy/aio/test.sh        # an AIO image as it is
```

`test.sh` runs the image as Unraid does (one bind-mounted folder, empty fields as `VAR=""`), with a
fake mail provider and a stock `apache/tika`: a fresh start and the first-run setup, users from the
console and the web, fetching and LMTP delivery, IMAPS, a restart and a recreate with `TIKA_URL`
added (the old attachment becomes searchable), a killed Dovecot, `docker stop`, and Rave alone in
front of another IMAP server.
