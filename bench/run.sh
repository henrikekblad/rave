#!/usr/bin/env bash
# Rave benchmark: one run set (design §6, §9).
#
#   bench/run.sh --host NAME --snapshot SNAP_DIR [--product rave] [--setup A|B|C|D]
#                [--suite server,web,users] [--users 1,10,50] [--runs 3]
#                [--iterations 10] [--settle 1800] [--idle 600] [--interval 5]
#                [--out DIR] [--max-load 0.2] [--wait-load 0] [--throttle 1]
#                [--pve-ssh root@NODE --pve-node NAME --pve-self-vmid ID]
#                [--max-other-cpu 0.4] [--index-wait full|sync]
#                [--reduced-motion reduce|no-preference] [--web-also-motion VALUE]
#                [--web-suites cold,warm,folder,scroll,search,open]
#                [--compare PREVIOUS.json] [--publishable]
#
# --reduced-motion (default reduce): the browser's prefers-reduced-motion
# in the web suite, recorded in the result's settings. Published figures
# are taken with `reduce`: list animations off, so the times measure the
# work and not the animation (Rave maps it to its animation mode "off").
# --web-also-motion VALUE runs the web suite a second time in the same
# fresh start with that preference (after the first; the large folder has
# then been opened before) and writes it to OUT/motion-VALUE/ with its own
# summary (OUT/motion-VALUE/summary.json): the same server state, so the two
# differ only in the animations.
# --web-suites: which parts of the web suite run (the client's --suites;
# all by default; the cold start always runs), e.g. `folder` to re-measure
# only the folder open; recorded as settings.web_suites.
#
# --index-wait full (default): after the first sync, wait until the
# product's own full-text index covers user01's mailbox (Rave's deep
# indexer: hours for the Enron mailbox) before settling, so searches see all
# of it; server.full_index is that time. `sync` skips it (development only;
# not allowed with --publishable).
#
# Setups (products/<name>/setups.md): products/<name>/compose.yml is setup A;
# compose.<SETUP>.yml is laid over it, or used alone when it has a top-level
# `name:` of its own (Rave's D, the all-in-one image, with its own Dovecot).
# Optional hooks, all called as HOOK SETUP SNAPSHOT_DIR on every fresh
# start: products/<name>/prestart.sh before the product starts, setup.sh
# once it is up, teardown.sh before its compose project is taken down (for
# containers and volumes the product creates itself, as Nextcloud AIO does).
#
# Images: every image in the compose files is pinned as name:tag@sha256:...,
# or, for a product that refuses a digest in its image line (Nextcloud AIO),
# as name:tag with the digest in products/<name>/pins.txt ("name:tag
# sha256:..." per line). pins.txt also lists the images such a product
# starts by itself; they are pulled and checked the same way, and recorded.
#
# --suite users: after the web suite, sign in user02..userN for each N of
# --users (cumulative, through the web UI, browser closed), wait until all
# have synced, settle and sample idle again: server.memory_users.N (1 is the
# server suite's idle figure) and server.memory_peak_users.N.
#
# Each run is a fresh start: the shared Dovecot's volume is restored from the
# corpus snapshot (corpus/load-dovecot.sh), the product starts with no data,
# the client signs in through the web UI and waits for the first sync, the
# browser closes, the server settles (--settle s), is sampled while idle
# (--idle s, every --interval s), then the web suite runs. server/sampler.py
# runs throughout; its phase column says which part a sample belongs to.
# Afterwards report/summarize.py writes OUT/summary.json.
#
# Guards (refuses to start):
#   * other containers running on this Docker host;
#   * load average (1 min) above --max-load (after waiting up to --wait-load s);
#   * an image whose digest is not the one pinned in the compose files or
#     in pins.txt;
#   * with --pve-ssh (the reference VM on a Proxmox node): the node's other
#     guests using more than --max-other-cpu cores (checked over ssh with
#     pvesh; the sampler records it during the run as well).
#
# --publishable marks the result as measured on the reference host. Without
# it (development hosts on a shared machine) the result says
# "publishable": false and must not be published.
set -euo pipefail

BENCH_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

