#!/bin/sh
# Makes the S/MIME test messages the server's route tests read
# (src/routes/tests/smime.rs): a self-signed certificate for
# alice@example.com (valid for 100 years, so the files can stay), a message
# signed with a detached signature, one signed as an opaque blob, and one
# encrypted to the same certificate. The crate's own tests (crates/smime)
# make their certificates as they run.
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$tmp/key.pem" -out "$tmp/cert.pem" \
  -days 36500 -subj "/C=SE/O=Example Ltd/CN=Alice Example" \
  -addext "subjectAltName=email:alice@example.com" -addext "extendedKeyUsage=emailProtection" \
  -addext "keyUsage=critical,digitalSignature,keyAgreement" 2>/dev/null
printf 'Content-Type: text/plain; charset=utf-8\r\n\r\nHello Bob, this is signed.\r\n' > "$tmp/body"
head() { printf 'From: Alice Example <alice@example.com>\r\nTo: bob@example.com\r\nSubject: %s\r\nDate: Mon, 21 Dec 2026 10:00:00 +0100\r\nMessage-ID: <%s@example.com>\r\n' "$1" "$2"; }
{ head "Signed" signed; openssl cms -sign -binary -crlfeol -in "$tmp/body" -signer "$tmp/cert.pem" -inkey "$tmp/key.pem"; } > detached.eml
{ head "Opaque" opaque; openssl cms -sign -binary -crlfeol -nodetach -in "$tmp/body" -signer "$tmp/cert.pem" -inkey "$tmp/key.pem"; } > opaque.eml
{ head "Secret" secret; openssl cms -encrypt -binary -crlfeol -aes256 -in "$tmp/body" "$tmp/cert.pem"; } > encrypted.eml
