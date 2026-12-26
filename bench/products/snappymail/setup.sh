#!/usr/bin/env bash
# SnappyMail, once it is up (run.sh: setup.sh SETUP SNAPSHOT_DIR): add the
# mail domain the bench users sign in with, pointing at the shared Dovecot.
# This is the file SnappyMail's admin panel writes (Domains -> Add Domain);
# it is SnappyMail's own default.json with only the hosts changed (IMAP and
# ManageSieve on dovecot, plain on the bench network). Every other domain
# setting stays at its default (fast_simple_search on, message_list_limit
# 10000, ...).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
SNAP=$2
DOMAIN=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["params"]["domain"])' "$SNAP/snapshot.json")
compose() { docker compose -f "$HERE/compose.yml" "$@"; }
DIR=/var/lib/snappymail/_data_/_default_/domains
# The entrypoint creates the data directory on the first request.
for _ in $(seq 1 60); do
  compose exec -T snappymail test -f "$DIR/default.json" && break
  sleep 1
done
compose exec -T snappymail cat "$DIR/default.json" | python3 -I -c '
import json, sys
d = json.load(sys.stdin)
d["IMAP"]["host"] = "dovecot"
d["Sieve"]["host"] = "dovecot"
json.dump(d, sys.stdout, indent=4)
' | compose exec -T snappymail sh -c "cat > $DIR/$DOMAIN.json && chown www-data:www-data $DIR/$DOMAIN.json"
echo "snappymail: domain $DOMAIN -> dovecot:143" >&2