HOST_NAME="" SNAP="" PRODUCT=rave SETUP=A SUITE=server,web RUNS=3 ITER=10
SETTLE=1800 IDLE=600 INTERVAL=5 OUT="" MAX_LOAD=0.2 WAIT_LOAD=0 THROTTLE=1
COMPARE="" PUBLISHABLE=false USERS=1,10,50
PVE_SSH="" PVE_NODE="" PVE_SELF="" MAX_OTHER_CPU=0.4 INDEX_WAIT=full
REDUCED_MOTION=reduce ALSO_MOTION="" WEB_SUITES=cold,warm,folder,scroll,search,open

die() {
  echo "run.sh: $*" >&2
  exit 1
}
say() { echo "run.sh [$(date +%H:%M:%S)] $*" >&2; }

while [[ $# -gt 0 ]]; do
  case $1 in
    --host) HOST_NAME=$2; shift 2 ;;
    --snapshot) SNAP=$2; shift 2 ;;
    --product) PRODUCT=$2; shift 2 ;;
    --setup) SETUP=$2; shift 2 ;;
    --suite) SUITE=$2; shift 2 ;;
    --runs) RUNS=$2; shift 2 ;;
    --iterations) ITER=$2; shift 2 ;;
    --settle) SETTLE=$2; shift 2 ;;
    --idle) IDLE=$2; shift 2 ;;
    --interval) INTERVAL=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --max-load) MAX_LOAD=$2; shift 2 ;;
    --wait-load) WAIT_LOAD=$2; shift 2 ;;
    --throttle) THROTTLE=$2; shift 2 ;;
    --compare) COMPARE=$2; shift 2 ;;
    --publishable) PUBLISHABLE=true; shift ;;
    --users) USERS=$2; shift 2 ;;
    --pve-ssh) PVE_SSH=$2; shift 2 ;;
    --pve-node) PVE_NODE=$2; shift 2 ;;
    --pve-self-vmid) PVE_SELF=$2; shift 2 ;;
    --max-other-cpu) MAX_OTHER_CPU=$2; shift 2 ;;
    --index-wait) INDEX_WAIT=$2; shift 2 ;;
    --reduced-motion) REDUCED_MOTION=$2; shift 2 ;;
    --web-also-motion) ALSO_MOTION=$2; shift 2 ;;
    --web-suites) WEB_SUITES=$2; shift 2 ;;
    -h | --help) sed -n '2,71p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
done

[[ -n $HOST_NAME ]] || die "--host is required (a name for the result, e.g. n150 or dev)"
[[ -f $SNAP/snapshot.json && -f $SNAP/mail.tar.zst ]] || die "--snapshot: no snapshot.json + mail.tar.zst in '$SNAP' (corpus/load-dovecot.sh load)"
SNAP=$(cd "$SNAP" && pwd)
PRODUCT_DIR=$BENCH_DIR/products/$PRODUCT
[[ -f $PRODUCT_DIR/compose.yml ]] || die "no products/$PRODUCT/compose.yml"
# The product's compose files for this setup (see the header).
PRODUCT_FILES=("$PRODUCT_DIR/compose.yml")
if [[ $SETUP != A ]]; then
  SETUP_FILE=$PRODUCT_DIR/compose.$SETUP.yml
  [[ -f $SETUP_FILE ]] || die "no products/$PRODUCT/compose.$SETUP.yml (setup $SETUP)"
  if grep -q '^name:' "$SETUP_FILE"; then PRODUCT_FILES=("$SETUP_FILE"); else PRODUCT_FILES+=("$SETUP_FILE"); fi
fi
[[ $INDEX_WAIT == full || $INDEX_WAIT == sync ]] || die "--index-wait is full or sync"
[[ $INDEX_WAIT == full || $PUBLISHABLE == false ]] || die "--publishable needs --index-wait full"
for v in "$REDUCED_MOTION" ${ALSO_MOTION:+"$ALSO_MOTION"}; do
  [[ $v == reduce || $v == no-preference ]] || die "--reduced-motion / --web-also-motion: reduce or no-preference"
done
[[ -z $ALSO_MOTION || ,$SUITE, == *,web,* ]] || die "--web-also-motion needs the web suite"
if [[ -n $PVE_SSH ]]; then
  [[ -n $PVE_NODE && -n $PVE_SELF ]] || die "--pve-ssh needs --pve-node and --pve-self-vmid"
