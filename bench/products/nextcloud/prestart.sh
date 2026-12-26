#!/usr/bin/env bash
# Nextcloud AIO, before each fresh start (run.sh: prestart.sh SETUP SNAPSHOT_DIR):
# no AIO containers or volumes from an earlier run (teardown.sh removes them;
# this makes sure), then the reverse proxy (proxy.yml, its own project).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
"$HERE/teardown.sh" "$@"
docker compose -f "$HERE/proxy.yml" up -d --wait >/dev/null 2>&1 || {
  docker compose -f "$HERE/proxy.yml" logs >&2
  echo "nextcloud: the reverse proxy did not start" >&2
  exit 1
}
