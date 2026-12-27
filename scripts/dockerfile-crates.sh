#!/usr/bin/env bash
# Checks that the Dockerfile copies every workspace crate's manifest (and
# build script, if the crate has one) into the dependency layer: a crate
# missing there fails the Docker job only after minutes, here in a second.
#
#   scripts/dockerfile-crates.sh    prints what is missing; exits 1 if anything is
set -euo pipefail
cd "$(dirname "$0")/.."

# Every "COPY <src>... <dest>" line as "<src> <dest>" pairs.
copied=$(while read -r -a w; do
  [[ ${#w[@]} -ge 3 && ${w[0]} == COPY ]] || continue
  dest=${w[${#w[@]}-1]}
  for src in "${w[@]:1:${#w[@]}-2}"; do echo "$src $dest"; done
done < Dockerfile)

missing=0
for manifest in backend/crates/*/Cargo.toml; do
  dir=${manifest%/Cargo.toml}
  name=${dir#backend/crates/}
  for f in "$manifest" "$dir/build.rs"; do
    [[ -e $f ]] || continue
    if ! grep -qxF "$f crates/$name/" <<<"$copied"; then
      echo "Dockerfile: no COPY of $f to crates/$name/ (the manifests before the dependency build)"
      missing=1
    fi
  done
done
exit "$missing"