fi
for tool in docker python3 zstd node; do command -v "$tool" >/dev/null || die "needs $tool"; done
[[ -d $BENCH_DIR/client/node_modules ]] || die "run 'npm ci' in bench/client first (and npx playwright install chromium)"

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
OUT=${OUT:-$BENCH_DIR/out/$STAMP-$PRODUCT-$SETUP-$HOST_NAME}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
PHASE_FILE=$OUT/phase
DOVECOT_COMPOSE=(docker compose -f "$BENCH_DIR/dovecot/compose.yml")
PRODUCT_COMPOSE=(docker compose)
for f in "${PRODUCT_FILES[@]}"; do PRODUCT_COMPOSE+=(-f "$f"); done
PRODUCT_CONFIG=$("${PRODUCT_COMPOSE[@]}" config --format json) || die "compose config failed for setup $SETUP"
PRODUCT_PROJECT=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin)["name"])' <<<"$PRODUCT_CONFIG")
# Does this setup read the shared Dovecot (network rave-bench-mail, or a
# top-level `x-bench: {shared-dovecot: true}` for a product whose containers
# join it some other way, as Nextcloud AIO's)?
SHARED_DOVECOT=$(python3 -I -c 'import json,sys; c=json.load(sys.stdin); print("yes" if (c.get("x-bench") or {}).get("shared-dovecot") or any(n.get("name")=="rave-bench-mail" for n in (c.get("networks") or {}).values()) else "no")' <<<"$PRODUCT_CONFIG")
SAMPLER_PID=""

phase() { echo "$1" >"$PHASE_FILE"; say "phase: $1"; }

teardown_hook() {
  if [[ -x $PRODUCT_DIR/teardown.sh ]]; then "$PRODUCT_DIR/teardown.sh" "$SETUP" "$SNAP" || true; fi
}

cleanup() {
  if [[ -n $SAMPLER_PID ]] && kill "$SAMPLER_PID" 2>/dev/null; then wait "$SAMPLER_PID" 2>/dev/null || true; fi
  teardown_hook
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1 || true
  "${DOVECOT_COMPOSE[@]}" down >/dev/null 2>&1 || true
}
trap cleanup EXIT

# The node's other guests' CPU in cores (Proxmox, --pve-ssh), or "".
other_cpu() {
  [[ -n $PVE_SSH ]] || return 0
  python3 -I "$BENCH_DIR/server/sampler.py" --pve-once --pve-ssh "$PVE_SSH" --pve-node "$PVE_NODE" --pve-self-vmid "$PVE_SELF"
}

# --- Guards --------------------------------------------------------------------

guard_containers() {
  local running
  running=$(docker ps --format '{{.Names}}')
  [[ -z $running ]] || die "other containers are running on this host; stop them first:
$running"
}

load1() { cut -d' ' -f1 /proc/loadavg; }

guard_load() {
  local waited=0
  while python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$(load1)" "$MAX_LOAD"; do
    if ((waited >= WAIT_LOAD)); then
      die "load average $(load1) is above $MAX_LOAD (--max-load; --wait-load to wait for it)"
    fi
    ((waited > 0)) || say "waiting for the load average ($(load1)) to drop to $MAX_LOAD"
    sleep 10
    waited=$((waited + 10))
  done
}

guard_pve() {
  [[ -n $PVE_SSH ]] || return 0
  local waited=0 cpu
  while :; do
    cpu=$(other_cpu) || die "cannot read the Proxmox node's guests over ssh ($PVE_SSH)"
    [[ -n $cpu ]] || die "cannot read the Proxmox node's guests over ssh ($PVE_SSH)"
    python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) <= float(sys.argv[2]) else 1)' "$cpu" "$MAX_OTHER_CPU" && break
    ((waited < WAIT_LOAD)) || die "the node's other guests use $cpu cores (> --max-other-cpu $MAX_OTHER_CPU)"
    sleep 30
    waited=$((waited + 30))
  done
  say "other guests on $PVE_NODE: $cpu cores (<= $MAX_OTHER_CPU)"
}

# products/<name>/pins.txt: "name:tag sha256:..." lines (comments with #).
PINS_FILE=$PRODUCT_DIR/pins.txt
pinned_digest() { # REF -> the digest pins.txt gives it, or nothing
  [[ -f $PINS_FILE ]] || return 0
  awk -v ref="$1" '$1 == ref { print $2; exit }' "$PINS_FILE"
}

