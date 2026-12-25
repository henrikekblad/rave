#!/usr/bin/env bash
# Download and unpack the CMU Enron corpus (release of 7 May 2015) into a
# directory OUTSIDE the repository. The corpus is never committed or
# redistributed; only build.py's manifest hash goes into results.
#
#   fetch-enron.sh DEST_DIR            download, check the pinned SHA-256, unpack
#   fetch-enron.sh --record DEST_DIR   first download only: print the tarball's
#                                      SHA-256 and write it to enron.sha256 next
#                                      to this script (commit that file to pin it)
#
# Afterwards: build.py DEST_DIR BUILD_DIR --source-sha256 "$(cut -d' ' -f1 enron.sha256)"
#
# The CMU page publishes no checksum, so the pin is ours: the hash of the
# copy downloaded the first time, recorded with --record and committed.
# Every later download must match it byte for byte.
set -euo pipefail

URL=https://www.cs.cmu.edu/~enron/enron_mail_20150507.tar.gz
FILE=enron_mail_20150507.tar.gz
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PIN_FILE=$HERE/enron.sha256
REPO_ROOT=$(cd "$HERE/../.." && pwd)

die() {
  echo "fetch-enron: $*" >&2
  exit 1
}

RECORD=false
if [[ ${1:-} == --record ]]; then
  RECORD=true
  shift
fi
[[ $# -eq 1 ]] || die "usage: fetch-enron.sh [--record] DEST_DIR"
mkdir -p "$1"
DEST=$(cd "$1" && pwd)
case $DEST/ in "$REPO_ROOT"/*) die "DEST_DIR must be outside the repository ($REPO_ROOT)" ;; esac

if ! $RECORD; then
  [[ -s $PIN_FILE ]] || die "no pinned SHA-256 yet ($PIN_FILE): run with --record once and commit the file"
fi

if [[ ! -f $DEST/$FILE ]]; then
  echo "fetch-enron: downloading $URL (~420 MB)" >&2
  curl -fL --retry 3 -o "$DEST/$FILE.part" "$URL"
  mv "$DEST/$FILE.part" "$DEST/$FILE"
fi

SUM=$(sha256sum "$DEST/$FILE" | cut -d' ' -f1)
if $RECORD; then
  echo "$SUM  $FILE" >"$PIN_FILE"
  echo "fetch-enron: recorded $SUM in $PIN_FILE (commit it)" >&2
else
  WANT=$(cut -d' ' -f1 "$PIN_FILE")
  [[ $SUM == "$WANT" ]] || die "SHA-256 mismatch: got $SUM, pinned $WANT"
fi

if [[ ! -d $DEST/maildir ]]; then
  echo "fetch-enron: unpacking into $DEST" >&2
  tar -xzf "$DEST/$FILE" -C "$DEST"
fi
echo "fetch-enron: $DEST/maildir ready ($SUM)" >&2
