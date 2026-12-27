# =============================================================================
# Rav — Multi-stage Docker build
# =============================================================================
# Stage 1: Frontend static export (Next.js via bun)
# Stage 2: Leptonica + Tesseract (static) and OCR language data
# Stage 3: Backend release build (Rust/Axum)
# Stage 4: ffmpeg (slim, from Debian's source) for the video previews
# Stage 5: Minimal runtime image (Debian bookworm-slim)
# =============================================================================

# ---------------------------------------------------------------------------
# Stage 1 — Frontend build
# ---------------------------------------------------------------------------
FROM node:24-bookworm-slim AS frontend-build

ARG NEXT_PUBLIC_BASE_PATH
ENV NEXT_PUBLIC_BASE_PATH=${NEXT_PUBLIC_BASE_PATH}

WORKDIR /app/frontend

# Install bun inside the node image (avoids SIGILL on CI runners)
RUN npm install -g bun

# Copy dependency manifests first for layer caching
COPY frontend/package.json frontend/bun.lock ./
RUN bun install

# The frontend unit tests import rave-office's bridge modules from deploy/office,
# and Next's build type-checks them.
COPY deploy/office /app/deploy/office

# Copy remaining frontend source and build static export
COPY frontend/ .
# Stickers are gitignored assets; only enable the feature if they're actually present.
RUN if [ -f public/stickers/manifest.json ]; then export NEXT_PUBLIC_FEATURE_STICKERS=true; else export NEXT_PUBLIC_FEATURE_STICKERS=false; fi && bun run build

# ---------------------------------------------------------------------------
# Stage 2 — OCR: Leptonica and Tesseract as static libraries, linked into the
# server (cargo feature `ocr`), and tessdata_fast language data
# (OCR_LANGUAGES, see docs/search.md). Only rebuilt when the
# scripts change.
# ---------------------------------------------------------------------------
FROM rust:1-bookworm AS ocr-libs

RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake ninja-build \
    && rm -rf /var/lib/apt/lists/*

COPY scripts/build-tesseract.sh /tmp/build-tesseract.sh
RUN /tmp/build-tesseract.sh /opt/ocr

# Rave's 12 interface languages (OCR_LANGS picks among them).
ARG OCR_LANGUAGES="eng swe dan deu spa fin fra ita nor nld por rus"
COPY scripts/fetch-tessdata.sh /tmp/fetch-tessdata.sh
RUN /tmp/fetch-tessdata.sh /opt/tessdata $OCR_LANGUAGES

# ---------------------------------------------------------------------------
# What the backend's dependency layer is built from: the workspace's
# manifests and build scripts and Cargo.lock, with the server's own version
# set to 0.0.0. A release bump (scripts/release.sh) changes only that version, so
# the copy below comes out the same and the dependency build stays cached;
# any other change to a manifest or to Cargo.lock still rebuilds it. The
# real files are copied before the final build (--locked holds for both).
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS backend-deps-manifests

WORKDIR /m
COPY backend/Cargo.toml backend/Cargo.lock backend/build.rs ./
# The workspace's other crates (backend/crates/*): their manifests and build
# scripts only, so a change to their code keeps the dependency layer below.
COPY backend/crates/decode/Cargo.toml backend/crates/decode/build.rs crates/decode/
COPY backend/crates/sieve/Cargo.toml crates/sieve/
COPY backend/crates/doc-fields/Cargo.toml crates/doc-fields/
COPY backend/crates/db/Cargo.toml backend/crates/db/build.rs crates/db/
COPY backend/crates/text/Cargo.toml crates/text/
COPY backend/crates/smime/Cargo.toml crates/smime/
COPY backend/crates/calendar/Cargo.toml crates/calendar/
COPY backend/crates/chat/Cargo.toml crates/chat/
COPY backend/crates/files/Cargo.toml crates/files/
COPY backend/crates/contacts/Cargo.toml crates/contacts/
COPY backend/crates/mail/Cargo.toml crates/mail/
COPY backend/crates/tasks/Cargo.toml crates/tasks/
COPY backend/crates/itinerary/Cargo.toml crates/itinerary/
COPY backend/crates/core/Cargo.toml crates/core/
COPY backend/crates/prefs/Cargo.toml crates/prefs/
COPY backend/crates/pgp/Cargo.toml crates/pgp/
COPY backend/crates/identities/Cargo.toml crates/identities/
COPY backend/crates/boards/Cargo.toml crates/boards/
COPY backend/crates/fetch/Cargo.toml crates/fetch/
RUN set -e; \
    sed -i -E '0,/^version = "[^"]*"/s//version = "0.0.0"/' Cargo.toml; \
    sed -i -E '/^name = "rav-email-server"$/{n;s/^version = "[^"]*"$/version = "0.0.0"/}' Cargo.lock; \
    if ! sed -n '1,/^version = /p' Cargo.toml | grep -qx 'version = "0.0.0"' \
        || ! grep -A1 -x 'name = "rav-email-server"' Cargo.lock | grep -qx 'version = "0.0.0"'; then \
        echo "The server's version is not 0.0.0 in the dependency layer's Cargo.toml or Cargo.lock" >&2; \
        exit 1; \
    fi

# ---------------------------------------------------------------------------
# Stage 3 — Backend build
# ---------------------------------------------------------------------------
FROM rust:1-bookworm AS backend-build

# libclang: the Tesseract and Leptonica bindings are generated at build time.
RUN apt-get update \
    && apt-get install -y --no-install-recommends libclang-dev \
    && rm -rf /var/lib/apt/lists/*
COPY --from=ocr-libs /opt/ocr /opt/ocr
ENV PKG_CONFIG_PATH=/opt/ocr/lib/pkgconfig

WORKDIR /app/backend

# Cargo features: chat (matrix), the built-in OCR (ocr) and HEIC/HEIF
# photos (heic: OCR, thumbnails and previews) are in the published image and
# the release tarballs. --build-arg CARGO_FEATURES= builds without them.
ARG CARGO_FEATURES="matrix ocr heic"

# The manifests first (normalised, see above) for dependency caching
COPY --from=backend-deps-manifests /m/ ./
# Patched crates ([patch.crates-io] in Cargo.toml), needed to resolve dependencies.
COPY backend/vendor/ vendor/

# Create a dummy main.rs so cargo can resolve and compile all dependencies.
# This layer is cached as long as the normalised manifests and Cargo.lock
# don't change. The migrations (crates/db) are not copied yet: only the real
# crate embeds them (refinery's embed_migrations!), and copying them here
# would rebuild every dependency whenever a migration is added.
RUN mkdir src && echo "fn main() {}" > src/main.rs \
    && for c in crates/*/; do mkdir -p "$c/src" && touch "$c/src/lib.rs"; done \
    && cargo build --release --locked --features "$CARGO_FEATURES" \
    && rm -rf src crates/*/src

# Copy the real manifests (the server's version), source and migrations (in
# crates/db), then rebuild. Cargo detects the source change and recompiles
# only the workspace's crates, reusing cached dependencies.
COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/src/ src/
COPY backend/crates/ crates/
RUN touch src/main.rs crates/*/src/lib.rs && cargo build --release --locked --features "$CARGO_FEATURES"

