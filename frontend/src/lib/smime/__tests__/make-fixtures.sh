#!/bin/sh
# Makes fixtures.ts for the S/MIME tests here: self-signed certificates for
# bob@example.com (RSA) and alice@example.com (EC P-256), valid for 100 years,
# their PKCS#12 files (password "secret", OpenSSL 3's AES form, and Bob's
# also in the old 3DES form), and a message encrypted to each: Bob's with
# RSA PKCS#1 v1.5 and with RSA-OAEP, Alice's with ECDH, AES-256-CBC; and
# messages Alice signed before encrypting them to Bob, as Outlook does:
# detached, opaque (DER, and BER with indefinite lengths as streaming
# writers make it), changed after signing, signed with SHA-224 (which
# WebCrypto lacks), and signed with a certificate that expired in 2021;
# one to Alice whose ECDH key derivation uses SHA-224, and Carol's
# certificate (EC P-256) for a .p12 whose certificates are not the key's.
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
cert Carol carol@example.com ec -pkeyopt ec_paramgen_curve:P-256
openssl pkcs12 -export -legacy -inkey "$tmp/Bob.key" -in "$tmp/Bob.pem" -passout pass:secret -out "$tmp/Bob-legacy.p12" 2>/dev/null \
  || openssl pkcs12 -export -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 -inkey "$tmp/Bob.key" -in "$tmp/Bob.pem" -passout pass:secret -out "$tmp/Bob-legacy.p12"
printf 'Content-Type: text/plain; charset=utf-8\r\n\r\nHello, this is secret.\r\n' > "$tmp/body"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/bob.der" "$tmp/Bob.pem"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/bob-oaep.der" -recip "$tmp/Bob.pem" -keyopt rsa_padding_mode:oaep
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/alice.der" "$tmp/Alice.pem"
openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/body" -out "$tmp/alice-sha224.der" -recip "$tmp/Alice.pem" -keyopt ecdh_kdf_md:sha224
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$tmp/Old.key" -out "$tmp/Old.pem" \
  -not_before 20200101000000Z -not_after 20210101000000Z \
  -subj "/C=SE/O=Example Ltd/CN=Alice Example" -addext "subjectAltName=email:alice@example.com" \
  -addext "extendedKeyUsage=emailProtection" 2>/dev/null
sign() { # out signer extra-args...
  out=$1; who=$2; shift 2
  openssl cms -sign -binary -crlfeol -in "$tmp/body" -signer "$tmp/$who.pem" -inkey "$tmp/$who.key" "$@" -out "$tmp/$out"
}
sign signed Alice
sign signed-opaque Alice -nodetach
sign signed-opaque-ber Alice -nodetach -stream
sign signed-sha224 Alice -md sha224
sign signed-expired Old
sed 's/this is secret/this is public/' "$tmp/signed" > "$tmp/signed-changed"
for f in signed signed-opaque signed-opaque-ber signed-sha224 signed-expired signed-changed; do
  openssl cms -encrypt -binary -aes256 -outform DER -in "$tmp/$f" -out "$tmp/bob-$f.der" "$tmp/Bob.pem"
done
b() { base64 -w0 "$1"; }
der() { openssl x509 -in "$1" -outform DER | base64 -w0; }
{
  echo "// Made by make-fixtures.sh; do not edit by hand."
  echo "export const BOB_P12 = \"$(b "$tmp/Bob.p12")\";"
  echo "export const BOB_LEGACY_P12 = \"$(b "$tmp/Bob-legacy.p12")\";"
  echo "export const BOB_CERT = \"$(der "$tmp/Bob.pem")\";"
  echo "export const TO_BOB = \"$(b "$tmp/bob.der")\";"
  echo "export const TO_BOB_SIGNED = \"$(b "$tmp/bob-signed.der")\";"
  echo "export const TO_BOB_SIGNED_OPAQUE = \"$(b "$tmp/bob-signed-opaque.der")\";"
  echo "export const TO_BOB_SIGNED_OPAQUE_BER = \"$(b "$tmp/bob-signed-opaque-ber.der")\";"
  echo "export const TO_BOB_SIGNED_SHA224 = \"$(b "$tmp/bob-signed-sha224.der")\";"
  echo "export const TO_BOB_SIGNED_EXPIRED = \"$(b "$tmp/bob-signed-expired.der")\";"
  echo "export const TO_BOB_SIGNED_CHANGED = \"$(b "$tmp/bob-signed-changed.der")\";"
  echo "export const TO_BOB_OAEP = \"$(b "$tmp/bob-oaep.der")\";"
  echo "export const ALICE_P12 = \"$(b "$tmp/Alice.p12")\";"
  echo "export const ALICE_CERT = \"$(der "$tmp/Alice.pem")\";"
  echo "export const TO_ALICE = \"$(b "$tmp/alice.der")\";"
  echo "export const TO_ALICE_SHA224_KDF = \"$(b "$tmp/alice-sha224.der")\";"
  echo "export const CAROL_CERT = \"$(der "$tmp/Carol.pem")\";"
} > fixtures.ts
