#!/bin/sh
# Starts Dovecot for the Rave stack. Writes the storage settings from the
# environment (.env, through docker-compose.yml) to /etc/dovecot/stack.conf,
# which dovecot.conf includes, then runs Dovecot in the foreground.
#
# Runs as root in the dovecot/dovecot:*-root image; Dovecot itself switches to
# MAIL_UID:MAIL_GID for everything that touches mail.
set -eu

fail() {
  echo "rave-stack dovecot: $*" >&2
  exit 1
}

MAIL_UID=${MAIL_UID:-1000}
MAIL_GID=${MAIL_GID:-1000}
MAIL_HOME=${MAIL_HOME:-/srv/vmail/%\{user | domain\}/%\{user | username\}}
MAIL_PATH=${MAIL_PATH:-%\{home\}/Maildir}
MAIL_LAYOUT=${MAIL_LAYOUT:-maildir++}
MAIL_UTF8=${MAIL_UTF8:-no}
MAIL_INBOX_DIR=${MAIL_INBOX_DIR:-}
MAIL_FOLDERS_AUTO=${MAIL_FOLDERS_AUTO:-subscribe}
MAIL_QUOTA=${MAIL_QUOTA:-}

case $MAIL_UID in '' | *[!0-9]*) fail "MAIL_UID must be a number, not '$MAIL_UID'" ;; esac
case $MAIL_GID in '' | *[!0-9]*) fail "MAIL_GID must be a number, not '$MAIL_GID'" ;; esac
[ "$MAIL_UID" -ne 0 ] || fail "MAIL_UID must not be 0 (root)"
case $MAIL_LAYOUT in maildir++ | fs) ;; *) fail "MAIL_LAYOUT must be maildir++ or fs, not '$MAIL_LAYOUT'" ;; esac
case $MAIL_UTF8 in yes | no) ;; *) fail "MAIL_UTF8 must be yes or no, not '$MAIL_UTF8'" ;; esac
case $MAIL_FOLDERS_AUTO in no | create | subscribe) ;; *) fail "MAIL_FOLDERS_AUTO must be no, create or subscribe" ;; esac
case $MAIL_QUOTA in '' | [0-9]*[0-9KMGT]) ;; *) fail "MAIL_QUOTA is a size such as 10G, or empty for no quota" ;; esac
case $MAIL_INBOX_DIR in */* | .*) fail "MAIL_INBOX_DIR is one directory name below the Maildir (e.g. Inbox)" ;; esac

{
  echo "# Written by start.sh from the environment when the container starts. Edit .env, not this file."
  echo "mail_uid = $MAIL_UID"
  echo "mail_gid = $MAIL_GID"
  echo "mail_home = $MAIL_HOME"
  echo "mail_path = $MAIL_PATH"
  echo "mailbox_list_layout = $MAIL_LAYOUT"
  echo "mailbox_list_utf8 = $MAIL_UTF8"
  if [ -n "$MAIL_INBOX_DIR" ]; then
    echo "mail_inbox_path = $MAIL_PATH/$MAIL_INBOX_DIR"
  fi
  echo "namespace inbox {"
  for box in Sent Drafts Junk Trash Archive; do
    echo "  mailbox $box {"
    echo "    auto = $MAIL_FOLDERS_AUTO"
    echo "  }"
  done
  echo "}"
  if [ -n "$MAIL_QUOTA" ]; then
    # Optional per-user quota (count driver: no extra files). Rave and native
    # apps see it with GETQUOTAROOT; LMTP refuses mail over it, which Rave
    # treats as temporary (fetching waits and the mail stays at the source).
    echo "mail_plugins {"
    echo "  quota = yes"
    echo "}"
    echo "protocol imap {"
    echo "  mail_plugins {"
    echo "    imap_quota = yes"
    echo "  }"
    echo "}"
    echo "quota \"User quota\" {"
    echo "  driver = count"
    echo "  storage_size = $MAIL_QUOTA"
    echo "}"
    echo "quota_full_tempfail = yes"
  fi
} > /etc/dovecot/stack.conf

# --- MAIL_PROXY_*: one login handed on to another IMAP server -----------------
# (docs/configuration.md, "Keeping one login's mail on another server"). Its own
# password is still checked here (the passwd-file); then Dovecot logs in to
# MAIL_PROXY_HOST as MAIL_PROXY_USER with MAIL_PROXY_PASSWORD, over TLS with
# the certificate checked. IMAP only: ManageSieve and LMTP stay local (Rave
# stores the login's fetched mail with APPEND, never over LMTP). Prints the
# Dovecot settings, reading the per-protocol login lists in the directory $1,
# once every value is checked; nothing when MAIL_PROXY_LOGIN is empty. The
# lists are written by rave_mail_proxy_list, after the settings are in place.
# The same function is in deploy/stack/dovecot/start.sh and
# deploy/lxc/rave-admin (deploy/lxc/test.sh compares them).
rave_mail_proxy() {
  _dir=$1
  [ -n "${MAIL_PROXY_LOGIN:-}" ] || return 0
  _login=$(printf '%s' "$MAIL_PROXY_LOGIN" | tr 'A-Z' 'a-z')
  _host=${MAIL_PROXY_HOST:-}
  _tls=${MAIL_PROXY_TLS:-ssl}
  _port=${MAIL_PROXY_PORT:-}
  _user=${MAIL_PROXY_USER:-}
  _pass=${MAIL_PROXY_PASSWORD:-}
  _nl='
'
  case $_login in *[!a-z0-9.@_+-]*)
    echo "MAIL_PROXY_LOGIN is a login of this server (letters, digits, . @ _ + -), not '$MAIL_PROXY_LOGIN'" >&2; return 1 ;;
  esac
  case $_host in '' | *[!A-Za-z0-9.-]*)
    echo "MAIL_PROXY_HOST is the other server's host name, e.g. imap.example.com" >&2; return 1 ;;
  esac
  case $_tls in
    ssl) _port=${_port:-993} _tlsline='ssl = yes' ;;
    starttls) _port=${_port:-143} _tlsline='starttls = yes' ;;
    *) echo "MAIL_PROXY_TLS is ssl (TLS from the start, port 993) or starttls (port 143), not '$_tls'" >&2; return 1 ;;
  esac
  case $_port in '' | *[!0-9]*) echo "MAIL_PROXY_PORT must be a number, not '$_port'" >&2; return 1 ;; esac
  case $_user in '' | *[[:space:]]*) echo "MAIL_PROXY_USER is the login on the other server (no spaces)" >&2; return 1 ;; esac
  case $_pass in '' | *"$_nl"* | *"$(printf '\r')"*) echo "MAIL_PROXY_PASSWORD is the password on the other server (one line)" >&2; return 1 ;; esac
  cat <<CONF
# MAIL_PROXY_LOGIN ($_login) is handed on to $_host:$_port as its user there.
passdb passwd-file {
  result_success = continue-ok
  result_failure = return-fail
}
passdb rave_proxy {
  driver = passwd-file
  passwd_file_path = $_dir/proxy-%{protocol}
  skip = unauthenticated
  fields {
    nopassword = yes
    proxy = y
    host = $_host
    port = $_port
    $_tlsline
    destuser = "$(rave_proxy_quote "$_user")"
    pass = "$(rave_proxy_quote "$_pass")"
  }
}
ssl_client {
  ca_file = /etc/ssl/certs/ca-certificates.crt
}
CONF
}

# The logins handed on, in the directory $1: MAIL_PROXY_LOGIN in the IMAP list
# (a protocol without a list, ManageSieve, LMTP, doveadm, finds no one to hand
# on); none when it is empty. Written last: the list is what makes Dovecot
# hand the login on, with the settings rave_mail_proxy wrote.
rave_mail_proxy_list() {
  rm -f "$1"/proxy-*
  [ -n "${MAIL_PROXY_LOGIN:-}" ] || return 0
  mkdir -p "$1"
  printf '%s::::::\n' "$(printf '%s' "$MAIL_PROXY_LOGIN" | tr 'A-Z' 'a-z')" > "$1/proxy-imap.new"
  chmod 0600 "$1/proxy-imap.new"
  mv -f "$1/proxy-imap.new" "$1/proxy-imap"
}

# A value inside "..." in Dovecot's configuration: \ and " escaped, and %{
# written %%{ (Dovecot would expand it as a variable).
rave_proxy_quote() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/%{/%%{/g'
}

umask 077
rave_mail_proxy /etc/dovecot/rave-proxy > /etc/dovecot/rave-proxy.conf.new || fail "MAIL_PROXY_* in .env (above)"
mv /etc/dovecot/rave-proxy.conf.new /etc/dovecot/rave-proxy.conf
rave_mail_proxy_list /etc/dovecot/rave-proxy
if [ -n "${MAIL_PROXY_LOGIN:-}" ]; then
  echo "rave-stack dovecot: IMAP logins of $MAIL_PROXY_LOGIN are handed on to $MAIL_PROXY_HOST" >&2
  # The login on this server, not the one there (MAIL_PROXY_USER). Not fatal:
  # on a first start the user list is still empty.
  if ! cut -d: -f1 /etc/dovecot/auth/passwd 2>/dev/null | grep -qixF -- "$MAIL_PROXY_LOGIN"; then
    echo "rave-stack dovecot: WARNING: MAIL_PROXY_LOGIN=$MAIL_PROXY_LOGIN is not a user here (./rave-stack list); it is the login on this server, the one on the other server is MAIL_PROXY_USER" >&2
  fi
fi
umask 022

# The user list (./rave-stack adduser). Created empty on the first start;
# readable by root only (Dovecot's auth process runs as root).
umask 077
mkdir -p /etc/dovecot/auth
: >> /etc/dovecot/auth/passwd
# The doveadm API key Rave uses (dovecot.conf, "doveadm HTTP API"): 32 random
# bytes as hex, made once and kept on the volume, root-only like the list.
KEY_FILE=/etc/dovecot/auth/doveadm-api.key
if [ ! -s "$KEY_FILE" ]; then
  od -An -tx1 -N32 /dev/urandom | tr -d ' \n' > "$KEY_FILE.new"
  mv "$KEY_FILE.new" "$KEY_FILE"
fi
chmod 0600 "$KEY_FILE"
KEY=$(cat "$KEY_FILE")
case $KEY in '' | *[!0-9a-f]*) fail "$KEY_FILE must hold the key as hex (delete it to make a new one)" ;; esac
echo "doveadm_api_key = $KEY" >> /etc/dovecot/stack.conf
chmod 0600 /etc/dovecot/stack.conf
umask 022

# A new, empty mail volume belongs to root: hand its top directory to the mail
# user so Dovecot can create the users' homes. Only the top directory, and
# only when root owns it: an existing Maildir mounted from the host is never
# touched.
if [ "$(stat -c %u /srv/vmail)" = 0 ]; then
  chown "$MAIL_UID:$MAIL_GID" /srv/vmail
  chmod 0750 /srv/vmail
fi

# The sieve_before script that keeps fetched mail's read, starred and
# answered state (dovecot.conf, "Sieve and ManageSieve"; the same script as
# deploy/lxc/install.sh's). Compiled here: Dovecot cannot write next to it
# while delivering.
mkdir -p /etc/dovecot/sieve
cat > /etc/dovecot/sieve/rave-flags.sieve <<'SIEVE'
# Written by start.sh. Rave puts X-Rave-Flags on the fetched mail it
# delivers over LMTP (and removes any copy a message came with).
require "imap4flags";
if header :contains "X-Rave-Flags" "seen" { addflag "\\Seen"; }
if header :contains "X-Rave-Flags" "flagged" { addflag "\\Flagged"; }
if header :contains "X-Rave-Flags" "answered" { addflag "\\Answered"; }
SIEVE
/dovecot/bin/sievec /etc/dovecot/sieve/rave-flags.sieve || fail "the flags script (rave-flags.sieve) does not compile"

exec /dovecot/sbin/dovecot -F
