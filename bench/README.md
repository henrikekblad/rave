# Rave benchmark harness

Measured figures for the performance page (issue #71): memory and CPU of
the server, and client timings in the browser, taken the same way every time
on named hardware. This directory holds the harness; results that are
published are committed under `results/`.

Phase 0 (this): corpus builder, Dovecot loader, sampler, Playwright runner,
result schema and summary, Rave setup A. Setups B-D, more users, other
products and Android follow (see "Not built yet").

## What runs

```
run.sh                 one run set: guards, N fresh starts, summary
corpus/
  fetch-enron.sh       CMU Enron tarball -> a directory outside the repo (pinned SHA-256)
  make-synthetic.py    a small fake Enron-shaped tree for development (generic names)
  build.py             deterministic Maildirs userNN + "Large" + attachment pack, manifest
  attachments/make.py  the attachment pack, generated (PDF, scanned PDF, DOCX, XLSX, PPTX, 2 JPEG)
  load-dovecot.sh      Maildirs -> Dovecot volume, force-resync + index, snapshot / restore
  queries.json         the 10 fixed searches (synthetic and Enron sets)
dovecot/               the shared Dovecot 2.4 (stack image, pinned by digest), fts-flatcurve on
server/sampler.py      cgroup v2 memory/CPU per container + host load -> CSV
client/                Playwright as a library: run.ts, metrics.ts, adapter.ts
products/rave/         compose.yml (pinned by version and digest), adapter.ts, NOTES.md
report/                schema.json, summarize.py (median/p10/p90/min/max, --compare)
results/               committed summaries (results/<date>-<rave version>/<host>/)
```

## Running it

On a Debian 13 host (or VM) with Docker and the compose plugin, Node 20+,
Python 3, zstd and git. Nothing else may run in Docker there.

```bash
# once
(cd bench/client && npm ci && npx playwright install --with-deps chromium)

# the corpus (Enron needs the download approved; see "Corpus")
bench/corpus/fetch-enron.sh /srv/bench/enron
bench/corpus/build.py /srv/bench/enron /srv/bench/build --source-sha256 "$(cut -d' ' -f1 bench/corpus/enron.sha256)"
bench/corpus/load-dovecot.sh load /srv/bench/build /srv/bench/snap

# a run set: 3 fresh starts x 10 iterations, 30 min settle, 10 min idle
bench/run.sh --host n150 --snapshot /srv/bench/snap --product rave --setup A --publishable
```

For developing the harness, a small synthetic corpus and short windows:

```bash
bench/corpus/make-synthetic.py /tmp/syn
bench/corpus/build.py /tmp/syn /tmp/build --large 5000 --source synthetic
bench/corpus/load-dovecot.sh load /tmp/build /tmp/snap
bench/run.sh --host nas2-dev --snapshot /tmp/snap --runs 2 --iterations 3 --settle 60 --idle 120 --wait-load 600
```

`run.sh` writes `bench/out/<stamp>-<product>-<setup>-<host>/` (ignored by git):
`meta.json`, `run-N/server-samples.csv`, `run-N/client-samples.csv`,
`run-N/client.log`, `run-N/product.log.zst`, `summary.json` and
`raw.tar.zst`. To compare with an earlier result, add `--compare
results/<...>.json`: it lists metrics that are more than 10 % (memory) or 15 %
(times) worse. That list is for reading; there is no regression gate.

### What a run does

For each of `--runs` fresh starts:

1. Restore the Dovecot volume from the snapshot, so every product sees the
   same bytes and UIDs. Start Dovecot, then the product with no data.
2. Sign in as `user01` through the web UI ("keep me signed in"), and wait
   until the server has synced and indexed the whole mailbox (Rave: its
   `/api/status`). The time is kept as `server.first_sync`; the peak memory
   meanwhile as `server.memory_peak_first_sync`. The browser closes.
3. Settle (`--settle`, 30 min by default), then sample while idle
   (`--idle`, 10 min, every `--interval` 5 s): `server.memory_idle` is the
   median of `memory.current - inactive_file` summed over the product's
   containers (the number `docker stats` shows), `server.cpu_idle` the CPU in
   % of one core. The shared Dovecot is reported on its own.
4. The web suite, `--iterations` times, each in a new browser context with
   the signed-in cookies but an empty HTTP cache, no service worker and no
   IndexedDB: cold start to the inbox, warm start (reload), open the Large
   folder (the first open of a fresh start is `web.open_folder_first`), wheel
   through 2 000 rows (p95 frame time, long tasks, blank rows at the end),
   10 searches (to the first result and to the count), open 5 messages that
   carry the attachment pack (body and attachment chips shown).

Times are measured in the page with `performance.now()`: from navigation
start, or from the click's `pointerdown` / the Enter `keydown`, to the first
animation frame after the "ready" condition holds (`client/metrics.ts`).
Anything that does not finish within 60 s is written as "did not finish" with
its reason, never dropped.

### Guards

`run.sh` refuses to start when other containers run on the host, when the
1-minute load average is above 0.2 (`--max-load`; `--wait-load N` waits up
to N s for it to drop), or when a pulled image's digest is not the one pinned
in the compose files. Every image in `dovecot/compose.yml` and
`products/<name>/compose.yml` must be pinned as `name:tag@sha256:...`.

## Hardware

- **Published figures** come from a VM on the Intel N150 mini PC (proxmox2):
  Debian 13 + Docker, about 12 GB / 4 vCPU, started only for a run, at night,
  and stopped afterwards. The sampler can record the node's other guests'
  CPU (`--pve-ssh root@node --pve-node NAME --pve-self-vmid ID`) so a run on
  a busy node can be thrown away. Results from it are made with
  `--publishable`.
- **Development**: VM 915 `rave-bench-dev` on nas2 (4 vCPU host, 8 GB, 64 GB,
  Debian 13, tag `rave-test`, snapshot `clean`). nas2 shares its CPU with
  other guests, so **its figures are never published**: results from it say
  `"publishable": false`.
- **Client**: by default the browser runs on the bench host itself
  (127.0.0.1); the result says so. A separate client on the same switch is
  planned (`BENCH_RAVE_BIND=0.0.0.0`, `--base-url`).

## Corpus

- **Mail: the Enron corpus**, CMU release of 7 May 2015
  (<https://www.cs.cmu.edu/~enron/>). It is downloaded by `fetch-enron.sh`
  into a directory outside the repository and never committed or
  redistributed. CMU publishes no checksum; the SHA-256 of our first download
  is recorded with `fetch-enron.sh --record` and committed as
  `corpus/enron.sha256`, and every later download must match it.
  The corpus is real mail of real people: no names, addresses or message
  content go into the repository, results or screenshots. `build.py` maps
  the 50 largest mailboxes to `user01` ... `user50` and renames their folders
  generically; its manifest (kept with the build, not committed) holds only
  the selection rule, counts and per-message SHA-256. Its own SHA-256 goes
  into every result.
- **Attachment pack**: generated by `corpus/attachments/make.py` from this
  repository's own text (a text PDF, a "scanned" PDF rendered from a bitmap
  font with fixed noise, DOCX, XLSX, PPTX, two JPEG images drawn by the
  script). No third-party files; same licence as the repository. It is
  attached to 200 messages of `user01`, among them the 5 newest of its
  inbox, which the client opens.
- **Synthetic corpus** (`make-synthetic.py`): Enron's layout with generic
  people (`alice.adams@example.com`) and a fixed vocabulary, for
  developing the harness. Never used for published figures.

TODO for later phases:
- **OCR documents** (setup C, Paperless-ngx comparison): 200 documents,
  about 1 000 pages; half public-domain text rendered and "scanned" with
  fixed noise (ground truth known), half public-domain real scans (Internet
  Archive / Project Gutenberg page images), English and Swedish. Licences to
  be listed here.
- **Notes** (Trilium comparison): 5 000 notes generated from a pinned Simple
  English Wikipedia dump (CC BY-SA, to be attributed here).
- **Enron queries** in `corpus/queries.json` are a first draft: check each
  returns results once the corpus is downloaded.

## Not built yet (phase 1a and later)

- Rave setups B (chat), C (Files and OCR), D (AIO `:full`):
  `products/rave/setups.md`. `run.sh` accepts only A.
- Memory with 1 / 10 / 50 users signed in.
- Image sizes (amd64 and arm64, compressed and on disk) as metrics; the
  local image size is already in `meta.json`.
- OCR batch timing; the "slow laptop" profile (`--throttle 4` exists but is
  not part of a default run set).
- Other products (Roundcube, SnappyMail, Nextcloud AIO, ...), Android
  (`client/android.ts`), `deploy/build-performance.py` and the site page.
