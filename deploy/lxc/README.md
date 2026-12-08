# Rave without Docker: Debian 13 and Proxmox LXC

The same setup as the [Docker stack](../stack/README.md) (Rave, a Dovecot mail store and
Apache Tika for attachment search), installed from Debian 13 packages and Rave's release
tarball, with systemd services instead of containers. For a Proxmox VE host there is a
script that makes the container and runs the installer in it:
[docs/proxmox.md](../../docs/proxmox.md).

| File | |
|---|---|
| `install.sh` | Runs as root inside a fresh Debian 13 (trixie) container or VM and installs everything. Safe to run again. |
| `rave-admin` | Users, administrators, export, backup, update and rollback; installed as `/usr/local/sbin/rave-admin`. The counterpart of the stack's `rave-stack`. |
| `proxmox-rave.sh` | Runs on a Proxmox VE 8/9 host: creates the LXC container and runs `install.sh` in it. |
| `PORTING.md` | Notes for porting it to community-scripts.org's framework. |

## Install

On a Debian 13 machine, as root:

```bash
curl -fsSLO https://raw.githubusercontent.com/henrikekblad/rave/main/deploy/lxc/install.sh
RAVE_DOMAIN=mail.example.com bash install.sh
```

In a terminal it asks for what you did not set; without one it takes everything from the
environment (the list is at the top of `install.sh`):