# ---------------------------------------------------------------------------
# Stage 4 — ffmpeg and ffprobe for the video previews: frames of videos as
# thumbnails, and videos a browser cannot play (HEVC, 10-bit, HDR from
# phones) as H.264, HDR tone mapped to SDR (docs/files.md). Built from the
# runtime's Debian's own source, without network protocols, devices or
# hardware acceleration (deploy/ffmpeg/build.sh; the all-in-one image builds
# the same). Rebuilt when the script changes or FFMPEG_REFRESH does: the
# layer cache would otherwise keep an ffmpeg (and the libraries copied with
# it) without Debian's later security fixes. Release candidates in CI pass
# the ISO week (e.g. 2026-W51), so a release's ffmpeg is built from Debian's
# source of that week at the latest; set it to anything new to force a
# rebuild by hand (`--build-arg FFMPEG_REFRESH=$(date +%s)`).
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS ffmpeg

ARG FFMPEG_REFRESH=
COPY deploy/ffmpeg/build.sh /tmp/build-ffmpeg.sh
RUN echo "ffmpeg build ${FFMPEG_REFRESH:-(cached)}" && sh /tmp/build-ffmpeg.sh /opt/ffmpeg

# ---------------------------------------------------------------------------
# rave-office-convert (deploy/office/convert): the Word/PowerPoint converter
# of the rave-office image, also in the release tarballs for installs without
# Docker (deploy/lxc: rave-admin office). Standard library only; built on
# bookworm like the server, so it runs on glibc 2.36. Only the release
# export below needs it, so the image build skips it.
# ---------------------------------------------------------------------------
FROM rust:1-bookworm AS office-convert-build
WORKDIR /src
COPY deploy/office/convert/Cargo.toml deploy/office/convert/Cargo.lock ./
COPY deploy/office/convert/src ./src
RUN cargo build --release --locked

# ---------------------------------------------------------------------------
# Release artifacts — only the built binary and the static frontend, for the
# release tarballs (scripts/package-release.sh). CI exports it with
#   docker buildx build --target release-artifacts -o type=local,dest=DIR .
# which reuses the layers of the image build (nothing is compiled twice).
# It sits before the runtime stage so the runtime stays the default target.
# ---------------------------------------------------------------------------
FROM scratch AS release-artifacts
COPY --from=backend-build /app/backend/target/release/rav-email-server /bin/rav-email-server
COPY --from=frontend-build /app/frontend/out /web
COPY --from=ocr-libs /opt/tessdata /tessdata
COPY --from=office-convert-build /src/target/release/rave-office-convert /bin/rave-office-convert

# ---------------------------------------------------------------------------
# Stage 5 — Runtime
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

# ffmpeg with the libraries the base does not have, on PATH (Rave looks
# for ffmpeg and ffprobe there at start).
COPY --from=ffmpeg /opt/ffmpeg /opt/ffmpeg
RUN ln -s /opt/ffmpeg/bin/ffmpeg /opt/ffmpeg/bin/ffprobe /usr/local/bin/ \
    && ffmpeg -hide_banner -version | head -n 1

WORKDIR /app

# Copy the release binary and frontend static files
COPY --from=backend-build /app/backend/target/release/rav-email-server .
COPY --from=frontend-build /app/frontend/out ./static
# OCR language data (OCR_TESSDATA's default): Rave's interface languages.
COPY --from=ocr-libs /opt/tessdata /usr/share/rave/tessdata

# Configure defaults (overridable at runtime)
ENV STATIC_DIR=/app/static
ENV DATA_DIR=/data
ENV PORT=3001
ENV HOST=0.0.0.0
ENV BASE_PATH=

EXPOSE 3001

# The binary asks its own /api/health (HOST, PORT, BASE_PATH as the server
# reads them). Docker only: an OCI image (what CI publishes) drops HEALTHCHECK,
# so Podman needs `HealthCmd=/app/rav-email-server healthcheck` in the Quadlet
# file (docs/virtualmin.md).
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s \
    CMD ["/app/rav-email-server", "healthcheck"]

# Exec form: the server is PID 1 and gets SIGTERM itself (it shuts down
# gracefully, see backend/src/shutdown.rs); no shell or init in between.
CMD ["./rav-email-server"]
