# Performance: how the figures are measured

The site's [performance page](https://rave.sensnology.se/performance) shows memory, CPU and
web client timings for Rave, and for other webmail on the same box. This page describes how they
are taken. The harness is in [`bench/`](../bench/README.md); every figure on the page comes from a
result file committed under `bench/results/`, with the Rave version, the date, the host and the
image digests it was measured with.

## What is measured

### Server

| Metric | Definition |
|---|---|
| Memory, idle | Sum over the product's containers of `memory.current − inactive_file` from cgroup v2 (the number `docker stats` shows). Taken after the first sign-in has synced and indexed the whole mailbox and a 30-minute settle, then every 5 s for 10 minutes; a run's value is the median of those samples. |
| CPU, idle | The containers' `cpu.stat usage_usec` over the same 10 minutes, as % of one core. |
| Memory with 1, 10 and 50 users | As idle memory, with that many users signed in through the web app (each with a mailbox of its own, the browser closed afterwards), measured once all of them have synced and the settle time has passed. The peak while they synced is reported too. |
| First sync | From the first sign-in of `user01` (78 465 messages, a 50 000-message folder among them) until every message is in the product's cache and index. The peak memory meanwhile is reported too. |
| Full-text index | For products that build their own index after the first sync (Rave fetches every body and reads every attachment in the background): from the sign-in until that index covers the mailbox, with the peak memory meanwhile. The idle and client figures are taken after it, so searches see all the mail. |
| Image size | The product's images on disk (`docker image inspect`, the host's architecture) and their compressed download for amd64 and arm64 (the registry's manifests). |
| OCR batch | (Later.) Time to read a fixed set of scanned documents, the peak memory meanwhile and the memory 10 minutes after. |

The shared Dovecot that every product reads is reported on its own and left out of the products'
sums. A product that brings its own mail server (Rave's all-in-one image) counts it in its total,
and the page says so.

### Web client

Each time is measured in the browser (Chromium, pinned with Playwright) with
`performance.now()`: from the navigation start, or from the click's `pointerdown` or the Enter
`keydown`, to the first animation frame after the screen is ready.

| Metric | Ends when |
|---|---|
| Cold start to inbox | 25 rows of the inbox are shown, in a new browser context with the session cookie but an empty cache, no service worker and no IndexedDB. |
| Warm start | The same, on the second load in the same context. |
| Open the large folder | The first 25 rows of the 50 000-message folder are shown after a click on it. The first open after a fresh start is reported separately. |
| Scroll | 2 000 rows wheeled at a fixed rate: the 95th percentile frame time, tasks over 50 ms, and rows still blank when the scrolling ends. |
| Search | 10 fixed queries (a common word, a rare word, a phrase, a sender with a word, a date range, a subject, a two-word query, attachments, a file name): to the first result, and to the result count. |
| Open a message | 5 messages carrying the attachment pack: until the body text and every attachment chip are shown. |

A step that does not finish within 60 seconds is recorded as "did not finish" with its reason,
never dropped.

### Runs and statistics

A run set is 3 fresh starts (every product starts with no data of its own) × 10 client
iterations. Every figure is published as the median with the 10th–90th percentile range and its
n. Server figures have one value per fresh start.

## Rave's setups

| Setup | What runs |
|---|---|
| A Mail only | Rave from `deploy/stack` against the shared Dovecot, Files off. Also the setup in the comparison with other products. |
| B + Chat | A plus the stack's chat profile: Continuwuity, the WhatsApp and Signal bridges. The bridges run but are not signed in to any network (that needs real accounts and is not reproducible); the measured user has the chat turned on. |
| C + Files and OCR | A with Files on and the rave-office converter. |
| D Editors | The all-in-one image's `full` variant with the editors and the chat on: one container with its own Dovecot. |

Every setup runs with Rave's defaults. Images are pinned by version and digest, and a run stops
if a pulled image's digest differs.

## Hardware

Published figures come from a VM on an Intel N150 mini PC (Debian 13 and Docker, 12 GB and
4 vCPU), started only for a measurement. Before each fresh start the harness checks that no other
containers run, that the load average is below 0.2, and that the Proxmox node's other guests are
nearly idle; their CPU is recorded during the run as well. The browser runs on the same host
unless the result names another client. Figures from development machines are marked as such in
their result files and never published.

## The mail

The [Enron corpus](https://www.cs.cmu.edu/~enron/) (CMU release of 7 May 2015), downloaded by the
harness and checked against a pinned SHA-256; it is never redistributed. The 50 largest mailboxes
become `user01` … `user50` with generic folder names, and `user01` also gets a folder of exactly
50 000 messages from the other mailboxes. A generated attachment pack (PDF, scanned PDF, DOCX,
XLSX, PPTX, two JPEG images) is attached to 200 of `user01`'s messages. The mail is loaded once
into a Dovecot 2.4 snapshot (Maildir, fts-flatcurve on), and every product run restores that
snapshot, so all of them read the same bytes with the same UIDs. No names, addresses or message
content from the corpus appear in results, the page or screenshots.

## Fairness

1. Each product runs at its defaults plus its own documented recommendations, listed with links
   in `bench/products/<name>/NOTES.md`. Nothing is tuned beyond that, Rave included.
2. Versions and image digests are shown with each row.
3. Same box, same Dovecot snapshot, same client, run back to back.
4. Memory counts every container a product needs (database, cache, cron runner) and leaves out
   the shared Dovecot.
5. Where products work differently, the page says so: Rave keeps its own copy and index of the
   mail, while Roundcube and SnappyMail ask Dovecot each time.
6. Raw data and scripts are public. Corrections and recommendations from maintainers are welcome
   as issues; accepted ones are measured again.

## When

Rave is measured on larger updates (a new part, a big change to sync, search, the image or the
stack) and when there is a reason to, not on every release. Other products are measured again
when the page is refreshed and they have shipped a major version since. `summarize.py --compare`
lists figures that got more than 10 % (memory) or 15 % (times) worse than the previous
measurement; that list is read, it is not a release gate.

## Reproducing

```bash
bench/corpus/fetch-enron.sh /srv/bench/enron
bench/corpus/build.py /srv/bench/enron /srv/bench/build --source-sha256 "$(cut -d' ' -f1 bench/corpus/enron.sha256)"
bench/corpus/load-dovecot.sh load /srv/bench/build /srv/bench/snap
bench/run.sh --host myhost --snapshot /srv/bench/snap --product rave --setup A --suite server,web,users
```

The details, including the options for shorter development runs, are in
[`bench/README.md`](../bench/README.md).
