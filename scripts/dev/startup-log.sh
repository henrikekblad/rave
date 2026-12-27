#!/usr/bin/env bash
# The log lines a server writes at start, without timestamps or values:
# start the given binary with a fixed configuration (a fresh data
# directory, generic mail servers, the optional parts on) for some
# seconds, stop it, and print the set of its JSON log lines' level and
# message, sorted. Diff the output before and after moving code into a
# crate (#241): a missing "... enabled", "... disabled" or "... listening"
# line means an init was lost on the way.
#
#   scripts/dev/startup-log.sh <rav-email-server binary> [seconds, default 15]
#
# PORT (default 39180) is where it listens on 127.0.0.1. Any other
# environment variable set when calling it reaches the server too (it
# overrides the fixed configuration). Needs python3.
set -euo pipefail
bin=${1:?usage: startup-log.sh <rav-email-server binary> [seconds]}
secs=${2:-15}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/data" "$work/static"
echo '<!DOCTYPE html><html><body>start</body></html>' > "$work/static/index.html"

# The fixed configuration: what is not set by the caller.
set_default() { [[ -n ${!1+x} ]] || export "$1=$2"; }
set_default HOST 127.0.0.1
set_default PORT 39180
set_default DATA_DIR "$work/data"
set_default STATIC_DIR "$work/static"
set_default RUST_LOG info
set_default IMAP_HOST imap.example.com
set_default IMAP_PORT 993
set_default SMTP_HOST smtp.example.com
set_default SMTP_PORT 465
set_default FILES_ENABLED true
set_default NOTES_ENABLED true
set_default IMAGE_PROXY_ENABLED true
set_default AVATARS_ENABLED true
set_default LINK_PROXY_ENABLED true
set_default WEBHOOKS_ENABLED true
set_default MCP_ENABLED true
set_default MCP_OAUTH_ENABLED true
set_default CALDAV_SERVER_ENABLED true
set_default CARDDAV_SERVER_ENABLED true
set_default FETCH_ACCOUNTS_ENABLED true
set_default OCR_ENABLED true

"$bin" > "$work/log" 2>&1 &
pid=$!
sleep "$secs"
kill -TERM "$pid" 2>/dev/null || true
# The shutdown's lines too, within its grace period.
for _ in $(seq 1 40); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
kill -KILL "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

python3 -I - "$work/log" "$work" <<'PY'
import json, sys
seen = set()
other = 0
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    try:
        entry = json.loads(line)
    except ValueError:
        other += 1
        continue
    # The temporary directory some messages name (the keys made at start).
    message = (entry.get("fields") or {}).get("message", "").replace(sys.argv[2], "<work>")
    # Not the target: a moved module logs under its crate's name.
    seen.add(f"{entry.get('level', '?')} {message}")
for s in sorted(seen):
    print(s)
if other:
    print(f"# {other} lines that are not JSON")
PY