# Every image in the compose files must be pinned by digest (in the image
# line, or in pins.txt for a product that refuses one there), and the pulled
# image must carry that digest. The other images in pins.txt (those the
# product starts by itself) are pulled and checked too. Prints "ref digest
# role" lines; ref is name:tag@digest.
check_images() {
  local role ref digest name
  for role in shared product; do
    [[ $role == product || $SHARED_DOVECOT == yes ]] || continue
    while read -r ref; do
      [[ -n $ref ]] || continue
      if [[ $ref == *@sha256:* ]]; then
        name=${ref%@*} digest=${ref##*@}
      else
        name=$ref digest=$(pinned_digest "$ref")
        [[ $role == product && -n $digest ]] || die "$ref ($role, setup $SETUP) is not pinned by digest (image line or pins.txt)"
      fi
      # The tag must be on this host (an image pulled by digest alone is untagged; compose
      # starts the tag), and it must point at the pinned digest.
      docker image inspect "$name" >/dev/null 2>&1 || docker pull -q "$name" >/dev/null || die "cannot pull $name"
      docker image inspect -f '{{join .RepoDigests "\n"}}' "$name" | grep -q "@$digest$" ||
        die "digest mismatch: $name is not $digest (what was pulled differs)"
      echo "$name@$digest $digest $role"
    done < <(if [[ $role == shared ]]; then "${DOVECOT_COMPOSE[@]}" config --images; else
      "${PRODUCT_COMPOSE[@]}" config --images
      [[ ! -f $PINS_FILE ]] || awk '!/^[[:space:]]*(#|$)/ { print $1 }' "$PINS_FILE"
    fi | sort -u)
  done
}

guard_containers
guard_load
guard_pve
say "guards passed (no containers, load $(load1) <= $MAX_LOAD)"
IMAGES=$(check_images)
say "images pinned and verified:"
while read -r line; do echo "  $line" >&2; done <<<"$IMAGES"

# --- Meta ----------------------------------------------------------------------

LOAD_AT_START=$(load1)
python3 -I - "$OUT/meta.json" "$SNAP/snapshot.json" <<PY
import json, os, platform, subprocess, sys, datetime
out, snap_path = sys.argv[1:3]
snap = json.load(open(snap_path))
def sh(*a):
    try:
        return subprocess.run(a, capture_output=True, text=True, timeout=30).stdout.strip()
    except Exception:
        return ""
images = []
for line in """$IMAGES""".splitlines():
    ref, digest, role = line.split()
    size = sh("docker", "image", "inspect", "-f", "{{.Size}}", ref)
    entry = {"name": ref.split("@")[0], "digest": digest, "role": role,
             "size_bytes": int(size) if size.isdigit() else None}
    # Compressed download per architecture, from the registry's manifests.
    dl = {}
    try:
        man = json.loads(sh("docker", "manifest", "inspect", "-v", ref) or "null")
        for m in (man if isinstance(man, list) else [man] if man else []):
            plat = (m.get("Descriptor") or {}).get("platform") or {}
            arch = plat.get("architecture")
            body = m.get("OCIManifest") or m.get("SchemaV2Manifest") or {}
            if arch in ("amd64", "arm64") and body.get("layers"):
                dl[arch] = sum(l.get("size", 0) for l in body["layers"]) + (body.get("config") or {}).get("size", 0)
    except Exception:
        pass
    if dl:
        entry["download_bytes"] = dl
    images.append(entry)
cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "unknown")
mem = int(next(l.split()[1] for l in open("/proc/meminfo") if l.startswith("MemTotal"))) * 1024
root = sh("findmnt", "-no", "SOURCE,FSTYPE", "--target", "/var/lib/docker")
# The product's own image: the one named after the product (rave, rave-aio), else the first.
prod_images = [i for i in images if i["role"] == "product"] or images
product_ref = next((i for i in prod_images if i["name"].rsplit("/", 1)[-1].split(":")[0].startswith("$PRODUCT")), prod_images[0])
version = product_ref["name"].rsplit(":", 1)[1] if ":" in product_ref["name"].rsplit("/", 1)[-1] else "unknown"
import re
rave_version = re.match(r"\d+\.\d+\.\d+", version)
# Other products' rows belong to the Rave release the page shows: the one
# pinned for setup A in products/rave/compose.yml.
try:
    m = re.search(r"henrikekblad/rave:(\d+\.\d+\.\d+)@", open("$BENCH_DIR/products/rave/compose.yml").read())
    rave_pinned = m.group(1) if m else None
except OSError:
    rave_pinned = None
