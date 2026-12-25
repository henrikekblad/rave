#!/usr/bin/env bash
# Called by run.sh before the product starts, on every fresh start:
#   prestart.sh SETUP SNAPSHOT_DIR
# Setup D (the all-in-one image) has its own Dovecot, so the corpus snapshot
# is restored into its data volume instead of the shared one: the same
# bytes, under the AIO's layout /data/mail/<domain>/<name>/Maildir, owned by
# MAIL_UID:MAIL_GID (1000, the image's default). Other setups: nothing.
set -euo pipefail
SETUP=$1 SNAP=$2
[[ $SETUP == D ]] || exit 0
VOLUME=rave-bench-aio-data
DOMAIN=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["params"]["domain"])' "$SNAP/snapshot.json")
IMAGE=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["dovecot_image"])' "$SNAP/snapshot.json")
docker volume rm -f "$VOLUME" >/dev/null 2>&1 || true
docker volume create "$VOLUME" >/dev/null
# The Dovecot image has tar and runs as root; any small image would do.
zstd -q -dc "$SNAP/mail.tar.zst" | docker run --rm -i --entrypoint sh -v "$VOLUME:/data" "$IMAGE" -c \
  "mkdir -p /data/mail/$DOMAIN && tar --numeric-owner -C /data/mail/$DOMAIN -xf - && chown -R 1000:1000 /data/mail"
echo "prestart: restored $SNAP into $VOLUME:/data/mail/$DOMAIN" >&2