| Variable | Default | |
|---|---|---|
| `RAVE_DOMAIN` | (asked) | The host name in the browser. Passkeys and the OAuth redirect addresses are made from it. |
| `RAVE_HTTPS` | `proxy` | `proxy`: your reverse proxy elsewhere forwards to port 3001. `caddy`: Debian's Caddy here, with a Let's Encrypt certificate (DNS pointing here, ports 80 and 443 open). `none`: plain http on the LAN, for a test only. |
| `RAVE_VERSION` | latest release | e.g. `0.6.0`. |
| `RAVE_OCR`, `RAVE_OCR_LANGS` | `0`, `swe+eng` | Read scanned PDFs and photos with Tesseract (Debian's `tesseract-ocr-<code>` packages). |
| `RAVE_IMAPS` | `0` | IMAPS on port 993 for Thunderbird, Apple Mail or a phone. `RAVE_IMAPS_CERT`/`RAVE_IMAPS_KEY` give the certificate; otherwise a self-signed one is made. |
| `RAVE_ADMIN_USER`, `RAVE_ADMIN_PASSWORD` | none | A first user who is an administrator. Without a password a random one is printed once. |
| `RAVE_ADMIN_REQUIRE_2FA` | `true` | Administrators need two-step verification before Administration opens. |
| `RAVE_TIKA` | `1` | `0` leaves Tika out (attachment names are indexed, not their text). |
| `RAVE_PORT`, `RAVE_TRUSTED_PROXIES` | `3001`, private ranges | Rave's port, and whose `X-Forwarded-For` it believes. Set it to your proxy's address (`10.0.0.5/32`): anything listed may claim any client address, so with all private ranges a LAN machine that reaches Rave directly can escape the per-source sign-in limits. |

The answers are kept in `/etc/rave/install.conf`; running `install.sh` again (with changed
variables, or none) applies them and keeps users, mail, data, the installed version and your own
settings.

## What it sets up

| Piece | From | Listens on | Runs as |
|---|---|---|---|
| Rave | release tarball, `/opt/rave/<version>`, `/opt/rave/current` | `0.0.0.0:3001` (`127.0.0.1` with Caddy) | `rave` |
| Dovecot 2.4 | Debian (`dovecot-core`, `-imapd`, `-lmtpd`, `-sieve`, `-managesieved`) | IMAP 143, LMTP 24, ManageSieve 4190, doveadm API 8080, all on localhost; IMAPS 993 if asked | mail as `vmail` |
| Apache Tika 3.4.0 | `tika-server-standard` jar from Apache (SHA-512 pinned), Debian's Java 21 | `127.0.0.1:9998` | `tika` |
| Caddy (optional) | Debian | 80, 443 | `caddy` |

Files:

| Path | Holds |
|---|---|
| `/etc/rave/rave.env` | Rave's settings (mode 0600). The block at the top belongs to `install.sh` (the wiring, as `docker-compose.yml` in the stack); your settings go below it and are kept. `systemctl restart rave` after a change. |
| `/etc/rave/install.conf` | The installer's answers. |
| `/srv/vmail/<domain>/<user>/` | Each user's home: `Maildir/` (Maildir++) and Sieve scripts, owned by `vmail`. |
| `/etc/dovecot/auth/passwd` | The users (ARGON2ID hashes) and `doveadm-api.key`, owned by `rave`, mode 0600; Dovecot's auth process reads them as root. |
| `/var/lib/rave` | Rave's data: per-user databases and search indexes, sessions, and the server keys that encrypt stored account logins. |
| `/etc/dovecot/dovecot.conf` | Written by `install.sh` (Debian's original is `dovecot.conf.debian`). |
| `/etc/tika/tika-config.xml` | Tika's limits (and OCR languages). |
| `/var/backups/rave/pre-update-*` | Copies of Rave's databases made before each update (the last three). |

The systemd units (`rave`, `tika`) are sandboxed: `ProtectSystem=strict`, `NoNewPrivileges`,
`PrivateTmp`, an empty capability set, a system-call filter and memory limits (Rave 1.5 GB, Tika
1.5 GB or 2.5 GB with OCR). Rave may write only `/var/lib/rave` and `/etc/dovecot/auth`, and
reads the mail read-only (for Administration → Export) through the `vmail` group. Dovecot
creates a new home with mode 0700, so `rave-admin` and the `rave-mailhomes.path` unit
create each user's home and Maildir beforehand with mode 2750; Dovecot then writes every file
group-readable. If a container cannot set up mount namespaces (an unprivileged LXC without
*nesting*), the installer notices (status 226/NAMESPACE), relaxes the file-system sandbox for
that unit with a drop-in and says so.

## Managing it

| Command | |
|---|---|
| `rave-admin adduser [--admin] anna@example.com` | Adds a user (asks for a password, 10+ characters) and prepares their home. |
| `rave-admin passwd anna@example.com` | Sets a new password. |
| `rave-admin list` | Users with the size of their mail and Rave data, and those deleted in the web. |
| `rave-admin admin anna@example.com on` | Makes a user an administrator (`off` undoes it) and restarts Rave. |
| `rave-admin deluser anna@example.com` | Offers an export, asks for the login to be typed, removes login, home and Rave data. |
| `rave-admin export anna@example.com [file]` | Her home and Rave data as `.tar.gz` (Rave is frozen for the moment its database is copied). |
| `rave-admin restore` / `purge` | Undo, or finish now, a deletion made in the web. |
| `rave-admin backup /backups` | Stops Rave, copies users, mail, Rave data and settings, starts it again. |
| `rave-admin update [version]` | Installs a release (default: the latest), with its `rave-admin` and configuration changes. |
| `rave-admin update --file <package>` | Installs a package built elsewhere (`scripts/package-release.sh`) the same way. |
| `rave-admin migrate` | Applies configuration changes now (`update` does it by itself). |
| `rave-admin rollback` | Back to the version before the last update. |
| `rave-admin status` | Services, versions, health, users, disk use. |
| `rave-admin mailhomes --fix` | Makes existing homes group-readable (after copying mail in by hand). |
| `rave-admin reset-mail <login>` | Rave forgets its copy of the login's mail and the search index (after its mailbox changed, e.g. with `MAIL_PROXY_*`); read again at the next sign-in. |
| `rave-admin mail-proxy` | Applies `MAIL_PROXY_*` from `rave.env`: one login whose mailbox stays on another IMAP server ([configuration.md](../../docs/configuration.md#keeping-one-logins-mail-on-another-server-mail_proxy_)). |

Passwords go through Rave's own user directory helper (`rav-email-server user-directory
passwd-file`, run as `rave`): the same ARGON2ID parameters as `doveadm pw`, and the same lock
as password changes and Administration in the web, so all of them can be used at any time.

## Updating

```bash
rave-admin update          # the latest release
rave-admin update 0.6.1    # a given one
```

It downloads `rave_<version>_linux_<arch>.tar.gz` and `SHA256SUMS` from the GitHub release,
refuses the tarball unless its SHA-256 matches, unpacks it into `/opt/rave/<version>` and
checks that the server runs on this system. Then it stops Rave, copies its SQLite databases
with SQLite's backup API to `/var/backups/rave/pre-update-<time>-<old>-to-<new>/`, points
`/opt/rave/current` at the new version (`/opt/rave/previous` at the old one) and starts it. If
the new version does not answer `/api/health` within 90 seconds, the databases and the old
version are put back and started. The version before the previous one is removed, and of the
database copies the last three are kept.

### A package built elsewhere

```bash
rave-admin update --file /root/rave_0.9.0-mine_linux_amd64.tar.gz
```

For a build of your own (`scripts/package-release.sh --version 0.9.0-mine ...`): the version is
the package's (its files are in `rave-<version>/`), and the rest is as above: it must run here,
the databases are copied first, a version that does not answer is rolled back, `rave-admin
rollback` goes back, and older versions and copies are removed. There is no `SHA256SUMS` to
check it against (its SHA-256 is printed), and it brings no `rave-admin` of its own: copy the
matching `deploy/lxc/rave-admin` to `/usr/local/sbin/rave-admin` first when it changed. A package
for another architecture, with files outside `rave-<version>/`, or older than the running version
(without `--yes`) is refused. Name each build differently: the version that runs is not installed
again.

Before that, it replaces itself with the `rave-admin` of the release being installed (from
`deploy/lxc/` at the release's tag on GitHub, or `RAVE_SOURCE`; it must start with the script's
first line, name this repository and parse with `bash -n`, else the running one carries on) and
runs that one, so an update brings its own steps.

After a successful update it applies the **configuration changes** newer releases need around
Rave, which `install.sh` would otherwise only write on a fresh install or a re-run. Each change
checks for what it adds and is skipped when that is there, adds only that (the rest of a
configuration you edited stays as it is), validates the result (`doveconf -n`, `sievec`) and puts
the old file back if it is refused, reloads the service it changed, and says what it did. Done
changes are recorded in `/etc/rave/config-migrations` and not made again, so something you
removed on purpose stays removed (delete its line to apply it again). `rave-admin migrate` runs
them by hand; a failed one is tried again by the next `migrate` or `update`. So far:

| Change | What it does |
|---|---|
| `dovecot-rave-flags` | Adds the `rave_flags` `sieve_before` block to `/etc/dovecot/dovecot.conf` (after the user's `sieve_script`; the file before is kept as `dovecot.conf.before-rave-flags-<time>`), writes and compiles `/etc/dovecot/sieve/rave-flags.sieve`, reloads Dovecot: fetched mail keeps its read, starred and answered state over LMTP. A `dovecot.conf` that `install.sh` did not write is not changed; the block to add is printed instead. |

A `rave-admin` older than this cannot replace itself. Fetch the new one once, then update:

```bash
curl -fsSL -o /usr/local/sbin/rave-admin https://raw.githubusercontent.com/henrikekblad/rave/main/deploy/lxc/rave-admin
rave-admin update
```

`rave-admin rollback` goes back to the previous version and restores the databases copied
before that update (Rave's migrations only go forward; settings changed since the update are
lost, mail is not: it is in Dovecot). An older version is never installed by `update` unless
you add `--yes`.

Debian's packages (Dovecot, Java, Caddy) update with `apt upgrade` as usual. Tika is pinned in
`install.sh` (`TIKA_VERSION`, `TIKA_SHA512`); a newer `install.sh` brings a newer one.

## Backups

`rave-admin backup /backups` writes `rave-backup-<time>/` with `dovecot-auth.tar.gz`,
`mail.tar.gz`, `rave-data.tar.gz` and `etc-rave.tar.gz`. Keep it as private as the mail: the
Rave data holds the keys that decrypt every user's stored account logins. On Proxmox, a
`vzdump` snapshot of the container (Datacenter → Backup) covers everything too.

Restoring into a fresh install (same domain):

```bash
systemctl stop rave
tar -C /etc/dovecot/auth -xzf dovecot-auth.tar.gz && chown -R rave:rave /etc/dovecot/auth
tar -C /srv/vmail -xzf mail.tar.gz && chown -R vmail:vmail /srv/vmail
tar -C /var/lib/rave -xzf rave-data.tar.gz && chown -R rave:rave /var/lib/rave
systemctl restart dovecot && systemctl start rave
```

## How it differs from the Docker stack

- **No Office previews.** Gotenberg is only published as a Docker image. Rave can still use one
  elsewhere: set `OFFICE_CONVERTER_URL=http://<host>:3000` in `rave.env` (keep that Gotenberg on
  a network of its own, as `compose.office.yml` does).
- **Fixed mail layout.** `/srv/vmail/<domain>/<user>/Maildir` in Maildir++ with mail owned by
  `vmail`. The stack's `MAIL_DATA`, `MAIL_LAYOUT`, `MAIL_UTF8` and friends for an existing Maildir
  are not offered; use the stack for that, or edit `dovecot.conf` by hand (and keep the edit
  over re-runs).
- **Separation by users, not networks.** Dovecot and Tika listen on localhost only instead of
  on an internal Docker network, so other processes on the machine can reach them: give Rave a
  machine (or container) of its own. Tika may not reach anything but localhost
  (`IPAddressDeny=any` in its unit), like the stack's network without a way out.
- **Same data.** The passwd-file, Maildir layout and Rave data are the same as the stack's, so
  `rave-stack export` / `rave-admin export` archives move between the two.

## Testing

Tested on a `debian:trixie` container with systemd as PID 1 and a release tarball made with
`scripts/package-release.sh`: install with each HTTPS mode, OCR and IMAPS; sign-in over the API;
a filter saved over ManageSieve; mail delivered over LMTP, filed by Sieve and listed by Rave;
Tika text and OCR (Swedish) extraction; web password change; a user added in the web getting
a group-readable home; export in the web and with `rave-admin`; backup; `deluser`; update,
a refused tarball with a wrong checksum, rollback with the databases restored; and re-running
`install.sh`. `./test.sh` (offline, no root) checks the configuration changes against a scratch
directory: added once, nothing else in an edited `dovecot.conf` changed, the old file back when
Dovecot refuses it, and `update` replacing `rave-admin` with the release's and running it; and
that `install.sh` and `rave-admin` write the same block and script. `proxmox-rave.sh` has a dry run: `DRY_RUN=1 bash proxmox-rave.sh` prints the
`pveam`/`pct` commands without a Proxmox host.