user = next(u for u in snap["users"] if u["user"] == "user01")
meta = {
    "measured_at": datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat(),
    "rave_version": os.environ.get("BENCH_RAVE_VERSION") or (rave_version.group(0) if "$PRODUCT" == "rave" and rave_version else rave_pinned or "unknown"),
    "product": "$PRODUCT",
    "product_version": version,
    "product_project": "$PRODUCT_PROJECT",
    "setup": "$SETUP",
    "shared_dovecot": "$SHARED_DOVECOT" == "yes",
    "publishable": $([[ $PUBLISHABLE == true ]] && echo True || echo False),
    "images": images,
    "host": {"name": "$HOST_NAME", "cpu": cpu, "cpus": os.cpu_count(), "ram_bytes": mem, "storage": root,
             "kernel": platform.release(), "docker": sh("docker", "version", "-f", "{{.Server.Version}}"),
             "virtualization": sh("systemd-detect-virt") or "none", "load1_at_start": float("$LOAD_AT_START")},
    "client_location": "bench host (127.0.0.1)",
    "corpus": {"source": snap["source"]["name"], "source_sha256": snap["source"]["sha256"],
               "manifest_sha256": snap["manifest_sha256"], "snapshot_sha256": snap["snapshot_sha256"],
               "users": snap["params"]["users"], "large": snap["params"]["large"],
               "user_messages": user["messages"]},
    "settings": {"settle_s": $SETTLE, "idle_s": $IDLE, "interval_s": $INTERVAL, "iterations": $ITER,
                 "suites": "$SUITE".split(","), "max_load": $MAX_LOAD, "throttle": $THROTTLE,
                 "users": [int(n) for n in "$USERS".split(",")] if "users" in "$SUITE".split(",") else [1],
                 "index_wait": "$INDEX_WAIT", "reduced_motion": "$REDUCED_MOTION", "web_suites": "$WEB_SUITES".split(","), "pve_guard": bool("$PVE_SSH"), "max_other_cpu": $MAX_OTHER_CPU if "$PVE_SSH" else None,
                 "bench_commit": sh("git", "-C", "$BENCH_DIR", "rev-parse", "--short=12", "HEAD") or None},
}
json.dump(meta, open(out, "w"), indent=1)
PY

# --- Runs ----------------------------------------------------------------------

client() { (cd "$BENCH_DIR/client" && npx --no-install tsx run.ts --product "$PRODUCT" --setup "$SETUP" \
  --snapshot "$SNAP/snapshot.json" --throttle "$THROTTLE" "$@"); }

