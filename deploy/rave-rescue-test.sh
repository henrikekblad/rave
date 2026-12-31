#!/usr/bin/env bash
# Tests of rave-rescue with stand-ins for systemd and the server program.
# Needs no root: deploy/rave-rescue-test.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/app" "$tmp/fake"
# EUID cannot be set in bash: the copy under test takes it from FAKE_EUID.
sed 's/\$EUID/${FAKE_EUID:-0}/' "$here/rave-rescue" >"$tmp/app/rave-rescue"
printf '#!/bin/sh\necho "DATA_DIR=${DATA_DIR:-} $*"\n' >"$tmp/app/rav-email-server"
printf '#!/bin/sh\nprintf "[%%s]" "$@"; echo\n' >"$tmp/fake/systemd-run"
cat >"$tmp/fake/systemctl" <<'S'
#!/bin/sh
case $4 in
  LoadState) echo "${LOAD:-not-found}" ;;
  ExecStart) echo "{ path=$PROGRAM ; argv[]=$PROGRAM ; ignore_errors=no ; start_time=[n/a] }" ;;
  User) echo "${UNIT_USER:-}" ;;
  DynamicUser) echo "${DYNAMIC:-no}" ;;
  Environment) echo "${UNIT_ENV:-}" ;;
  UnsetEnvironment) echo "${UNIT_UNSET:-}" ;;
  WorkingDirectory) echo "${UNIT_DIR:-}" ;;
  EnvironmentFiles) printf '/etc/rave/rave.env (ignore_errors=no)\n/etc/rave/more env (ignore_errors=yes)\n' ;;
esac
S
chmod +x "$tmp"/app/* "$tmp"/fake/*
ln -s "$tmp/app/rave-rescue" "$tmp/rave-rescue"
export PATH="$tmp/fake:$PATH" PROGRAM="$tmp/app/rav-email-server"
unset DATA_DIR RAVE_SERVICE

failed=0
# check <what> <expected exit code> <expected text> <command...>
check() {
  local what=$1 code=$2 want=$3 out rc=0
  shift 3
  out=$("$@" 2>&1) || rc=$?
  if [[ $rc == "$code" && $out == *"$want"* ]]; then
    echo "ok    $what"
  else
    echo "FAIL  $what: exit $rc, $out"
    failed=1
  fi
}
r=$tmp/rave-rescue
check "without a service, through a link" 0 "DATA_DIR=/data remove-2fa alice@example.com" env DATA_DIR=/data "$r" remove-2fa alice@example.com
check "systemd: the service's user and settings" 0 \
  "[-p][User=rave][-p][WorkingDirectory=/var/lib/rave][-p][Environment=A=1 B=2][-p][EnvironmentFile=/etc/rave/rave.env][-p][EnvironmentFile=-/etc/rave/more env][-p][UnsetEnvironment=C D][$PROGRAM][remove-2fa][alice@example.com]" \
  env LOAD=loaded UNIT_USER=rave UNIT_ENV="A=1 B=2" UNIT_UNSET="C D" UNIT_DIR=/var/lib/rave "$r" remove-2fa alice@example.com
check "systemd: DynamicUser runs as root" 0 "[--collect][-p][EnvironmentFile=" env LOAD=loaded UNIT_USER=rave DYNAMIC=yes "$r" remove-2fa alice@example.com
check "systemd: a working directory that may be missing" 0 "[WorkingDirectory=-/srv/rave]" env LOAD=loaded UNIT_DIR='!/srv/rave' "$r" remove-2fa alice@example.com
check "systemd: needs root" 1 "as root" env LOAD=loaded FAKE_EUID=1000 "$r" remove-2fa alice@example.com
check "systemd: a unit that runs a container" 1 "docker exec" env LOAD=loaded PROGRAM=/bin/sh "$r" remove-2fa alice@example.com
check "no login" 2 "rave-rescue remove-2fa <login>" "$r" remove-2fa
check "an option for a login" 2 "remove-passkeys <login>" "$r" remove-2fa --help
check "two logins" 2 "<login>" "$r" remove-2fa a@example.com b@example.com
check "no other server commands" 2 "<login>" "$r" server-db alice@example.com
check "help" 0 "Rave keeps running" "$r" --help
exit "$failed"
