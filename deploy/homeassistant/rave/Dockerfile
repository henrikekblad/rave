# Rave as a Home Assistant app: the all-in-one image's full variant
# (deploy/aio; Rave, Dovecot, the Office converter, the chat with every
# bridge, the document editors and nginx) with the app's start script and
# its ingress page on top. Nothing is compiled or downloaded here, so the
# Supervisor can also build it on the device (config.yaml without image:).
#
# The release images ghcr.io/henrikekblad/rave-ha-{amd64,aarch64} are built
# by .github/workflows/aio.yml with BUILD_FROM set to that release's
# rave-aio:<version>-full; scripts/release.sh after X.Y.Z moves the default
# below with config.yaml's version.
ARG BUILD_FROM=ghcr.io/henrikekblad/rave-aio:0.32.0-full
FROM ${BUILD_FROM}

ARG BUILD_ARCH=amd64
ARG BUILD_VERSION=0.32.0

COPY rootfs/ /

# nginx (from the full variant) serves the ingress page and, with the ssl
# option, https on Rave's port, as the user rave-ha without capabilities.
RUN chmod 0755 /usr/local/bin/rave-ha \
    && groupadd --system --gid 61200 rave-ha \
    && useradd --system --uid 61200 --gid 61200 --home-dir /nonexistent --no-create-home --shell /usr/sbin/nologin rave-ha \
    && nginx -v \
    && test -f /etc/nginx/mime.types \
    && yq --version

LABEL io.hass.type="addon" \
      io.hass.name="Rave" \
      io.hass.arch="${BUILD_ARCH}" \
      io.hass.version="${BUILD_VERSION}" \
      org.opencontainers.image.title="rave-ha" \
      org.opencontainers.image.description="Rave as a Home Assistant app: the all-in-one image (full) with a start script for the app's options, an ingress page and https on Rave's port." \
      org.opencontainers.image.source="https://github.com/henrikekblad/rave" \
      org.opencontainers.image.documentation="https://github.com/henrikekblad/rave/blob/main/docs/homeassistant.md"

# Rave's /api/health on the port rave-ha chose (plain http on 3001, or
# 127.0.0.1:3005 behind nginx's https).
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD ["/usr/local/bin/rave-ha", "health"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/rave-ha"]
CMD ["start"]
