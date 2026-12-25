#!/usr/bin/env bash
# Load the built corpus into the shared Dovecot's mail volume, index it, and
# keep a snapshot of the volume that every product run starts from.
#
#   load-dovecot.sh load BUILD_DIR SNAPSHOT_DIR
#       BUILD_DIR from build.py (mail/, manifest.json). Recreates the volume
#       rave-bench-mail, copies the Maildirs in (uid/gid 1000, mtimes kept),
#       starts bench/dovecot, runs `doveadm force-resync` and `doveadm index`
#       (fts-flatcurve) for every user, subscribes every folder, finds the
#       UIDs of the "open message" targets, stops Dovecot and writes
#         SNAPSHOT_DIR/mail.tar.zst   the volume, Dovecot's indexes included
#         SNAPSHOT_DIR/snapshot.json  logins, counts, target UIDs, hashes
#
#   load-dovecot.sh restore SNAPSHOT_DIR
#       Stops bench/dovecot if it runs, recreates the volume from
#       mail.tar.zst and writes bench/dovecot/passwd. Every product run does
#       this first, so all of them see the same bytes and the same UIDs.
#
# BENCH_PASSWORD (default bench-password) is the one password of all test
# users. Needs docker (compose), python3 and zstd on the host.
set -euo pipefail

BENCH_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
DOVECOT_DIR=$BENCH_DIR/dovecot
VOLUME=rave-bench-mail
PASSWORD=${BENCH_PASSWORD:-bench-password}
IMAGE=$(sed -n 's/^ *image: *//p' "$DOVECOT_DIR/compose.yml" | head -n1)

die() {
  echo "load-dovecot: $*" >&2
  exit 1
}
say() { echo "load-dovecot: $*" >&2; }

compose() { docker compose -f "$DOVECOT_DIR/compose.yml" "$@"; }
# </dev/null: inside `while read` loops exec would eat the loop's input.
doveadm() { compose exec -T dovecot doveadm "$@" </dev/null; }

write_passwd() { # LOGINS... (one per argument)
  local tmp=$DOVECOT_DIR/passwd.tmp
  : >"$tmp"
  for login in "$@"; do
    printf '%s:{PLAIN}%s::::::\n' "$login" "$PASSWORD" >>"$tmp"
  done
  chmod 0644 "$tmp"
  mv "$tmp" "$DOVECOT_DIR/passwd"
}

wait_healthy() {
  local id
  id=$(compose ps -q dovecot)
  for _ in $(seq 1 60); do
    [[ $(docker inspect -f '{{.State.Health.Status}}' "$id") == healthy ]] && return 0
    sleep 1
  done
  compose logs --tail 50 dovecot >&2
  die "Dovecot did not become healthy"
}

fresh_volume() {
  compose down 2>/dev/null || true
  docker volume rm -f "$VOLUME" >/dev/null 2>&1 || true
  docker volume create "$VOLUME" >/dev/null
}

