#!/usr/bin/env bash
# Nextcloud AIO, once the mastercontainer is up (run.sh: setup.sh SETUP SNAPSHOT_DIR):
#
# 1. The AIO interface, as an admin does it by hand (aio-interface.mjs):
#    passphrase, domain, optional containers at their defaults, start.
# 2. The shared Dovecot joins AIO's network as `dovecot`.
# 3. The bench users userNN with the one test password and their address
#    userNN@<domain> (occ user:add), and one Mail provisioning configuration
#    for all of them (occ mail:provisioning:create, the documented admin way
#    to give every user a mail account): IMAP login = the address, password =
#    the user's own Nextcloud password, dovecot:143 without TLS. Each
#    account is created when its user first opens Mail, as in production.
# 4. Checks that every running nextcloud-aio-* container uses an image
#    pinned in pins.txt, and writes the versions of AIO, Nextcloud and the
#    apps to versions.txt next to the run's samples (BENCH_RUN_DIR).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
SNAP=$2
DOMAIN=${BENCH_NC_DOMAIN:-nextcloud.bench.test}
PASSWORD=${BENCH_PASSWORD:-bench-password}
say() { echo "nextcloud: $*" >&2; }
occ() { docker exec -u www-data nextcloud-aio-nextcloud php occ "$@"; }

node "$HERE/aio-interface.mjs" "$DOMAIN" "${BENCH_NC_START_TIMEOUT_S:-3600}"

# The proxy's local certificate authority, so that Nextcloud's own requests
# to its domain (Talk's signaling, notify_push, the office suite) are
# trusted: `occ security:certificates:import`, Nextcloud's documented way for
# a certificate of its own.
for _ in $(seq 1 30); do
  docker compose -f "$HERE/proxy.yml" exec -T caddy test -f /data/caddy/pki/authorities/local/root.crt && break
  sleep 1
done
docker compose -f "$HERE/proxy.yml" exec -T caddy cat /data/caddy/pki/authorities/local/root.crt |
  docker exec -i -u www-data nextcloud-aio-nextcloud sh -c 'cat > /tmp/bench-proxy-root.crt'
occ security:certificates:import /tmp/bench-proxy-root.crt >/dev/null
say "proxy's local CA imported"

dovecot=$(docker ps -q --filter label=com.docker.compose.project=rave-bench-dovecot --filter label=com.docker.compose.service=dovecot)
[[ -n $dovecot ]] || { say "the shared Dovecot is not running"; exit 1; }
docker network connect --alias dovecot nextcloud-aio "$dovecot"

mail_domain=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["params"]["domain"])' "$SNAP/snapshot.json")
mapfile -t users < <(python3 -I -c 'import json,sys; [print(u["user"]) for u in json.load(open(sys.argv[1]))["users"]]' "$SNAP/snapshot.json")
nc_version=$(occ status --output=json | python3 -I -c 'import json,sys; print(".".join(json.load(sys.stdin)["versionstring"].split(".")[:3]))')
for u in "${users[@]}"; do
  docker exec -u www-data -e OC_PASS="$PASSWORD" nextcloud-aio-nextcloud \
    php occ user:add --password-from-env --display-name "$u" "$u" >/dev/null
  occ user:setting "$u" settings email "$u@$mail_domain"
  # The first-run wizard (a dialog over every app until it is closed) as
  # closing it leaves it: seen at this server version.
  occ user:setting "$u" firstrunwizard show "$nc_version"
done
say "${#users[@]} users added"
occ mail:provisioning:create --provisioning-domain="$mail_domain" \
  --email-template='%EMAIL%' --imap-user='%EMAIL%' --imap-host=dovecot --imap-port=143 --imap-ssl-mode=none \
  --smtp-user='%EMAIL%' --smtp-host=dovecot --smtp-port=25 --smtp-ssl-mode=none \
  --no-master-password --no-sieve >/dev/null
say "mail provisioning: %EMAIL% at dovecot:143 with each user's own password"

# Every AIO container must run a pinned image.
bad=0
while read -r name image; do
  digest=$(docker image inspect -f '{{join .RepoDigests "\n"}}' "$image" | sed -n 's/.*@//p' | head -1)
  if ! awk -v ref="$image" -v d="$digest" '$1 == ref && $2 == d { f = 1 } END { exit !f }' "$HERE/pins.txt"; then
    say "$name runs $image ($digest), which pins.txt does not pin"
    bad=1
  fi
done < <(docker ps --filter label=com.docker.compose.project=nextcloud-aio --format '{{.Names}} {{.Image}}')
((bad == 0)) || exit 1

if [[ -n ${BENCH_RUN_DIR:-} ]]; then
  {
    echo "product $nc_version (AIO $(docker exec nextcloud-aio-mastercontainer cat /var/www/docker-aio/php/templates/includes/aio-version.twig | tr -d '[:space:]'))"
    echo "aio $(docker exec nextcloud-aio-mastercontainer cat /var/www/docker-aio/php/templates/includes/aio-version.twig | tr -d '[:space:]')"
    echo "nextcloud $(occ status --output=json | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["versionstring"])')"
    occ app:list --enabled --output=json | python3 -I -c 'import json,sys; [print(f"app {k} {v}") for k, v in sorted(json.load(sys.stdin)["enabled"].items())]'
    docker ps --filter label=com.docker.compose.project=nextcloud-aio --format 'container {{.Names}} {{.Image}}' | sort
  } >"$BENCH_RUN_DIR/versions.txt"
fi
