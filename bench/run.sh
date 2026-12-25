#!/usr/bin/env bash
# Rave benchmark: one run set (design §6, §9).
#
#   bench/run.sh --host NAME --snapshot SNAP_DIR [--product rave] [--setup A]
#                [--suite server,web] [--runs 3] [--iterations 10]
#                [--settle 1800] [--idle 600] [--interval 5] [--out DIR]
#                [--max-load 0.2] [--wait-load 0] [--throttle 1]
#                [--compare PREVIOUS.json] [--publishable]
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
#   * an image whose digest is not the one pinned in the compose files.
#
# --publishable marks the result as measured on the reference host. Without
# it (development hosts such as the VM on nas2) the result says
# "publishable": false and must not be published.
set -euo pipefail

BENCH_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

HOST_NAME="" SNAP="" PRODUCT=rave SETUP=A SUITE=server,web RUNS=3 ITER=10
SETTLE=1800 IDLE=600 INTERVAL=5 OUT="" MAX_LOAD=0.2 WAIT_LOAD=0 THROTTLE=1
COMPARE="" PUBLISHABLE=false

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
    -h | --help) sed -n '2,27p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
done

[[ -n $HOST_NAME ]] || die "--host is required (a name for the result, e.g. n150 or nas2-dev)"
[[ -f $SNAP/snapshot.json && -f $SNAP/mail.tar.zst ]] || die "--snapshot: no snapshot.json + mail.tar.zst in '$SNAP' (corpus/load-dovecot.sh load)"
SNAP=$(cd "$SNAP" && pwd)
PRODUCT_DIR=$BENCH_DIR/products/$PRODUCT
[[ -f $PRODUCT_DIR/compose.yml ]] || die "no products/$PRODUCT/compose.yml"
[[ $SETUP == A || $PRODUCT != rave ]] || die "setup $SETUP is not built yet (phase 1a); only A"
for tool in docker python3 zstd node; do command -v "$tool" >/dev/null || die "needs $tool"; done
[[ -d $BENCH_DIR/client/node_modules ]] || die "run 'npm ci' in bench/client first (and npx playwright install chromium)"

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
OUT=${OUT:-$BENCH_DIR/out/$STAMP-$PRODUCT-$SETUP-$HOST_NAME}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
PHASE_FILE=$OUT/phase
DOVECOT_COMPOSE=(docker compose -f "$BENCH_DIR/dovecot/compose.yml")
PRODUCT_COMPOSE=(docker compose -f "$PRODUCT_DIR/compose.yml")
PRODUCT_PROJECT=$("${PRODUCT_COMPOSE[@]}" config --format json | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["name"])')
SAMPLER_PID=""

phase() { echo "$1" >"$PHASE_FILE"; say "phase: $1"; }

cleanup() {
  if [[ -n $SAMPLER_PID ]] && kill "$SAMPLER_PID" 2>/dev/null; then wait "$SAMPLER_PID" 2>/dev/null || true; fi
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1 || true
  "${DOVECOT_COMPOSE[@]}" down >/dev/null 2>&1 || true
}
trap cleanup EXIT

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
    sleep 10
    waited=$((waited + 10))
  done
}