cmd_load() {
  local build=$1 snap=$2
  [[ -f $build/manifest.json && -d $build/mail ]] || die "$build has no manifest.json and mail/ (run build.py)"
  mkdir -p "$snap"
  build=$(cd "$build" && pwd)
  snap=$(cd "$snap" && pwd)
  mapfile -t logins < <(python3 -I -c 'import json,sys; [print(u["login"]) for u in json.load(open(sys.argv[1]))["users"]]' "$build/manifest.json")
  write_passwd "${logins[@]}"

  say "copying $(du -sh "$build/mail" | cut -f1) of Maildirs into volume $VOLUME"
  fresh_volume
  docker run --rm --entrypoint sh -v "$VOLUME:/srv/vmail" -v "$build/mail:/src:ro" "$IMAGE" \
    -c 'cp -a /src/. /srv/vmail/ && chown -R 1000:1000 /srv/vmail'

  compose up -d --quiet-pull 2>/dev/null
  wait_healthy
  local t0=$SECONDS
  say "force-resync for ${#logins[@]} users"
  doveadm force-resync -A '*'
  say "subscribing every folder"
  # One exec per user (not per folder): thousands of `docker exec` calls
  # took longer than the subscribing itself.
  for login in "${logins[@]}"; do
    compose exec -T dovecot sh -c 'doveadm mailbox list -u "$1" | while IFS= read -r box; do doveadm mailbox subscribe -u "$1" "$box"; done' sh "$login" </dev/null
  done
  # fts-flatcurve indexes one user at a time per doveadm process; run
  # BENCH_INDEX_JOBS (default: the CPUs) users at once.
  local jobs=${BENCH_INDEX_JOBS:-$(nproc)}
  say "doveadm index (fts-flatcurve) for every user, $jobs at a time"
  printf '%s\n' "${logins[@]}" | compose exec -T dovecot sh -c "xargs -P $jobs -I{} doveadm index -u {} '*'"
  say "indexed in $((SECONDS - t0)) s"

  # UIDs of the "open message with attachments" targets.
  local targets='[]' tuser tfolder tmid tuid
  while IFS=$'\t' read -r tuser tfolder tmid; do
    tuid=$(doveadm search -u "$tuser@$(domain_of "${logins[0]}")" mailbox "$tfolder" header message-id "$tmid" | awk '{print $2}' | head -n1)
    [[ -n $tuid ]] || die "target $tmid not found in $tuser/$tfolder"
    targets=$(python3 -I -c 'import json,sys; t=json.loads(sys.argv[1]); t.append({"user":sys.argv[2],"folder":sys.argv[3],"message_id":sys.argv[4],"uid":int(sys.argv[5])}); print(json.dumps(t))' \
      "$targets" "$tuser" "$tfolder" "$tmid" "$tuid")
  done < <(python3 -I -c 'import json,sys; [print(t["user"],t["folder"],t["message_id"],sep="\t") for t in json.load(open(sys.argv[1]))["open_targets"]]' "$build/manifest.json")

  # Message counts as Dovecot sees them (what a client must have synced).
  local counts='{}' n
  for login in "${logins[@]}"; do
    n=$(doveadm mailbox status -u "$login" -t messages '*' | awk -F= '{print $2}')
    counts=$(python3 -I -c 'import json,sys; c=json.loads(sys.argv[1]); c[sys.argv[2]]=int(sys.argv[3]); print(json.dumps(c))' "$counts" "$login" "$n")
  done

  compose down 2>/dev/null
  say "writing $snap/mail.tar.zst"
  docker run --rm --entrypoint tar -v "$VOLUME:/srv/vmail:ro" "$IMAGE" \
    --sort=name --numeric-owner -C /srv/vmail -cf - . | zstd -q -T0 -10 -f -o "$snap/mail.tar.zst"

  python3 -I - "$build/manifest.json" "$snap" "$targets" "$counts" "$IMAGE" <<'PY'
import hashlib, json, os, sys
manifest_path, snap, targets, counts, image = sys.argv[1:6]
counts = json.loads(counts)
m = json.load(open(manifest_path))
def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()
out = {
    "schema": "rave-bench-snapshot/1",
    "source": m["source"],
    "manifest_sha256": sha(manifest_path),
    "snapshot_sha256": sha(os.path.join(snap, "mail.tar.zst")),
    "dovecot_image": image,
    "params": m["params"],
    "users": [{"user": u["user"], "login": u["login"], "messages": counts[u["login"]], "folders": u["folders"]}
              for u in m["users"]],
    "open_targets": json.loads(targets),
}
json.dump(out, open(os.path.join(snap, "snapshot.json"), "w"), indent=1)
print(f"snapshot {out['snapshot_sha256']}, manifest {out['manifest_sha256']}")
PY
}

domain_of() { echo "${1#*@}"; }

cmd_restore() {
  local snap=$1
  [[ -f $snap/mail.tar.zst && -f $snap/snapshot.json ]] || die "$snap has no mail.tar.zst and snapshot.json"
  mapfile -t logins < <(python3 -I -c 'import json,sys; [print(u["login"]) for u in json.load(open(sys.argv[1]))["users"]]' "$snap/snapshot.json")
  write_passwd "${logins[@]}"
  fresh_volume
  zstd -q -dc "$snap/mail.tar.zst" | docker run --rm -i --entrypoint tar -v "$VOLUME:/srv/vmail" "$IMAGE" \
    --numeric-owner -C /srv/vmail -xf -
  say "restored $VOLUME from $snap/mail.tar.zst"
}

case ${1:-} in
  load) [[ $# -eq 3 ]] || die "usage: load BUILD_DIR SNAPSHOT_DIR"; cmd_load "$2" "$3" ;;
  restore) [[ $# -eq 2 ]] || die "usage: restore SNAPSHOT_DIR"; cmd_restore "$2" ;;
  *) sed -n '2,23p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
