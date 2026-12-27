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
| First sync | From the first sign-in of `user01` (78 465 messages, a 50 000-message folder among them) until every message is in the product's cache and index. The peak memory meanwhile is reported too. Products that keep no copy of the mail (Roundcube, SnappyMail) have none. Nextcloud Mail syncs a folder when it is first opened, so for it the client opens every folder once and the time runs until its database holds every message. |
| Full-text index | For products that build their own index after the first sync (Rave fetches every body and reads every attachment in the background): from the sign-in until that index covers the mailbox, with the peak memory meanwhile. The idle and client figures are taken after it, so searches see all the mail. |
| Image size | The product's images on disk (`docker image inspect`, the host's architecture) and their compressed download for amd64 and arm64 (the registry's manifests). |
| OCR batch | (Later.) Time to read a fixed set of scanned documents, the peak memory meanwhile and the memory 10 minutes after. |

The shared Dovecot that every product reads is reported on its own and left out of the products'
sums. A product that brings its own mail server (Rave's all-in-one image) counts it in its total,
and the page says so.

### Web client

Each time is measured in the browser (Chromium, pinned with Playwright) with
`performance.now()`: from the navigation start, or from the click's `pointerdown` or the Enter
`keydown`, to the first animation frame after the screen is ready. The "ready" condition is
checked on every frame by a wait that runs in the page from before the click (or from the new
document's start, for page loads), so the time does not depend on when the test driver hears
back from the browser. The browser asks for reduced motion (`prefers-reduced-motion: reduce`, as
an operating system set to reduce motion does), so products that honour it show their lists
without animations, and the times are the work, not the animation; Rave's default animations
are measured once more beside it and named on the page.

| Metric | Ends when |
|---|---|
| Cold start to inbox | 25 rows of the inbox are shown, in a new browser context with the session cookie but an empty cache, no service worker and no IndexedDB. |
| Warm start | The same, on the second load in the same context. |
| Open the large folder | The first 25 rows of the 50 000-message folder are shown after a click on it (or fewer that fill the list). The first open after a fresh start is reported separately. Broken down into the list request (sent to answered, as the browser sees it), the time after its answer until the rows are shown, and the time until the rows in view are fully shown (no fade or move still running). |
| Scroll | 2 000 rows wheeled at a fixed rate: the 95th percentile frame time, tasks over 50 ms, and rows still blank when the scrolling ends. Products with a paged list (Roundcube, SnappyMail) cannot be scrolled through: "did not finish: paged list". |
| Search | 10 fixed queries (a common word, a rare word, a phrase, a sender with a word, a date range, a subject, a two-word query, attachments, a file name), typed in the search field with the inbox open: to the first result, and to the result count. Each product searches in its own default scope, which the page names; where its search field has its own syntax for an operator, the query is typed in that syntax (for example `since:` for `after:`), and where it has none, as text. A query that finds nothing in that scope, or a count the product does not show, is "did not finish" with that reason. |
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

## The other products

Every product reads the same shared Dovecot and the same snapshot, runs on the same box with the
same client, and is measured back to back with the same harness and adapters for its web app
(`bench/products/<name>/`). Versions and image digests are pinned and shown with each row.

| Product | What runs | Notes |
|---|---|---|
| Roundcube 1.7 | The official `roundcube/roundcubemail` image (Apache) with MySQL, which its README calls the recommended database; Roundcube's default settings (no IMAP or message cache). | Reads Dovecot for every view; searches the current folder's subject and sender by default; paged list (50 rows). |
| SnappyMail 3.3 | The project's own image (nginx and PHP-FPM), its defaults; the mail domain set to the shared Dovecot as the admin panel would. | Reads Dovecot for every view; searches the current folder by default; paged list (20 rows); no result count. |
| Nextcloud 35 (Mail, Talk, Deck, Files) | Nextcloud All-in-One in its reverse-proxy mode with the optional containers at their defaults (Euro-Office, Imaginary, Talk, Whiteboard), Mail added to the startup apps; one Mail provisioning configuration for all users. | Measured as the suite it is: every container AIO starts counts. Mail keeps its own copy of the headers; searches the current folder's sender, recipients and subject; no result count. |

The reverse proxy in front of Nextcloud (Caddy, as AIO recommends, with a local certificate) is not
counted, as no front proxy is counted for Rave. Each product's `NOTES.md` lists every setting and
the documentation it comes from.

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
   mail, while Roundcube and SnappyMail ask Dovecot each time; Nextcloud Mail keeps a copy of the
   headers and fills it as folders are opened. Searches run in each product's own default scope,
   which is named next to the figures.
6. Setup steps a person does once by hand (AIO's interface, SnappyMail's mail domain, closing a
   first-run dialog) are scripted the same way and not timed. No product's own setting is
   changed to make it faster, Rave's included.
7. A step a product cannot do (scroll a paged list, show a count it does not show, find what its
   default scope does not search) is "did not finish" with the reason, never left out.
8. Raw data and scripts are public. Corrections and recommendations from maintainers are welcome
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
for p in roundcube snappymail nextcloud; do
  bench/run.sh --host myhost --snapshot /srv/bench/snap --product $p --suite server,web,users
done
```

The details, including the options for shorter development runs, are in
[`bench/README.md`](../bench/README.md).
