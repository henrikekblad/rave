#!/bin/sh
# Makes fixtures.ts for the S/MIME tests here: self-signed certificates for
# bob@example.com (RSA) and alice@example.com (EC P-256), valid for 100 years,
# their PKCS#12 files (password "secret", OpenSSL 3's AES form, and Bob's
# also in the old 3DES form), and a message encrypted to each: Bob's with
# RSA PKCS#1 v1.5 and with RSA-OAEP, Alice's with ECDH, AES-256-CBC; and one
# Alice signed (detached) before encrypting it to Bob, as Outlook does.
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cert() { # name email key-args...
  name=$1; email=$2; shift 2
  openssl req -x509 -newkey "$@" -nodes -keyout "$tmp/$name.key" -out "$tmp/$name.pem" -days 36500 \
    -subj "/C=SE/O=Example Ltd/CN=$name Example" -addext "subjectAltName=email:$email" \
    -addext "extendedKeyUsage=emailProtection" 2>/dev/null
  openssl pkcs12 -export -inkey "$tmp/$name.key" -in "$tmp/$name.pem" -passout pass:secret -out "$tmp/$name.p12"
}
cert Bob bob@example.com rsa:2048
cert Alice alice@example.com ec -pkeyopt ec_paramgen_curve:P-256
openssl pkcs12 -export -legacy -inkey "$tmp/Bob.key" -in "$tmp/Bob.pem" -passout pass:secret -out "$tmp/Bob-legacy.p12" 2>/dev/null \
  || openssl pkcs12 -export -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 -inkey "$tmp/Bob.key" -in "$tmp/Bob.pem" -passout pass:secret -out "$tmp/Bob-legacy.p12"
printf 'Content-Type: text/plain; charset=utf-8\r\n\r\nHello, this is secret.\r\n' > "$tmp/body"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/bob.der" "$tmp/Bob.pem"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/bob-oaep.der" -recip "$tmp/Bob.pem" -keyopt rsa_padding_mode:oaep
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/alice.der" "$tmp/Alice.pem"
openssl cms -sign -binary -crlfeol -in "$tmp/body" -signer "$tmp/Alice.pem" -inkey "$tmp/Alice.key" -out "$tmp/signed"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/signed" -out "$tmp/bob-signed.der" "$tmp/Bob.pem"
b() { base64 -w0 "$1"; }
der() { openssl x509 -in "$1" -outform DER | base64 -w0; }
{
  echo "// Made by make-fixtures.sh; do not edit by hand."
  echo "export const BOB_P12 = \"$(b "$tmp/Bob.p12")\";"
  echo "export const BOB_LEGACY_P12 = \"$(b "$tmp/Bob-legacy.p12")\";"
  echo "export const BOB_CERT = \"$(der "$tmp/Bob.pem")\";"
  echo "export const TO_BOB = \"$(b "$tmp/bob.der")\";"
  echo "export const TO_BOB_SIGNED = \"$(b "$tmp/bob-signed.der")\";"
  echo "export const TO_BOB_OAEP = \"$(b "$tmp/bob-oaep.der")\";"
  echo "export const ALICE_P12 = \"$(b "$tmp/Alice.p12")\";"
  echo "export const ALICE_CERT = \"$(der "$tmp/Alice.pem")\";"
  echo "export const TO_ALICE = \"$(b "$tmp/alice.der")\";"
} > fixtures.ts
