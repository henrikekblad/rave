#!/usr/bin/env bash
# Offline tests for rave-admin's configuration migrations and self-update
# (no root, no Dovecot, no network): rave-admin runs with RAVE_ADMIN_ROOT set
# to a scratch directory and stand-ins for sievec, doveconf and systemctl.
#
#   deploy/lxc/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

PASS=0 FAIL=0
check() {
  local name=$1
  shift
  if "$@"; then
    PASS=$((PASS + 1))
    echo "ok   $name"
  else
    FAIL=$((FAIL + 1))
    echo "FAIL $name"
  fi
}

# --- Stand-ins -----------------------------------------------------------------
BIN=$TMP/bin
mkdir -p "$BIN"
LOG=$TMP/calls.log
cat >"$BIN/sievec" <<'EOF'
#!/usr/bin/env bash
echo "sievec $*" >>"$FAKE_LOG"
[[ ${FAKE_SIEVEC_FAIL:-0} == 1 ]] && exit 1
script=${!#}
touch "${script%.sieve}.svbin"
EOF
cat >"$BIN/doveconf" <<'EOF'
#!/usr/bin/env bash
echo "doveconf $*" >>"$FAKE_LOG"
# The proxy's login lists while Dovecot checks the settings.
[[ -n ${FAKE_LIST_DIR:-} ]] && echo "lists while checking: $(ls "$FAKE_LIST_DIR" 2>/dev/null | tr '\n' ' ')" >>"$FAKE_LOG"
[[ ${FAKE_DOVECONF_FAIL:-0} == 1 ]] && exit 1
exit 0
EOF
cat >"$BIN/systemctl" <<'EOF'
#!/usr/bin/env bash
echo "systemctl $*" >>"$FAKE_LOG"
[[ ${FAKE_RELOAD_FAIL:-0} == 1 && ( $1 == reload || $1 == restart ) ]] && exit 1
exit 0
EOF
cat >"$BIN/systemd-run" <<'EOF'
#!/usr/bin/env bash
echo "systemd-run $*" >>"$FAKE_LOG"
exit "${FAKE_SYSTEMD_RUN_RC:-0}"
EOF
cat >"$BIN/caddy" <<'EOF'
#!/usr/bin/env bash
echo "caddy $*" >>"$FAKE_LOG"
[[ ${FAKE_CADDY_FAIL:-0} == 1 ]] && exit 1
exit 0
EOF
chmod +x "$BIN"/*
export PATH="$BIN:$PATH" FAKE_LOG=$LOG

ADMIN=$HERE/rave-admin

# --- install.sh and rave-admin write the same block and script ------------------
fn_output() { # fn_output <function>: run one of rave-admin's text functions
  bash -c "$(awk -v f="$1() {" '$0 == f { on = 1 } on { print } on && /^EOF$/ { eof = 1 } eof && /^}$/ { exit }' "$ADMIN"); $1"
}
install_block() {
  awk '/^# Before the user.s own script: fetched mail/ { on = 1 } on { print } on && /^}$/ { exit }' "$HERE/install.sh"
}
install_sieve() {
  awk '/rave-flags.sieve <<.SIEVE.$/ { on = 1; next } /^SIEVE$/ { on = 0 } on { print }' "$HERE/install.sh"
}
check "install.sh and rave-admin: the same sieve_before block" \
  bash -c "diff <(echo \"\$1\") <(echo \"\$2\")" _ "$(install_block)" "$(fn_output rave_flags_block)"
check "install.sh and rave-admin: the same rave-flags.sieve" \
  bash -c "diff <(echo \"\$1\") <(echo \"\$2\")" _ "$(install_sieve)" "$(fn_output rave_flags_sieve)"
check "the block is not empty" bash -c "[[ \$(echo \"\$1\" | wc -l) -ge 5 ]]" _ "$(install_block)"
check "the stack's script has the same rules" bash -c \
  "diff <(grep -E '^(require|if header)' \"\$1/../stack/dovecot/start.sh\") <(grep -E '^(require|if header)' <<<\"\$2\")" _ "$HERE" "$(install_sieve)"

# --- An install made before the flags script, with the administrator's edits --------
new_root() {
  ROOT=$TMP/root-$1
  rm -rf "$ROOT"
  mkdir -p "$ROOT/etc/rave" "$ROOT/etc/dovecot"
  cat >"$ROOT/etc/dovecot/dovecot.conf" <<'EOF'
# Written by Rave's install.sh (deploy/lxc); rerunning it rewrites this file.
protocols = imap lmtp sieve
# My own: more connections per address.
mail_max_userip_connections = 50

sieve_script personal {
  driver = file
  path = ~/sieve
  active_path = ~/.dovecot.sieve
}
# No outgoing mail server: Sieve cannot send (Rave has its own vacation responder).
sieve_extensions {
  vacation = no
  enotify = no
}
!include /etc/dovecot/rave-secrets.conf
EOF
  CONF=$ROOT/etc/dovecot/dovecot.conf
  SCRIPT=$ROOT/etc/dovecot/sieve/rave-flags.sieve
  : >"$LOG"
}
admin() { RAVE_ADMIN_ROOT=$ROOT bash "$ADMIN" "$@"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
count_block() { grep -c '^sieve_script rave_flags {' "$CONF" || true; }

new_root migrate
before=$(cat "$CONF")
check "migrate: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >'$TMP/out' 2>&1"
check "migrate: the block is added once" test "$(count_block)" = 1
# Expected: the old file with the block right after the personal script's '}'.
expected=$(awk -v b="$(fn_output rave_flags_block)" '{ print } /^sieve_script personal/ { s = 1 } s && /^}$/ { print b; s = 0 }' <<<"$before"
  echo
  fn_output rave_proxy_include)
check "migrate: nothing else in dovecot.conf changes" diff <(echo "$expected") "$CONF"
check "migrate: the old file is kept beside it" cmp -s <(echo "$before") "$(echo "$CONF".before-rave-flags-*)"
check "migrate: the script is written" diff <(fn_output rave_flags_sieve) "$SCRIPT"
check "migrate: the script is compiled" test -e "${SCRIPT%.sieve}.svbin"
check "migrate: doveconf validated it" grep -q "^doveconf -c $CONF -n" "$LOG"
check "migrate: Dovecot reloaded" grep -q '^systemctl reload dovecot' "$LOG"
check "migrate: recorded" grep -q '^dovecot-rave-flags ' "$ROOT/etc/rave/config-migrations"
check "migrate: says what it did" grep -q 'added the rave_flags sieve_before block' "$TMP/out"

# Again: nothing to do.
s1=$(sum "$CONF")
: >"$LOG"
check "migrate again: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "migrate again: dovecot.conf unchanged" test "$s1" = "$(sum "$CONF")"
check "migrate again: no reload" bash -c "! grep -q reload '$LOG'"
check "migrate again: recorded once" test "$(grep -c '^dovecot-rave-flags ' "$ROOT/etc/rave/config-migrations")" = 1

# Without the record (e.g. a fresh install.sh config): the block is found, nothing changes.
rm "$ROOT/etc/rave/config-migrations"
: >"$LOG"
check "no record: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "no record: dovecot.conf unchanged" test "$s1" = "$(sum "$CONF")"
check "no record: still one block" test "$(count_block)" = 1
check "no record: no reload" bash -c "! grep -q reload '$LOG'"
check "no record: recorded now" grep -q '^dovecot-rave-flags ' "$ROOT/etc/rave/config-migrations"

# Removed on purpose after the migration: stays removed.
sed -i '/^# Before the user.s own script/,/^}$/d' "$CONF"
s2=$(sum "$CONF")
check "removed by the admin: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "removed by the admin: not added again" test "$s2" = "$(sum "$CONF")"

# A block of the administrator's own (another path): left alone.
new_root own
awk 'BEGIN{n=0} {print} /^  active_path/ {a=1} a && /^}$/ && !n { print "sieve_script rave_flags {\n  type = before\n  driver = file\n  path = /srv/my-flags.sieve\n}"; n=1 }' "$CONF" >"$CONF.x" && mv "$CONF.x" "$CONF"
echo '!include_try /etc/dovecot/rave-proxy.conf' >>"$CONF"
s3=$(sum "$CONF")
check "own block: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "own block: dovecot.conf unchanged" test "$s3" = "$(sum "$CONF")"

# A dovecot.conf install.sh did not write: untouched, not recorded, told what to add.
new_root foreign
sed -i '1d' "$CONF"
s4=$(sum "$CONF")
check "foreign config: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >'$TMP/out' 2>&1"
check "foreign config: unchanged" test "$s4" = "$(sum "$CONF")"
check "foreign config: not recorded" test ! -e "$ROOT/etc/rave/config-migrations"
check "foreign config: shows the block to add" grep -q 'sieve_script rave_flags' "$TMP/out"

# Dovecot refuses the result: the old files come back.
new_root refused
s5=$(sum "$CONF")
check "refused: migrate fails" bash -c "! FAKE_DOVECONF_FAIL=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "refused: dovecot.conf as before" test "$s5" = "$(sum "$CONF")"
check "refused: no script left" test ! -e "$SCRIPT"
check "refused: not recorded" test ! -e "$ROOT/etc/rave/config-migrations"
check "refused: no reload" bash -c "! grep -q reload '$LOG'"
check "refused, then accepted: migrate works" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "refused, then accepted: one block" test "$(count_block)" = 1

# An older script of ours (install.sh of 0.8.0's text) is brought up to date.
new_root oldscript
cat "$ROOT/../root-migrate/etc/dovecot/dovecot.conf" >"$CONF"
mkdir -p "$(dirname "$SCRIPT")"
printf '%s\n' "# Written by Rave's install.sh (deploy/lxc); rerunning it rewrites this file." 'require "imap4flags";' >"$SCRIPT"
touch "${SCRIPT%.sieve}.svbin"
check "older script: migrate" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "older script: rewritten" diff <(fn_output rave_flags_sieve) "$SCRIPT"
check "older script: compiled again" grep -q "^sievec .*rave-flags.sieve" "$LOG"
# One the administrator wrote: kept.
new_root ownscript
mkdir -p "$(dirname "$SCRIPT")"
echo '# mine' >"$SCRIPT"
check "own script: migrate" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "own script: kept" test "$(cat "$SCRIPT")" = '# mine'

# --- Caddy sets X-Real-IP -------------------------------------------------------------
install_caddy_lines() {
  awk '/^\$RAVE_DOMAIN \{$/ { on = 1 } on && /header_up X-Real-IP|# Replaces any X-Real-IP|# Rave reads X-Forwarded-For/ { print } on && /^EOF$/ { exit }' "$HERE/install.sh"
}
check "install.sh and rave-admin: the same Caddy X-Real-IP lines" \
  bash -c "diff <(echo \"\$1\") <(echo \"\$2\")" _ "$(install_caddy_lines)" "$(fn_output caddy_real_ip_lines)"
check "the stack's Caddyfile sets X-Real-IP" grep -q 'header_up X-Real-IP {remote_host}' "$HERE/../stack/Caddyfile"

new_root caddy
mkdir -p "$ROOT/etc/caddy"
CADDY=$ROOT/etc/caddy/Caddyfile
cat >"$CADDY" <<'EOF'
# Written by Rave's install.sh; rerunning it rewrites this file (remove this
# line to keep your own).
mail.example.com {
	encode zstd gzip
	reverse_proxy 127.0.0.1:3001
}
EOF
check "caddy: migrate runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >'$TMP/out' 2>&1"
check "caddy: X-Real-IP set inside the reverse_proxy block" \
  bash -c "awk '/reverse_proxy 127.0.0.1:3001 \\{/ { on = 1 } on && /header_up X-Real-IP \\{remote_host\\}/ { found = 1 } on && /^\t\\}/ { on = 0 } END { exit !found }' '$CADDY'"
check "caddy: validated" grep -q "^caddy validate --adapter caddyfile --config $CADDY" "$LOG"
check "caddy: recorded" grep -q '^caddy-real-ip ' "$ROOT/etc/rave/config-migrations"
check "caddy: the old file is kept" bash -c "ls '$CADDY'.before-real-ip-* >/dev/null"
s7=$(sum "$CADDY")
check "caddy again: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "caddy again: unchanged" test "$s7" = "$(sum "$CADDY")"
rm "$ROOT/etc/rave/config-migrations" "$CADDY".before-real-ip-*
check "caddy, line there already: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "caddy, line there already: unchanged" test "$s7" = "$(sum "$CADDY")"
check "caddy, line there already: nothing kept beside it" bash -c "! ls '$CADDY'.before-real-ip-* 2>/dev/null"

new_root caddy-refused
mkdir -p "$ROOT/etc/caddy"
CADDY=$ROOT/etc/caddy/Caddyfile
printf '# Written by Rave\nmail.example.com {\n\treverse_proxy 127.0.0.1:3001\n}\n' >"$CADDY"
s8=$(sum "$CADDY")
check "caddy refused: migrate fails" bash -c "! FAKE_CADDY_FAIL=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "caddy refused: the file is put back" test "$s8" = "$(sum "$CADDY")"
check "caddy refused: not recorded" bash -c "! grep -q '^caddy-real-ip ' '$ROOT/etc/rave/config-migrations' 2>/dev/null"

new_root caddy-own
mkdir -p "$ROOT/etc/caddy"
CADDY=$ROOT/etc/caddy/Caddyfile
printf 'mail.example.com {\n\treverse_proxy 127.0.0.1:3001\n}\n' >"$CADDY"
s9=$(sum "$CADDY")
check "caddy, own file: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >'$TMP/out' 2>&1"
check "caddy, own file: unchanged" test "$s9" = "$(sum "$CADDY")"
check "caddy, own file: says what to add" grep -q 'header_up X-Real-IP' "$TMP/out"
check "caddy, own file: not recorded" bash -c "! grep -q '^caddy-real-ip ' '$ROOT/etc/rave/config-migrations' 2>/dev/null"

# --- MAIL_PROXY_*: one login handed on to another IMAP server ---------------------------
proxy_fn() { # the generator as it is in a file: rave_mail_proxy and rave_proxy_quote
  awk '/^# --- MAIL_PROXY_\*: one login handed on/ { on = 1 } on { print } on && /^rave_proxy_quote\(\) \{/ { q = 1 } q && /^}$/ { exit }' "$1"
}
check "rave-admin and the stack's start.sh: the same proxy generator" \
  diff <(proxy_fn "$ADMIN") <(proxy_fn "$HERE/../stack/dovecot/start.sh")
check "the generator is not empty" test "$(proxy_fn "$ADMIN" | wc -l)" -ge 40
check "install.sh and rave-admin: the same rave-proxy.conf include" \
  bash -c "diff <(echo \"\$1\") <(awk '/^# MAIL_PROXY_\\* in rave.env, written by/ { on = 1 } on { print } on && /^!include_try/ { exit }' \"\$2\")" \
  _ "$(fn_output rave_proxy_include)" "$HERE/install.sh"
check "the stack includes rave-proxy.conf" grep -q '^!include /etc/dovecot/rave-proxy.conf$' "$HERE/../stack/dovecot/dovecot.conf"

new_root proxy
: >"$ROOT/etc/rave/rave.env"
check "proxy: mail-proxy before the migration is refused" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >'$TMP/out' 2>&1 && grep -q 'rave-admin migrate' '$TMP/out'"
check "proxy: migrate" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >/dev/null 2>&1"
check "proxy: the include is added once" test "$(grep -c '^!include_try /etc/dovecot/rave-proxy.conf$' "$CONF")" = 1
check "proxy: recorded" grep -q '^dovecot-rave-proxy ' "$ROOT/etc/rave/config-migrations"
mkdir -p "$ROOT/etc/dovecot/auth"
echo 'anna@own.example:{ARGON2ID}x::::::' >"$ROOT/etc/dovecot/auth/passwd"
cat >"$ROOT/etc/rave/rave.env" <<'EOF'
MAIL_PROXY_LOGIN=old@own.example
# Later lines win.
MAIL_PROXY_LOGIN=Anna@Own.example
MAIL_PROXY_HOST=imap.provider.example
MAIL_PROXY_USER="anna@provider.example"
MAIL_PROXY_PASSWORD='p%{x} "q" \b'
EOF
PROXY=$ROOT/etc/dovecot/rave-proxy.conf
: >"$LOG"
check "proxy: mail-proxy runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >'$TMP/out' 2>&1"
check "proxy: the login list" test "$(cat "$ROOT/etc/dovecot/rave-proxy/proxy-imap")" = 'anna@own.example::::::'
check "proxy: host, port and TLS" bash -c "grep -qx '    host = imap.provider.example' '$PROXY' && grep -qx '    port = 993' '$PROXY' && grep -qx '    ssl = yes' '$PROXY'"
check "proxy: the user without its quotes" grep -qx '    destuser = "anna@provider.example"' "$PROXY"
check "proxy: the password escaped for Dovecot" grep -qxF '    pass = "p%%{x} \"q\" \\b"' "$PROXY"
check "proxy: the list per protocol" grep -qx "  passwd_file_path = $ROOT/etc/dovecot/rave-proxy/proxy-%{protocol}" "$PROXY"
check "proxy: root-only" test "$(stat -c %a "$PROXY")" = 600
check "proxy: validated and reloaded" bash -c "grep -q '^doveconf -c $CONF -n' '$LOG' && grep -q '^systemctl reload dovecot' '$LOG'"
check "proxy: says what to do about the cache" grep -q 'rave-admin reset-mail anna@own.example' "$TMP/out"

s10=$(sum "$PROXY")
echo 'MAIL_PROXY_TLS=plain' >>"$ROOT/etc/rave/rave.env"
check "proxy, bad value: refused" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >'$TMP/out' 2>&1 && grep -q 'MAIL_PROXY_TLS is ssl' '$TMP/out'"
check "proxy, bad value: nothing changed" test "$s10" = "$(sum "$PROXY")"
check "proxy, bad value: the list kept" test -s "$ROOT/etc/dovecot/rave-proxy/proxy-imap"
sed -i 's/^MAIL_PROXY_TLS=plain$/MAIL_PROXY_TLS=starttls/' "$ROOT/etc/rave/rave.env"
check "proxy, STARTTLS: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >/dev/null 2>&1"
check "proxy, STARTTLS: port 143" bash -c "grep -qx '    port = 143' '$PROXY' && grep -qx '    starttls = yes' '$PROXY'"

echo 'MAIL_PROXY_PASSWORD=x' >>"$ROOT/etc/rave/rave.env"
check "proxy, refused by Dovecot: fails" bash -c "! FAKE_DOVECONF_FAIL=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >/dev/null 2>&1"
check "proxy, refused by Dovecot: the previous file is back" grep -q 'starttls = yes' "$PROXY"
check "proxy, refused by Dovecot: no leftovers" bash -c "! ls '$ROOT'/etc/dovecot/.rave-proxy* 2>/dev/null"

# Another login: never handed on with the settings made for the previous one.
LISTS=$ROOT/etc/dovecot/rave-proxy
echo 'bob@own.example:{ARGON2ID}x::::::' >>"$ROOT/etc/dovecot/auth/passwd"
sed -i '/^MAIL_PROXY_PASSWORD=x$/d' "$ROOT/etc/rave/rave.env"
echo 'MAIL_PROXY_LOGIN=bob@own.example' >>"$ROOT/etc/rave/rave.env"
s11=$(sum "$PROXY")
: >"$LOG"
check "proxy, another login refused by Dovecot: fails" bash -c "! FAKE_LIST_DIR='$LISTS' FAKE_DOVECONF_FAIL=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >/dev/null 2>&1"
check "proxy, another login refused by Dovecot: no list while checking" grep -qx 'lists while checking: ' "$LOG"
check "proxy, another login refused by Dovecot: the previous login's list is back" test "$(cat "$LISTS/proxy-imap")" = 'anna@own.example::::::'
check "proxy, another login refused by Dovecot: its settings too" test "$s11" = "$(sum "$PROXY")"
check "proxy, reload fails: fails" bash -c "! FAKE_RELOAD_FAIL=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >'$TMP/out' 2>&1"
check "proxy, reload fails: says so" grep -q 'did not take the new settings; the previous ones are back' "$TMP/out"
check "proxy, reload fails: the previous login's list is back" test "$(cat "$LISTS/proxy-imap")" = 'anna@own.example::::::'
check "proxy, reload fails: its settings too" test "$s11" = "$(sum "$PROXY")"
check "proxy, reload fails: no leftovers" bash -c "! ls -d '$ROOT'/etc/dovecot/.rave-proxy* 2>/dev/null"
: >"$LOG"
check "proxy, another login: runs" bash -c "FAKE_LIST_DIR='$LISTS' RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >/dev/null 2>&1"
check "proxy, another login: no list while checking" grep -qx 'lists while checking: ' "$LOG"
check "proxy, another login: the new list after the reload" bash -c "grep -q '^systemctl reload dovecot' '$LOG' && test \"\$(cat '$LISTS/proxy-imap')\" = 'bob@own.example::::::'"
check "proxy, another login: its list root-only" test "$(stat -c %a "$LISTS/proxy-imap")" = 600

s12=$(sum "$PROXY")
echo 'MAIL_PROXY_LOGIN=anna@provider.example' >>"$ROOT/etc/rave/rave.env"
check "proxy, not a login here: refused" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >'$TMP/out' 2>&1"
check "proxy, not a login here: says which is which" grep -q 'the login on the other server is MAIL_PROXY_USER' "$TMP/out"
check "proxy, not a login here: nothing changed" test "$s12" = "$(sum "$PROXY")"

echo 'MAIL_PROXY_LOGIN=' >>"$ROOT/etc/rave/rave.env"
check "proxy off: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' mail-proxy --no-restart >/dev/null 2>&1"
check "proxy off: only the comment" test "$(grep -vc '^#' "$PROXY")" = 0
check "proxy off: the list is gone" bash -c "! ls '$ROOT'/etc/dovecot/rave-proxy/proxy-* 2>/dev/null"

# reset-mail: Rave's tool as the service runs it, Rave stopped meanwhile.
mkdir -p "$ROOT/opt/rave/current/bin"
printf '#!/bin/sh\n' >"$ROOT/opt/rave/current/bin/rav-email-server"
chmod +x "$ROOT/opt/rave/current/bin/rav-email-server"
: >"$LOG"
check "reset-mail: an unknown login is refused" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' reset-mail --yes nobody@own.example >/dev/null 2>&1"
check "reset-mail: runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' reset-mail --yes anna@own.example >'$TMP/out' 2>&1"
check "reset-mail: as rave with rave.env, without the proxy password" grep -q "^systemd-run .*-p User=rave -p EnvironmentFile=$ROOT/etc/rave/rave.env -p UnsetEnvironment=MAIL_PROXY_PASSWORD $ROOT/opt/rave/current/bin/rav-email-server user-reset-mail anna@own.example$" "$LOG"
check "reset-mail: Rave stopped before, started after" bash -c "grep -E '^systemctl (stop|start) rave|^systemd-run' '$LOG' | cut -d' ' -f1-2 | paste -sd' ' | grep -qx 'systemctl stop systemd-run --wait systemctl start'"
check "reset-mail: a failure is reported" bash -c "! FAKE_SYSTEMD_RUN_RC=1 RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' reset-mail --yes anna@own.example >/dev/null 2>&1"
check "reset-mail: without a terminal it asks for --yes" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' reset-mail anna@own.example </dev/null >/dev/null 2>&1"

# An own dovecot.conf: the line to add is shown, nothing written.
new_root proxy-own
sed -i 's/^# Written by Rave.s install.sh.*$/# mine/' "$CONF"
s11=$(sum "$CONF")
check "proxy, own dovecot.conf: migrate runs" bash -c "RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' migrate >'$TMP/out' 2>&1"
check "proxy, own dovecot.conf: unchanged" test "$s11" = "$(sum "$CONF")"
check "proxy, own dovecot.conf: says what to add" grep -q '!include_try /etc/dovecot/rave-proxy.conf' "$TMP/out"

# --- rave-admin update brings the release's rave-admin and runs the migrations ------
new_root update
mkdir -p "$ROOT/opt/rave/9.9.9/bin" "$ROOT/usr/local/sbin" "$TMP/release"
printf '#!/bin/sh\n' >"$ROOT/opt/rave/9.9.9/bin/rav-email-server"
chmod +x "$ROOT/opt/rave/9.9.9/bin/rav-email-server"
ln -s "$ROOT/opt/rave/9.9.9" "$ROOT/opt/rave/current"
cp "$ADMIN" "$ROOT/usr/local/sbin/rave-admin"
# The "release's" rave-admin: this one plus a line that shows it ran.
# shellcheck disable=SC2016
sed 's|^cmd=\${1:-}$|echo "NEW RAVE-ADMIN RUNS"\n&|' "$ADMIN" >"$TMP/release/rave-admin"
check "update: the release's rave-admin differs" bash -c "! cmp -s '$ADMIN' '$TMP/release/rave-admin'"
check "update: runs" bash -c "RAVE_SOURCE='file://$TMP/release' RAVE_ADMIN_ROOT='$ROOT' bash '$ROOT/usr/local/sbin/rave-admin' update 9.9.9 >'$TMP/out' 2>&1"
check "update: rave-admin replaced" cmp -s "$TMP/release/rave-admin" "$ROOT/usr/local/sbin/rave-admin"
check "update: the new one ran" grep -q 'NEW RAVE-ADMIN RUNS' "$TMP/out"
check "update: the new one ran once" test "$(grep -c 'NEW RAVE-ADMIN RUNS' "$TMP/out")" = 1
check "update: migrations ran" test "$(count_block)" = 1
check "update: says so" grep -q 'Updated rave-admin' "$TMP/out"
# Not the script: kept.
echo '<html>Not found</html>' >"$TMP/release/rave-admin"
s6=$(sum "$ROOT/usr/local/sbin/rave-admin")
check "update, bad download: runs on" bash -c "RAVE_SOURCE='file://$TMP/release' RAVE_ADMIN_ROOT='$ROOT' bash '$ROOT/usr/local/sbin/rave-admin' update 9.9.9 >'$TMP/out' 2>&1"
check "update, bad download: rave-admin kept" test "$s6" = "$(sum "$ROOT/usr/local/sbin/rave-admin")"
check "update, bad download: says so" grep -q 'is not the script' "$TMP/out"
rm "$TMP/release/rave-admin"
check "update, no download: runs on" bash -c "RAVE_SOURCE='file://$TMP/release' RAVE_ADMIN_ROOT='$ROOT' bash '$ROOT/usr/local/sbin/rave-admin' update 9.9.9 >'$TMP/out' 2>&1"
check "update, no download: rave-admin kept" test "$s6" = "$(sum "$ROOT/usr/local/sbin/rave-admin")"

# --- Rave does not get MAIL_PROXY_PASSWORD (Dovecot's) ---------------------------------
check "install.sh: rave.service unsets MAIL_PROXY_PASSWORD" grep -qx 'UnsetEnvironment=MAIL_PROXY_PASSWORD' "$HERE/install.sh"
# --- rave-admin update --file: a package built elsewhere, the same way ---------------
new_root update-file
O=$ROOT/opt/rave
for v in 0.8.0 0.9.0 1.0.0; do
  mkdir -p "$O/$v/bin"
  printf '#!/bin/sh\n' >"$O/$v/bin/rav-email-server"
  chmod +x "$O/$v/bin/rav-email-server"
done
ln -s "$O/1.0.0" "$O/current"
ln -s "$O/0.9.0" "$O/previous"
mkdir -p "$ROOT/var/backups/rave" "$ROOT/var/lib/rave/abc"
for d in 20250101-000000-0.5.0-to-0.6.0 20250201-000000-0.6.0-to-0.7.0 20250301-000000-0.7.0-to-0.8.0 20250401-000000-0.8.0-to-0.9.0; do
  mkdir -p "$ROOT/var/backups/rave/pre-update-$d"
done
command -v sqlite3 >/dev/null && sqlite3 "$ROOT/var/lib/rave/abc/db.sqlite" 'CREATE TABLE t (x); INSERT INTO t VALUES (7);'
ARCH=$(dpkg --print-architecture)
# make_package <dir name> <file>: a package as scripts/package-release.sh makes it.
make_package() {
  local src=$TMP/pkg-src
  rm -rf "$src"
  mkdir -p "$src/$1/bin" "$src/$1/share/rave/web"
  printf '#!/bin/sh\nexit 0\n' >"$src/$1/bin/rav-email-server"
  chmod +x "$src/$1/bin/rav-email-server"
  echo '<html></html>' >"$src/$1/share/rave/web/index.html"
  tar -C "$src" -czf "$2" "$1"
}
PKG=$TMP/rave_1.0.1-local_linux_$ARCH.tar.gz
make_package rave-1.0.1-local "$PKG"
# Rave answers its health check after the start.
mkdir -p "$TMP/healthy"
printf '#!/bin/sh\nexit 0\n' >"$TMP/healthy/curl"
chmod +x "$TMP/healthy/curl"
ufile() { PATH="$TMP/healthy:$PATH" RAVE_ADMIN_ROOT=$ROOT bash "$ADMIN" update "$@" >"$TMP/out" 2>&1; }
check "update --file: runs" ufile --file "$PKG"
check "update --file: current is the package's version" test "$(readlink "$O/current")" = "$O/1.0.1-local"
check "update --file: previous is the one that ran" test "$(readlink "$O/previous")" = "$O/1.0.0"
check "update --file: unpacked" test -x "$O/1.0.1-local/bin/rav-email-server" -a -f "$O/1.0.1-local/share/rave/web/index.html"
check "update --file: older versions removed" test ! -e "$O/0.9.0" -a ! -e "$O/0.8.0"
check "update --file: no unpack directory left" bash -c "! ls -d '$O'/.unpack-* 2>/dev/null"
check "update --file: a database copy before it" test -f "$ROOT/var/backups/rave/pre-update-"*"-1.0.0-to-1.0.1-local/meta"
if command -v sqlite3 >/dev/null; then
  check "update --file: the copy has the databases" test "$(sqlite3 "$ROOT/var/backups/rave/pre-update-"*"-1.0.0-to-1.0.1-local/abc/db.sqlite" 'SELECT x FROM t')" = 7
fi
check "update --file: the last three copies kept" test "$(find "$ROOT/var/backups/rave" -maxdepth 1 -name 'pre-update-*' | wc -l)" = 3
check "update --file: Rave restarted" grep -q '^systemctl start rave' "$LOG"
check "update --file: rave-admin left as it is" bash -c "! grep -qE 'Updated rave-admin|download rave-admin' '$TMP/out'"
check "update --file: names the SHA-256" grep -q "SHA-256 $(sum "$PKG")" "$TMP/out"
check "update --file: says how to go back" grep -q 'rave-admin rollback' "$TMP/out"
# Refused, nothing changed.
check "update --file: no version beside it" bash -c "! ufile --file '$PKG' 1.2.3"
check "update --file: no file given" bash -c "! ufile --file"
check "update --file: a missing file" bash -c "! ufile --file '$TMP/nope.tar.gz'"
OLD=$TMP/rave_0.9.5_linux_$ARCH.tar.gz
make_package rave-0.9.5 "$OLD"
check "update --file: older than current needs --yes" bash -c "! ufile --file '$OLD'"
check "update --file: says rollback" grep -q 'rave-admin rollback' "$TMP/out"
OTHER=$TMP/rave_1.0.2_linux_otherarch.tar.gz
make_package rave-1.0.2 "$OTHER"
check "update --file: another architecture refused" bash -c "! ufile --file '$OTHER'"
mkdir -p "$TMP/pkg-src/extra"
echo x >"$TMP/pkg-src/extra/x"
BAD=$TMP/rave_1.0.3_linux_$ARCH.tar.gz
tar -C "$TMP/pkg-src" -czf "$BAD" rave-1.0.2 extra
check "update --file: files outside rave-<version>/ refused" bash -c "! ufile --file '$BAD'"
echo junk >"$TMP/junk.tar.gz"
check "update --file: not a package refused" bash -c "! ufile --file '$TMP/junk.tar.gz'"
check "update --file: still on the package's version" test "$(readlink "$O/current")" = "$O/1.0.1-local"
check "update --file: only for update" bash -c "! RAVE_ADMIN_ROOT='$ROOT' bash '$ADMIN' status --file '$PKG' >/dev/null 2>&1"

echo
echo "$PASS passed, $FAIL failed"
((FAIL == 0))
