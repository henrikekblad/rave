#!/usr/bin/env bash
# Nextcloud AIO, after each fresh start (run.sh: teardown.sh SETUP SNAPSHOT_DIR):
# the mastercontainer creates its containers, network and volumes itself, so
# `compose down -v` does not remove them. Remove every nextcloud-aio-*
# container (the mastercontainer last), the nextcloud-aio network and the
# nextcloud_aio_* volumes, and the reverse proxy, so the next run starts with
# no Nextcloud data, as a new install. The images stay (they are pinned).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mapfile -t ids < <(docker ps -aq --filter "name=^nextcloud-aio-" --filter "label=com.docker.compose.project=nextcloud-aio")
if ((${#ids[@]})); then
  # The children first: the mastercontainer would otherwise restart them.
  docker stop -t 60 "${ids[@]}" >/dev/null 2>&1 || true
  docker rm -f "${ids[@]}" >/dev/null 2>&1 || true
fi
docker network rm nextcloud-aio >/dev/null 2>&1 || true
mapfile -t vols < <(docker volume ls -q | grep -E '^nextcloud_aio_' || true)
((${#vols[@]} == 0)) || docker volume rm -f "${vols[@]}" >/dev/null
docker compose -f "$HERE/proxy.yml" down -v >/dev/null 2>&1 || true