# Every image in the compose files must be pinned by digest, and the pulled
# image must carry that digest. Prints "ref digest role" lines.
check_images() {
  local file role ref digest
  for spec in "$BENCH_DIR/dovecot/compose.yml:shared" "$PRODUCT_DIR/compose.yml:product"; do
    file=${spec%:*} role=${spec##*:}
    while read -r ref; do
      [[ $ref == *@sha256:* ]] || die "$ref in $file is not pinned by digest"
      digest=${ref##*@}
      docker image inspect "$ref" >/dev/null 2>&1 || docker pull -q "$ref" >/dev/null || die "cannot pull $ref"
      docker image inspect -f '{{join .RepoDigests "\n"}}' "$ref" | grep -q "@$digest$" ||
        die "digest mismatch: $ref is not what was pulled"
      echo "$ref $digest $role"
    done < <(docker compose -f "$file" config --images)
  done
}

guard_containers
guard_load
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
    images.append({"name": ref.split("@")[0], "digest": digest, "role": role,
                   "size_bytes": int(size) if size.isdigit() else None})
cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "unknown")
mem = int(next(l.split()[1] for l in open("/proc/meminfo") if l.startswith("MemTotal"))) * 1024
root = sh("findmnt", "-no", "SOURCE,FSTYPE", "--target", "/var/lib/docker")
product_ref = next((i for i in images if i["role"] == "product"), images[0])
version = product_ref["name"].rsplit(":", 1)[1] if ":" in product_ref["name"].rsplit("/", 1)[-1] else "unknown"
user = next(u for u in snap["users"] if u["user"] == "user01")
meta = {
    "measured_at": datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat(),
    "rave_version": os.environ.get("BENCH_RAVE_VERSION") or (version if "$PRODUCT" == "rave" else "unknown"),
    "product": "$PRODUCT",
    "product_version": version,
    "product_project": "$PRODUCT_PROJECT",
    "setup": "$SETUP",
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
  fi
  phase restore
  "$BENCH_DIR/corpus/load-dovecot.sh" restore "$SNAP"
  python3 -I "$BENCH_DIR/server/sampler.py" --out "$RUN_DIR/server-samples.csv" --interval "$INTERVAL" \
    --phase-file "$PHASE_FILE" --project rave-bench-dovecot --project "$PRODUCT_PROJECT" &
  SAMPLER_PID=$!
  phase startup
  "${DOVECOT_COMPOSE[@]}" up -d --wait >/dev/null 2>&1 || die "Dovecot did not start"
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1 || true
  "${PRODUCT_COMPOSE[@]}" up -d --wait >/dev/null 2>&1 || die "$PRODUCT did not start"
  if [[ -x $PRODUCT_DIR/setup.sh ]]; then "$PRODUCT_DIR/setup.sh"; fi

  phase first-sync
  client --step signin --out "$RUN_DIR" --run "$run" 2>&1 | tee -a "$RUN_DIR/client.log"

  if [[ ,$SUITE, == *,server,* ]]; then
    phase settle
    sleep "$SETTLE"
    phase idle
    sleep "$IDLE"
  fi
  if [[ ,$SUITE, == *,web,* ]]; then
    phase web
    client --step web --out "$RUN_DIR" --run "$run" --iterations "$ITER" 2>&1 | tee -a "$RUN_DIR/client.log"
  fi

  phase teardown
  "${PRODUCT_COMPOSE[@]}" logs --no-color 2>&1 | zstd -q -19 -o "$RUN_DIR/product.log.zst" -f || true
  if kill "$SAMPLER_PID" 2>/dev/null; then wait "$SAMPLER_PID" 2>/dev/null || true; fi
  SAMPLER_PID=""
  "${PRODUCT_COMPOSE[@]}" down -v >/dev/null 2>&1
  "${DOVECOT_COMPOSE[@]}" down >/dev/null 2>&1
  rm -f "$RUN_DIR"/storage-run*.json # session cookies
done
phase finished

# --- Summary ---------------------------------------------------------------------

python3 -I "$BENCH_DIR/report/summarize.py" "$OUT" ${COMPARE:+--compare "$COMPARE"}
# Raw samples and logs, kept with the summary only when small (design §12).
(cd "$OUT" && tar -cf - meta.json run-*) | zstd -q -19 -o "$OUT/raw.tar.zst" -f
RAW_SIZE=$(stat -c %s "$OUT/raw.tar.zst")
say "raw samples: $OUT/raw.tar.zst ($((RAW_SIZE / 1024)) KiB$( ((RAW_SIZE < 1048576)) && echo ", small enough to commit" || echo ", too big to commit: keep it on this host"))"
say "summary: $OUT/summary.json$([[ $PUBLISHABLE == true ]] || echo " (not publishable: development host)")"
