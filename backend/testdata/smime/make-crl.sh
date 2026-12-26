#!/bin/sh
# Makes test.crl, the revocation list the server's tests of the list store
# read (src/smime_crl_tests.rs): an empty list by a throwaway self-signed
# "Example Mail CA", due again in 100 years so the file can stay. The
# crate's own tests (crates/smime) make their lists as they run.
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$tmp/key.pem" -out "$tmp/ca.pem" \
  -days 36500 -subj "/C=SE/O=Example Ltd/CN=Example Mail CA" 2>/dev/null
touch "$tmp/index.txt"
echo 01 > "$tmp/crlnumber"
cat > "$tmp/ca.cnf" <<CNF
[ca]
default_ca = test
[test]
database = $tmp/index.txt
crlnumber = $tmp/crlnumber
default_md = sha256
default_crl_days = 36500
CNF
openssl ca -config "$tmp/ca.cnf" -gencrl -keyfile "$tmp/key.pem" -cert "$tmp/ca.pem" -out "$tmp/crl.pem" 2>/dev/null
openssl crl -in "$tmp/crl.pem" -outform DER -out test.crl
