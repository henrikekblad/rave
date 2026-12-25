#!/usr/bin/env python3
"""Makes mozilla-email.pem: the root certificates Mozilla trusts for email
(S/MIME), from NSS's certdata.txt, for rave-smime to check signatures with
next to the operating system's roots (which are Mozilla's TLS roots only).

The certdata.txt is pinned: an NSS release tag and its SHA-256. To update,
set NSS_TAG to a newer release (https://hg.mozilla.org/projects/nss/tags),
run with --print-sha to see the new file's hash, check the diff, set
CERTDATA_SHA256 and run again. Nothing downloads at build or run time.

    python3 generate.py                # download the pinned file, write the bundle
    python3 generate.py certdata.txt   # use a copy already downloaded

A root is in the bundle when its trust object has CKA_TRUST_EMAIL_PROTECTION
CKT_NSS_TRUSTED_DELEGATOR. Roots with an email distrust-after date
(CKA_NSS_EMAIL_DISTRUST_AFTER, a root being phased out) are left out
whatever the date, so the output depends on the file only.

certdata.txt is under the Mozilla Public License 2.0; so is the bundle made
from it (see the header written into it).
"""

import hashlib
import pathlib
import sys
import textwrap
import urllib.request
import base64

NSS_TAG = "NSS_3_135_RTM"
CERTDATA_SHA256 = "6d177e33ab54b338edfee24dc3868585833636716a320a725137ab4a15927292"
URL = f"https://hg.mozilla.org/projects/nss/raw-file/{NSS_TAG}/lib/ckfw/builtins/certdata.txt"
OUT = pathlib.Path(__file__).with_name("mozilla-email.pem")


def objects(text):
    """The objects of certdata.txt: dicts of attribute -> (type, value)."""
    obj, lines = None, iter(text.splitlines())
    for line in lines:
        line = line.strip()
        if not line or line.startswith("#") or line.startswith("BEGINDATA"):
            continue
        parts = line.split(None, 2)
        if parts[0] == "CKA_CLASS":
            if obj:
                yield obj
            obj = {}
        if obj is None:
            continue
        if len(parts) >= 2 and parts[1] == "MULTILINE_OCTAL":
            data = bytearray()
            for octal in lines:
                octal = octal.strip()
                if octal == "END":
                    break
                for byte in octal.split("\\")[1:]:
                    data.append(int(byte, 8))
            obj[parts[0]] = ("MULTILINE_OCTAL", bytes(data))
        elif len(parts) == 3:
            obj[parts[0]] = (parts[1], parts[2])
    if obj:
        yield obj


def value(obj, name):
    v = obj.get(name)
    return v[1] if v else None


def email_roots(text):
    certs, trusted = {}, set()
    for obj in objects(text):
        cls = value(obj, "CKA_CLASS")
        key = (value(obj, "CKA_ISSUER"), value(obj, "CKA_SERIAL_NUMBER"))
        if cls == "CKO_CERTIFICATE":
            certs[key] = obj
        elif cls == "CKO_NSS_TRUST" and value(obj, "CKA_TRUST_EMAIL_PROTECTION") == "CKT_NSS_TRUSTED_DELEGATOR":
            trusted.add(key)
    out = []
    for key, obj in certs.items():
        if key not in trusted:
            continue
        distrust = obj.get("CKA_NSS_EMAIL_DISTRUST_AFTER")
        if distrust and distrust[0] == "MULTILINE_OCTAL":
            continue
        label = value(obj, "CKA_LABEL").strip('"')
        der = value(obj, "CKA_VALUE")
        out.append((label, der))
    out.sort(key=lambda c: (c[0], hashlib.sha256(c[1]).hexdigest()))
    return out


def pem(der):
    b64 = base64.b64encode(der).decode()
    return "-----BEGIN CERTIFICATE-----\n" + "\n".join(textwrap.wrap(b64, 64)) + "\n-----END CERTIFICATE-----\n"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if args:
        data = pathlib.Path(args[0]).read_bytes()
    else:
        with urllib.request.urlopen(URL, timeout=60) as resp:
            data = resp.read()
    sha = hashlib.sha256(data).hexdigest()
    if "--print-sha" in sys.argv:
        print(sha)
        return
    if sha != CERTDATA_SHA256:
        sys.exit(f"certdata.txt has SHA-256 {sha}, expected {CERTDATA_SHA256} ({NSS_TAG})")
    roots = email_roots(data.decode("utf-8"))
    if len(roots) < 20:
        sys.exit(f"only {len(roots)} email roots found: certdata.txt not read right")
    header = (
        "# Root certificates Mozilla trusts for email (S/MIME): those with the\n"
        "# email-protection trust bit in NSS's certdata.txt. Made by generate.py,\n"
        "# do not edit by hand.\n"
        f"# Source: {URL}\n"
        f"# certdata.txt SHA-256: {CERTDATA_SHA256}\n"
        f"# Roots: {len(roots)}\n"
        "#\n"
        "# This Source Code Form is subject to the terms of the Mozilla Public\n"
        "# License, v. 2.0. If a copy of the MPL was not distributed with this\n"
        "# file, You can obtain one at http://mozilla.org/MPL/2.0/.\n"
    )
    body = "".join(f"\n# {label}\n# SHA-256: {hashlib.sha256(der).hexdigest()}\n{pem(der)}" for label, der in roots)
    OUT.write_text(header + body)
    print(f"{OUT.name}: {len(roots)} roots from {NSS_TAG}")


if __name__ == "__main__":
    main()
