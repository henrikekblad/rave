# Rave setups (design §3)

| Setup | Compose files | What | State |
|---|---|---|---|
| A Mail only | `compose.yml` | rave against the shared Dovecot, `FILES_ENABLED=false` | built (phase 0), runs on the Enron corpus (phase 1a) |
| B + Chat | `compose.yml` + `compose.B.yml` | A plus the stack's chat profile: chat-init, matrix-admin, Continuwuity, mautrix-whatsapp, mautrix-signal; bridges running but not signed in; user01 turns the chat on after its first sync (`POST /api/chat/connect/internal`) | built (phase 1a) |
| C + Files and OCR | `compose.yml` + `compose.C.yml` | A with `FILES_ENABLED=true` and the stack's `compose.convert.yml` (rave-office converter) | built (phase 1a), without the OCR scan set: it needs the OCR document corpus (README, TODO) |
| D Editors | `compose.D.yml` alone | `rave-aio:0.27.0-full` with `RAVE_EDITORS=on`, `RAVE_CHAT=on`; one container with its own Dovecot (counted in its bar) | built (phase 1a) |

`run.sh --setup X` lays `compose.X.yml` over `compose.yml`, or uses it alone
when it has a top-level `name:` (D). Every image is pinned by version and
digest; B's chat services take the stack's own `chat/init.sh` and
`chat/bridge-start.sh` from this checkout's `deploy/stack/chat/` (the bench
must run from a full checkout, not from `bench/` alone).

D does not use the shared Dovecot: `prestart.sh` restores the corpus snapshot
into the AIO's data volume (`/data/mail/<domain>/userNN`, the AIO's layout,
owned by 1000:1000) before each fresh start, and `setup.sh` adds the 50
logins with `rave-aio adduser` (ARGON2ID, as the image keeps them). The
Dovecot indexes in the snapshot were built with the shared Dovecot's
configuration (fts-flatcurve); the AIO's Dovecot has no FTS plugin and
ignores them.

## Image digests (0.27.0)

| Image | Digest |
|---|---|
| ghcr.io/henrikekblad/rave:0.27.0 | sha256:3695fc4aff1d3d3b90792cde93c8990241f96397d77f9d7dc7031f1bd46f2955 |
| ghcr.io/henrikekblad/rave-office:0.27.0 | sha256:b7bf19e770b6465e99eadae8e314ab7b60d26e6907b19e85b7c69cba00f89d51 |
| ghcr.io/henrikekblad/rave-aio:0.27.0-full | sha256:1715740eac20ef1747c249ae08342682a0b49d9e4de0bc9309f6817e7025c51a |
| ghcr.io/henrikekblad/rave-aio:0.27.0 (not measured) | sha256:f3399859cb9ed3bf7fb65c9f9f898e78b7ad1e822ebf2f58d2b273af624ad71f |
| forgejo.ellis.link/continuwuation/continuwuity:v26.11.1 | sha256:85e6ebbd27532cc71c7be3cd41357fb13c03ddf8cffce348eda396caf45e2fc2 |
| dock.mau.dev/mautrix/whatsapp:v0.2612.0 | sha256:c67e6a70c020a17a5802befbddf3dd86d7a76741e4ee0a3d7b76aed834e812d8 |
| dock.mau.dev/mautrix/signal:v0.2612.0 | sha256:53ceb6e558d5385c6ad7462b5918d13bedc0957925f7d918d935ef41f29a0928 |
| alpine:3.22 (chat-init) | sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f |

For a new release: update the tags and digests in the compose files (the
stack's chat images are those of `deploy/stack/docker-compose.yml` at that
release); `run.sh` refuses an image whose pulled digest differs.