for run in $(seq 1 "$RUNS"); do
  RUN_DIR=$OUT/run-$run
  mkdir -p "$RUN_DIR"
  say "=== run $run/$RUNS -> $RUN_DIR"
  if ((run > 1)); then
    guard_containers
    guard_load
    guard_pve
  fi
  phase restore
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1 || true
  if [[ $SHARED_DOVECOT == yes ]]; then "$BENCH_DIR/corpus/load-dovecot.sh" restore "$SNAP"; fi
  if [[ -x $PRODUCT_DIR/prestart.sh ]]; then "$PRODUCT_DIR/prestart.sh" "$SETUP" "$SNAP"; fi
  sampler_args=()
  [[ -z $PVE_SSH ]] || sampler_args=(--pve-ssh "$PVE_SSH" --pve-node "$PVE_NODE" --pve-self-vmid "$PVE_SELF")
  python3 -I "$BENCH_DIR/server/sampler.py" --out "$RUN_DIR/server-samples.csv" --interval "$INTERVAL" \
    --phase-file "$PHASE_FILE" --project rave-bench-dovecot --project "$PRODUCT_PROJECT" "${sampler_args[@]}" &
  SAMPLER_PID=$!
  phase startup
  if [[ $SHARED_DOVECOT == yes ]]; then
    "${DOVECOT_COMPOSE[@]}" up -d --wait >/dev/null 2>&1 || die "Dovecot did not start"
  fi
  "${PRODUCT_COMPOSE[@]}" up -d --wait --wait-timeout 600 >"$RUN_DIR/up.log" 2>&1 || {
    cat "$RUN_DIR/up.log" >&2
    die "$PRODUCT (setup $SETUP) did not start"
  }
  # setup.sh may write versions.txt into BENCH_RUN_DIR (summarize.py reads it).
  if [[ -x $PRODUCT_DIR/setup.sh ]]; then BENCH_RUN_DIR=$RUN_DIR "$PRODUCT_DIR/setup.sh" "$SETUP" "$SNAP"; fi

  phase first-sync
  client --step signin --index-wait "$INDEX_WAIT" --phase-file "$PHASE_FILE" --out "$RUN_DIR" --run "$run" 2>&1 | tee -a "$RUN_DIR/client.log"

  if [[ ,$SUITE, == *,server,* ]]; then
    phase settle
    sleep "$SETTLE"
    phase idle
    sleep "$IDLE"
  fi
  if [[ ,$SUITE, == *,web,* ]]; then
    phase web
    client --step web --suites "$WEB_SUITES" --reduced-motion "$REDUCED_MOTION" --out "$RUN_DIR" --run "$run" --iterations "$ITER" 2>&1 | tee -a "$RUN_DIR/client.log"
    if [[ -n $ALSO_MOTION ]]; then
      phase "web-motion-$ALSO_MOTION"
      ALSO_DIR=$OUT/motion-$ALSO_MOTION/run-$run
      mkdir -p "$ALSO_DIR"
      cp "$RUN_DIR"/storage-run*.json "$RUN_DIR"/signin-run*.json "$ALSO_DIR/"
      client --step web --suites "$WEB_SUITES" --reduced-motion "$ALSO_MOTION" --first-open-done --out "$ALSO_DIR" --run "$run" --iterations "$ITER" 2>&1 | tee -a "$ALSO_DIR/client.log"
      rm -f "$ALSO_DIR"/storage-run*.json
    fi
  fi
  if [[ ,$SUITE, == *,users,* ]]; then
    # Cumulative: 10 adds user02..user10, 50 adds user11..user50.
    from=2
    for n in ${USERS//,/ }; do
      ((n > 1)) || continue
      phase "users-sync-$n"
      # Users that do not sign in or sync are "did not finish" samples; the
      # run goes on with the others (the summary counts them).
      client --step users --users "$from-$n" --out "$RUN_DIR" --run "$run" 2>&1 | tee -a "$RUN_DIR/client.log" ||
        say "users up to $n: some did not sign in or sync (see client.log); going on"
      from=$((n + 1))
      phase "users-settle-$n"
      sleep "$SETTLE"
      phase "users-idle-$n"
      sleep "$IDLE"
    done
  fi

  phase teardown
  "${PRODUCT_COMPOSE[@]}" logs --no-color 2>&1 | zstd -q -19 -o "$RUN_DIR/product.log.zst" -f || true
  if kill "$SAMPLER_PID" 2>/dev/null; then wait "$SAMPLER_PID" 2>/dev/null || true; fi
  SAMPLER_PID=""
  teardown_hook
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1
  "${DOVECOT_COMPOSE[@]}" down >/dev/null 2>&1 || true
  rm -f "$RUN_DIR"/storage-run*.json # session cookies
done
phase finished

# --- Summary ---------------------------------------------------------------------

python3 -I "$BENCH_DIR/report/summarize.py" "$OUT" ${COMPARE:+--compare "$COMPARE"}
if [[ -n $ALSO_MOTION ]]; then
  # The second web suite: the same meta, its own preference, web samples only.
  python3 -I - "$OUT/meta.json" "$OUT/motion-$ALSO_MOTION/meta.json" "$ALSO_MOTION" <<'PY'
import json, sys
meta = json.load(open(sys.argv[1]))
meta["settings"]["reduced_motion"] = sys.argv[3]
meta["settings"]["web_pass"] = "second web suite of the same fresh starts (large folder opened before)"
json.dump(meta, open(sys.argv[2], "w"), indent=1)
PY
  python3 -I "$BENCH_DIR/report/summarize.py" "$OUT/motion-$ALSO_MOTION"
fi
# Raw samples and logs, kept with the summary only when small (design §12).
(cd "$OUT" && tar -cf - meta.json run-* $([[ -z $ALSO_MOTION ]] || echo "motion-$ALSO_MOTION")) | zstd -q -19 -o "$OUT/raw.tar.zst" -f
RAW_SIZE=$(stat -c %s "$OUT/raw.tar.zst")
say "raw samples: $OUT/raw.tar.zst ($((RAW_SIZE / 1024)) KiB$( ((RAW_SIZE < 1048576)) && echo ", small enough to commit" || echo ", too big to commit: keep it on this host"))"
say "summary: $OUT/summary.json$([[ $PUBLISHABLE == true ]] || echo " (not publishable: development host)")"
