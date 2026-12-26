#!/usr/bin/env bash
# Called by run.sh once the product is up, on every fresh start:
#   setup.sh SETUP SNAPSHOT_DIR
# Setup D: the all-in-one image keeps its own user list (ARGON2ID in
# /data/auth/passwd); the test users are added there with `rave-aio adduser`,
# the documented way without a shell (deploy/aio/README.md, "Users without a
# shell"), with the bench's one password. Other setups use the shared
# Dovecot's passwd file (corpus/load-dovecot.sh): nothing to do.
set -euo pipefail
SETUP=$1 SNAP=$2
[[ $SETUP == D ]] || exit 0
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PASSWORD=${BENCH_PASSWORD:-bench-password}
mapfile -t logins < <(python3 -I -c 'import json,sys; [print(u["login"]) for u in json.load(open(sys.argv[1]))["users"]]' "$SNAP/snapshot.json")
cid=$(docker compose -f "$HERE/compose.D.yml" ps -q rave)
for login in "${logins[@]}"; do
  printf '%s\n' "$PASSWORD" | docker exec -i "$cid" rave-aio adduser "$login" >/dev/null 2>&1 ||
    { echo "setup: rave-aio adduser $login failed" >&2; exit 1; }
done
echo "setup: added ${#logins[@]} users to the all-in-one image" >&2
