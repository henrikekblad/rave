# Rave benchmark harness

Measured figures for the performance page (issue #71): memory and CPU of
the server, and client timings in the browser, taken the same way every time
on named hardware. This directory holds the harness; results that are
published are committed under `results/`.

Phase 0: corpus builder, Dovecot loader, sampler, Playwright runner, result
schema and summary, Rave setup A. Phase 1a: the Enron corpus end to end,
Rave setups B-D, memory with 1/10/50 users, image sizes, the Proxmox guard,
and the site page's renderer (rave-site `deploy/build-performance.py`).
Phase 1b: the other products of the comparison, Roundcube, SnappyMail and
Nextcloud (AIO with Mail, Talk, Deck and Files), against the same Dovecot
and mailbox. The method as the site shows it: `docs/performance.md`.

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
products/rave/         compose.yml (setup A) and compose.B/C/D.yml (pinned by version and digest),
                       prestart.sh + setup.sh (setup D's own Dovecot), adapter.ts, NOTES.md, setups.md
products/roundcube/    compose.yml (Roundcube 1.7 + MySQL), adapter.ts, NOTES.md
products/snappymail/   compose.yml, setup.sh (the mail domain), adapter.ts, NOTES.md
products/nextcloud/    compose.yml (AIO mastercontainer), pins.txt (AIO's digests), proxy.yml +
                       Caddyfile (reverse proxy), aio-interface.mjs, prestart/setup/teardown.sh,
                       adapter.ts, NOTES.md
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

# a run set: 3 fresh starts x 10 iterations, 30 min settle, 10 min idle,
# then 10 and 50 users (A and B; server suite only for C and D)
bench/run.sh --host n150 --snapshot /srv/bench/snap --product rave --setup A \
  --suite server,web,users --publishable \
  --pve-ssh root@pve.example.internal --pve-node NODE --pve-self-vmid VMID
```

How long that takes: one fresh start of setup A with every suite took
5 hours on the development VM with 10 minutes settle (first sync 8 min,
full-text index 3.8 h, web suite 10 min, users 40 min); with the 30-minute
settles of a run set, about 6 hours, so 18 hours for the three. The
client waits at most 6 hours for a sync or the index
(`BENCH_SYNC_TIMEOUT_S`, seconds); raise it on a slower host.

`run.sh` must run from a full checkout of the repository: setup B mounts the
stack's own `deploy/stack/chat/*.sh`.

The other products run the same way, one product per run set, against the
same snapshot, back to back (fairness rule 3):

```bash
for p in roundcube snappymail nextcloud; do
  bench/run.sh --host n150 --snapshot /srv/bench/snap --product $p --suite server,web,users --publishable \
    --pve-ssh root@pve.example.internal --pve-node NODE --pve-self-vmid VMID
done
```

What each product runs and why is in its `products/<name>/NOTES.md`. In
short: Roundcube and SnappyMail keep no copy of the mail, so they have no
first sync (`server.first_sync` is not written) and their users suite only
signs the users in; their lists are paged, so the scroll metrics are "did
not finish: paged list"; SnappyMail and Nextcloud show no result count for
a search. Nextcloud Mail syncs a folder into its database when it is first
opened, so its first sync opens every folder of the mailbox once. Nextcloud
AIO's images take several GB on disk (Euro-Office and Whiteboard are most
of it; keep room for them) and its first start pulls them; a fresh start of its install alone
takes a few minutes. Each product listens on its own port on 127.0.0.1:
Rave 3001, Roundcube 3002, SnappyMail 3003, Nextcloud on 443 through its
reverse proxy (`nextcloud.bench.test`, mapped to 127.0.0.1 in the browser;
the AIO interface on 8080).

For developing the harness, a small synthetic corpus and short windows:

```bash
bench/corpus/make-synthetic.py /tmp/syn
bench/corpus/build.py /tmp/syn /tmp/build --large 5000 --source synthetic
bench/corpus/load-dovecot.sh load /tmp/build /tmp/snap
bench/run.sh --host dev --snapshot /tmp/snap --runs 2 --iterations 3 --settle 60 --idle 120 --wait-load 600
```

On the Enron corpus a development run can skip the hours of full-text
indexing (`--index-wait sync`); searches then miss older mail and the idle
window is not idle for long, so such figures are only for the harness:

```bash
bench/run.sh --host dev --snapshot /srv/bench/snap --setup B --suite server \
  --index-wait sync --runs 1 --settle 120 --idle 120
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
   same bytes and UIDs. Start Dovecot, then the product with no data
   (`prestart.sh` before it, `setup.sh` once it is up; `teardown.sh` at the
   end removes what the product created by itself, as Nextcloud AIO's
   containers and volumes).
2. Sign in as `user01` through the web UI ("keep me signed in"), and wait
   until the server has synced the whole mailbox (Rave: every message in its
   cache and a document for each in its index, from `/api/status`). The time
   is kept as `server.first_sync`; the peak memory meanwhile as
   `server.memory_peak_first_sync`. Setups B and D then turn the chat on for
   the user. With `--index-wait full` (the default) the client keeps the app
   open until the product's full-text index covers the mailbox too (Rave's
   deep indexer fetches every body and reads every attachment, 20 s of
   work every 40 s and only while a window is open: 3.8 hours for user01's
   78 000 messages on the development VM, 100 to 1 500 messages a cycle
   depending on their size): `server.full_index`,
   from the sign-in, and `server.memory_peak_full_index`. The browser closes.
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
   carry the attachment pack (body and attachment chips shown). The note of
   each search sample keeps the count the product showed, to check queries.
5. With `--suite users`: for each N of `--users` (default 1,10,50), the
   users up to userN sign in through the web UI, four at a time
   (`--users-parallel` in the client), each with the app kept open until the
   server has synced that user's mailbox (headers: Rave syncs a whole
   mailbox, and builds its full-text index, only while one of the user's
   windows is open; with all of them closed it only watches the inbox), then
   closed with the session kept. Then settle and sample idle again:
   `server.memory_users.N` and `server.memory_peak_users.N` (N = 1 is
   step 3's figure). Each user's sync time is `server.first_sync_user`.

Once per run set `run.sh` also records the product's images: their size on
this host's disk and their compressed download for amd64 and arm64 from the
registry's manifests (`image.disk_bytes`, `image.download_bytes.<arch>`).

Times are measured in the page with `performance.now()`: from navigation
start, or from the click's `pointerdown` / the Enter `keydown`, to the first
animation frame after the "ready" condition holds (`client/metrics.ts`). The
condition is checked on every frame by a wait started in the page before the
input (`watch`), or by every new document itself for page loads: a
`page.evaluate` sent after Playwright's `click()` returns starts too late on a
busy page, because `click()` returns only once the page has handled the
event (in Rave 0.27.0 600 to 900 ms after the `pointerdown`, while its rows
were shown after about 100 ms; the first measurement in December 2026 was
taken that way, see below).
Anything that does not finish within 60 s is written as "did not finish" with
its reason, never dropped.

The browser context asks for reduced motion (`--reduced-motion reduce`, the
default; recorded as `settings.reduced_motion`), so the times are the work and
not the animation: Rave then runs in its animation mode "off" (its default
when the system asks for reduced motion and the user has not picked a mode;
the adapter checks it on the rows and notes "mode off" in each
`web.open_folder_visible` sample). Roundcube, SnappyMail and Nextcloud Mail
showed no row animation under it either ("no row animation seen").
`run.sh --web-also-motion no-preference` runs the web suite a second time in
the same fresh start with the default animations, into `motion-no-preference/`
with its own summary; the published results keep it under
`results/.../variants/`. `--web-suites folder` runs only the folder open (and
the cold start that loads the app).

The folder open is broken down from the requests the page makes between the
click and "ready" (Playwright's request timing on the page's clock):
`web.open_folder_api` is the list request, sent to its response end
(`adapter.isListRequest`: Rave `GET /api/folders/<id>/messages?page=0`,
Roundcube `_action=list`, SnappyMail the `MessageList` JSON action, Nextcloud
`GET /apps/mail/api/messages?mailboxId=`; with no match the longest request,
noted so), `web.open_folder_api_wait` its wait for the first byte (about the
server's time), `web.open_folder_before_api` the click to the request,
`web.open_folder_render` the response end to "ready", and
`web.open_folder_visible` the click to the rows in view fully shown (opacity
1, untransformed, no fade or move running on them; a colour transition does
not count). `run-N/folder-open.jsonl` keeps every open's requests and long
tasks in ms from the click.

### Guards

`run.sh` refuses to start when other containers run on the host, when the
1-minute load average is above 0.2 (`--max-load`; `--wait-load N` waits up
to N s for it to drop), or when a pulled image's digest is not the one pinned
in the compose files. Every image in `dovecot/compose.yml` and the setup's
`products/<name>/compose*.yml` must be pinned as `name:tag@sha256:...`, or,
for a product that refuses a digest in its image line (Nextcloud AIO), as
`name:tag` with the digest in `products/<name>/pins.txt`. `pins.txt` also
lists the images such a product starts by itself: they are pulled and
checked before the run and recorded in the result like the others.

With `--pve-ssh root@NODE --pve-node NAME --pve-self-vmid ID` (the reference
VM) it also asks Proxmox (`pvesh get /nodes/NAME/qemu` and `/lxc`, over ssh)
how many cores the node's other running guests use, and refuses to start a
fresh start above `--max-other-cpu` (0.4 cores by default; `--wait-load`
waits for it as for the load). The sampler records the same figure every
30 s during the run (`host.other_guests_cpu` in the summary: the highest
seen while idle or in the web suite); a run with a high one is thrown away.
The ssh target can be any node of the cluster (`pvesh` answers for every
node); the bench VM needs a key that may run `pvesh get` there.

## Hardware

- **Published figures** come from a VM on an Intel N150
  mini PC running Proxmox: Debian 13 + Docker, 12 GB / 4 vCPU, started only for a
  run, at night, and stopped afterwards. Set up in phase 1c (December 2026)
  with Docker, Node 22 + Playwright's Chromium, the corpus (fetch, build, load
  as above: about 20 minutes on that VM, 6 GB of disk with the snapshot;
  keep 30 GB more for the products' images) and access to the Proxmox
  guard (an ssh login that may run `pvesh get`; an agent forwarded from
  the machine that starts the run works, so no key has to be stored on the
  VM or the node); then `run.sh --host n150 --publishable --pve-ssh ...
  --pve-node NODE --pve-self-vmid VMID` per setup. The sampler can record the node's other guests'
  CPU (`--pve-ssh root@node --pve-node NAME --pve-self-vmid ID`) so a run on
  a busy node can be thrown away. Results from it are made with
  `--publishable`.
- **Development**: a VM on a shared Proxmox host (4 vCPU host, 8 GB, 64 GB,
  Debian 13, tag `rave-test`, snapshot `clean`). That host shares its CPU with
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

## How long a run set takes

Estimated from the development runs (shortened windows), for the published
settings (3 fresh starts, 30-minute settles, 10-minute idle windows, 10
iterations, users 1/10/50; every settle and idle window is paid again after
10 and after 50 users):

| Product | One fresh start | Run set |
|---|---|---|
| Rave A (full index) | about 6 h | about 18 h |
| Rave B (users 1/10/50) | about 3 h | about 9 h |
| Rave C, D (server suite) | about 1 h | about 3 h each |
| Roundcube | about 2.5 h (the three settle and idle windows) | about 7 h |
| SnappyMail | about 2.5 h | about 7 h |
| Nextcloud AIO | about 4 h (install and first start a few minutes; Mail's first sync opens every folder, for 50 users too) | about 12 h |

Together that is well over two days on the reference VM, so phase 1c
spreads it over several nights: Rave A alone, the other Rave setups
together, and the three other products on further nights. A shorter set for
the competitors (two fresh starts) is the fallback if nights run short.

Measured on the reference VM (first measurement, December 2026, one fresh
start each at the published settings): the corpus took about 20 minutes
(download 8, build 2, load and index 10); Rave A with users 1/10/50 took
6.9 hours (first sync 7.5 min, full-text index 4.5 h); Roundcube with
users 1/10 1.4 hours; Nextcloud with users 1/10 2.1 hours; SnappyMail
(server and web) about 50 minutes. That is about 11 hours for one fresh
start of each, so a night holds one fresh start per product, and Rave's
setups B to D (each with its own full-text index) need nights of their own.

The large-folder open was measured again on 27 December 2026 with animations
off and the in-page wait (`results/2026-12-26-0.27.0/n150/variants/`,
`<product>-A-folder.json`; the site takes the `web.open_folder*` figures
from there): Rave on a fresh start of setup A once its first sync was done
(its full-text index still building, so the deep indexer ran meanwhile;
both motion settings on that start), the others with `--suite web
--web-suites folder` (one fresh start each, no settle). Medians, n = 9:

| Product | Open (ready) | List request | of it, wait for first byte | Click to request | Answer to ready | Fully shown |
|---|---|---|---|---|---|---|
| Rave, animations off | 221 ms | 25 ms | 23 ms | 64 ms | 132 ms | 221 ms |
| Rave, default animations (n = 10) | 351 ms | 28 ms | 24 ms | 71 ms | 252 ms | 762 ms |
| Roundcube | 210 ms | 168 ms | 167 ms | 10 ms | 26 ms | 210 ms |
| SnappyMail | 129 ms | 78 ms | 77 ms | 15 ms | 35 ms | 129 ms |
| Nextcloud | 625 ms | 173 ms | 172 ms | 84 ms | 347 ms | 625 ms |

The first measurement's figure for Rave (709 ms) was mostly the old way of
waiting: on the same server start, with animations on, the old harness
measured 754 ms for the folder open and 356 ms for opening a message, the new
one 352 ms and 155 ms (cold and warm start, which wait from the document's
start, hardly moved: 928 / 771 ms old, 981 / 803 ms new). For the other
products the new figures are close to the first ones (Roundcube 197 → 210 ms,
SnappyMail 114 → 129 ms, Nextcloud 583 → 625 ms; no settle this time), so
there the old wait did not start late.

Rave's message open was measured again the same day with the fixed harness
and animations off (`variants/rave-A-open.json`; the site takes
`web.open_message` from there): `--suite web --web-suites open --index-wait
sync`, one fresh start of setup A, right after its first sync (7.5 min) and
with no settle, so the deep indexer ran meanwhile. Median 152 ms (p10–p90
148–161 ms, n = 50), against 413 ms in the first measurement.

Rave's search was measured again the same night with the fixed harness and
animations off (`variants/rave-A-search.json`; the site takes `web.search_*`
from there, and `web.open_message` too, since it is the later file):
`--suite server,web --web-suites search,open --publishable`, one fresh start
of setup A with the full-text index complete (`--index-wait full`: first
sync 7.5 min, full index 4.6 h), then the usual 30-minute settle and
10-minute idle; 5 h 24 min in all. Search median 541 ms to the first result
and 541 ms to the count (p10–p90 421–588 ms, n = 100), against 575 ms in the
first measurement: the old wait started late for the search too, but by much
less than after a click. All 10
queries found mail, with the same counts as the first time (q1–q10: 200, 27,
200, 9, 200, 200, 200, 161, 192, 192; 200 is the first page). Opening a
message on this settled start: 146 ms (p10–p90 143–157 ms, n = 50), close to
the 152 ms taken while the indexer ran.

## Not built yet

- The OCR batch (setup C with the OCR document set) and its metrics
  (`ocr.batch_time`, `ocr.memory_peak`, `ocr.memory_after`, which the site
  page already reads); the "slow laptop" profile (`--throttle 4` exists but
  is not part of a default run set).
- Image sizes on disk for arm64 (the download sizes of both architectures
  are measured; disk only for the host's).
- Nextcloud Mail's advanced search dialog (dates, attachments): the fixed
  queries are typed in its quick search field only.
- On the reference VM, the first measurement (phase 1c, December 2026) has
  one fresh start per product instead of three, and leaves out Rave's setups
  B to D (a night each) and SnappyMail's users suite (it hangs after the web
  suite, see products/snappymail/NOTES.md). Android was dropped (2026-12-26).
