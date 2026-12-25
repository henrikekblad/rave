# Rave setups (design §3)

| Setup | What | State |
|---|---|---|
| A Mail only | `compose.yml`: rave against the shared Dovecot, `FILES_ENABLED=false` | built (phase 0) |
| B + Chat | A plus the stack's chat profile: Continuwuity, mautrix-whatsapp, mautrix-signal, chat-init; bridges running but not signed in (one labelled sample signed in) | phase 1a |
| C + Files and OCR | A with `FILES_ENABLED=true`, `compose.convert.yml` (rave-office converter), the OCR scan set already indexed | phase 1a; needs the OCR document corpus (README, TODO) |
| D Editors | `ghcr.io/henrikekblad/rave-aio:<version>-full` with `RAVE_EDITORS=on`, `RAVE_CHAT=on`; one container with its own Dovecot (counted in its bar) | phase 1a |

Plan for B-D: one compose file per setup (`compose.B.yml` ...), each pinned by
version and digest like `compose.yml`, selected by `run.sh --setup`.
`run.sh` refuses any setup but A until they exist. For D the shared Dovecot
is not used: its snapshot has to be restored into the AIO image's mail volume
instead (load-dovecot.sh restore into another volume name).
