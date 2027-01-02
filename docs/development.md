# Development

## Dev container

With Docker and a [Dev Containers](https://containers.dev/) client installed, open the repository
in the container (in VS Code: **Dev Containers: Reopen in Container**). The first build installs
Rust stable with clippy, Node.js 24, Bun and the native libraries used by the backend. It also
starts Dovecot (IMAP, LMTP and ManageSieve) and the selected services on a private
Compose network. Once the container starts, it installs the frontend packages and fetches the
Rust crates. Ports 3000 and 3001 are forwarded for the frontend and backend development servers.
The host's Docker daemon is also available for image and deployment work.
Named volumes retain `frontend/node_modules`,
`backend/target`, Rave's development data and the local mailbox across container rebuilds.

Choose optional services in the `dockerComposeFile` list in
[`.devcontainer/devcontainer.json`](../.devcontainer/devcontainer.json). Keep `compose.yml`
first, then add or remove the file and run **Dev Containers: Rebuild Container**.

| File | Service | Selected |
|---|---|---|
| `compose.chat.yml` | Private Matrix server and the Rust `matrix` feature | No |

The container limits Cargo to four parallel jobs and uses mold for linking. Terminal builds
omit debug information in the dev and test profiles to save memory and disk space. For tighter
memory limits, try `CARGO_BUILD_JOBS=2 cargo test` in `backend/`.

Rust Analyzer runs `cargo check` with the default features in a separate target directory.
This avoids waiting on terminal builds but uses extra disk space. For chat work, set
`rust-analyzer.cargo.features` to `["matrix"]` in VS Code and run targeted tests with
`cargo test --features matrix chat::` in `backend/`.

Start the two development servers in separate terminals:

```bash
cd backend && cargo run --features "$RAVE_FEATURES" --bin rav-email-server
cd frontend && bun run dev
```

Open `http://localhost:3000` and sign in as `alice@example.com` with password
`rave-development`. This development-only account and Dovecot are reachable only inside the
Compose network. The frontend proxies API and WebSocket requests to the backend on port 3001.

To try [chat](chat.md), add `compose.chat.yml` and rebuild the container, then open **Settings → Chat** and enable the internal account.
The dev container runs Matrix without federation or third-party bridges. Its database and
registration secrets persist in Compose volumes.

The Android app still needs a host or separate container with JDK 17 and Android SDK platform 36;
see [`android/README.md`](../android/README.md).

### Debugging in VS Code

Open the repository root and keep `bun run dev` running in `frontend/`. Select a configuration
in **Run and Debug** and press **F5**. The browser configurations require Chrome on the host.
The dev container installs CodeLLDB for Rust debugging. F5 builds the backend with full debug
information so you can inspect variables. Switching between F5 and terminal builds can trigger
a rebuild because the debug settings differ.

| Configuration | What to do with the backend |
|---|---|
| Rave frontend (Chrome) | Keep the backend running. VS Code opens Chrome at `/mail`. |
| Rave backend (Rust) | Stop any server on port 3001. VS Code builds and launches the backend. |
| Rave both | Stop any server on port 3001. VS Code launches the backend and Chrome together. |

## Build and test

See the [Rave architecture overview](architecture.md) for the system diagram, mail flow and deployment layouts.

```bash
cd frontend && bun install && bun run build      # or: bun run dev (hot reload)
cd backend && cargo build --release
STATIC_DIR=../frontend/out IMAP_HOST=mail.example.com SMTP_HOST=mail.example.com \
  ./target/release/rav-email-server

cd frontend && bunx vitest run && bun run lint   # tests and lint
cd backend && cargo test && cargo clippy -- -D warnings
```

Rust (Axum, Tokio, async-imap, Lettre, Tantivy, SQLite) behind a Next.js 16 / React 19 frontend;
one binary serves both. Contributions are welcome: fork, branch, and open a pull request against
`develop` (the next release is built there; `main` holds what is released). For anything larger than a fix, a short post in
[Discussions](https://github.com/henrikekblad/rave/discussions) (Ideas) first lets us agree on the
approach before you spend a day on it.

Using an AI assistant is fine; you own and have tested what you send. Leave tool attribution out
of commits and pull requests: no `Co-Authored-By:` trailers for AI tools and no "Generated with …"
lines. Commit messages say what changed and why, in English.

The Android app lives in [`android/`](../android/README.md) (Kotlin, built with Gradle); its
server side is described in [android.md](android.md). Translations: [translating.md](translating.md).

### What CI checks

[ci.yml](../.github/workflows/ci.yml) runs on every pull request and every push to develop:

- **Backend, all features**: `cargo clippy --all-targets --all-features -- -D warnings` and
  `cargo test --all-features` (chat, OCR with a real Tesseract, HEIC, the TypeScript export):
  what the image and the release tarballs ship is what is linted and tested. It then empties
  `frontend/src/types/generated/`, runs the `export_bindings_` tests again and fails if the
  result differs from what is committed (a changed, new or no longer exported type). To fix it
  in `backend/`: `rm ../frontend/src/types/generated/*.ts; cargo test --all-features
  export_bindings_`, then commit the directory.
- **Backend, default features**: clippy and the tests without chat and OCR (what an LXC install
  without chat runs, and the `cfg(not(feature = ...))` code the job above never compiles), and
  clippy with no features at all. It runs beside the longer job, so it adds no wall time.
- **Backend, OCR on arm64**: the OCR tests and the worker on the image's other architecture.
- **Frontend**: type check (`tsc --noEmit`), ESLint, the unit tests and the static build.
- **Deploy scripts**: `bash -n` and shellcheck, the LXC and stack update tests, the CasaOS and
  umbrelOS compose files against their source (`scripts/app-stores.sh --check`), and
  `scripts/pins.sh`: every install (stack, AIO, LXC, demo, CasaOS, umbrelOS, the Unraid hints,
  docs and test providers) uses the third-party versions in
  [`deploy/pins.env`](../deploy/pins.env) (Dovecot with its digest, Continuwuity, the mautrix
  bridges, Rspamd and its Redis, Gotenberg, Tika). A version bump goes to `deploy/pins.env` and
  to each file it lists; run `scripts/pins.sh` before committing. ArtCraft's pins live in
  `deploy/office/Dockerfile` and `deploy/lxc/test.sh` checks rave-admin's against them.
- **Docker image**: on a pull request for amd64 only, and only when it changes what goes into
  the image (the Dockerfile and what it copies: `backend/`, `frontend/`, `deploy/office/`,
  `deploy/ffmpeg/`, the Tesseract scripts) or ci.yml itself. A push to develop builds both
  architectures and pushes a candidate ([below](#release-artifacts)). The backend's dependencies
  are compiled in a layer of their own, kept in GitHub's build cache: it is built from the
  workspace's manifests and `Cargo.lock` with the server's version set to 0.0.0, so a change to a
  dependency or a manifest rebuilds it but a release bump does not.
- **Workflows**: actionlint, when a pull request changes one.

## Backend layout

`backend/` is a Cargo workspace. The server, `rav-email-server` (the binary, the root package in
`backend/Cargo.toml`, `backend/src/`), uses crates split out of it in `backend/crates/`, so a
change to one of them rebuilds only that crate and the server, they build in parallel with the
rest, and no single `rustc` holds all the code at once:

| Crate | What | The server's paths |
|---|---|---|
| `rave-decode` (`crates/decode`) | The OCR worker's decoders and the `ocr-worker` process (with the 2D barcodes of boarding passes and tickets, `ocr::barcode`), the attachment text readers (PDF text layers, Office, OpenDocument, RTF), the picture edits of Files, the MIME helpers | `crate::ocr::{pdf, heif, worker, …}`, `crate::search::builtin`, `crate::search::mime`, `crate::files::image_edit` |
| `rave-sieve` (`crates/sieve`) | Filter rule types, the Sieve script parser, editor and generator, IMAP modified UTF-7, tag keywords | `crate::db::filters::{FilterRule, …}`, `crate::sieve::script`, `crate::imap_utf7`, `crate::tag_keywords` |
| `rave-doc-fields` (`crates/doc-fields`) | Dates and payment details read from documents' text and QR codes | `crate::files::docs::date`, `crate::files::docs::payment`, `crate::files::docs::store::parse_decimal` |
| `rave-db` (`crates/db`) | The per-user and server SQLite databases: the pool, the queries, the migrations (`crates/db/migrations/`, `crates/db/migrations_server/`), and the small rules the queries share with the rest of the server (folder kinds, token scopes, the shared-mailbox registry, signature sanitising, usage counters, what a Google grant holds, Trash or Junk with dropping what went from the cache, whether a sharing owner is still active or on a custom server (`sharing`)) | `crate::files::sharing::{owner_active, on_custom_server}`, `crate::db::*` (the tag jobs' table too; the server's `db::tag_jobs` passes its reads of whole rows the bulk jobs' undo), `crate::auth::user_data`, `crate::calendar::google::{Features, Extra, Grant}`, `crate::auto_empty::{Kind, forget}`, `crate::folder_kind`, `crate::users::{flags, gate}`, `crate::shared_mailbox::names`, `crate::internal_stats` |
| `rave-text` (`crates/text`) | The plain text of mail bodies: message snippets, HTML made plain (used by `rave-decode` and `rave-db`) | `crate::snippet` |
| `rave-smime` (`crates/smime`) | S/MIME in received mail: which messages are S/MIME, signatures checked (OpenSSL) against the system's roots and Mozilla's email roots (`roots/mozilla-email.pem`, made by `roots/generate.py` from a pinned NSS `certdata.txt`, MPL 2.0), the content of opaque signed mail, an encrypted message's envelope as DER for the browser | `crate::smime` and `routes::smime` use it |
| `rave-calendar` (`crates/calendar`) | The calendar without the server around it: iCalendar read and edited, time zones, `.ics` files and subscribed feeds, CalDAV objects to and from Rave's events, the calendar tables with recurrence and RDATE expansion, the fetch error codes, the event colours, what a guest or a shared calendar's member sees of an event, other calendars' events read through the `remote_events` view (`store`), the free time between events (`free_time`), and why a fetch or a change failed (`fail`) | `crate::calendar::{ical_edit, tz, ics, feed, safe_link}`, `crate::caldav_server::ical_map`, `crate::db::{calendar, calendar_series, calendars}`, `crate::calendar::http::codes`, `crate::calendar::store`, `crate::mcp::free_time`, `crate::calendar::sharing::{Role, SharedInfo}`, `crate::calendar::scheduling::own::GuestView`, `crate::calendar::http::FetchFail`, `crate::calendar::caldav_accounts::edit::EditError`, `crate::calendar::reminders::DueReminder` |
| `rave-chat` (`crates/chat`) | Chat, with all of matrix-sdk (feature `matrix`): the clients (`manager`: one per user and account, their sync, the events they hand on, push and webhooks), external accounts, rooms removed without sync saying so, the rooms' kept newest pages, filling the chat search index, rooms and what the chat list shows of them, bridge special messages, contact names for numbers, notification levels and snoozes, personal history removal, media and the media cache, large uploads and files not kept, the bridges' provisioning API and internal mode, device verification, sync supervision, slow-request timing, the chat routes' handlers (`routes`) and rooms for the server's own code (`handle`); without `matrix` only plain types (`ChatPerson`, `ChatDoc`, `ChatMeta`, the board room type and limit, `list_thumbnail`) | `crate::matrix::*` (everything but `host`, `boards`, `board_*`, `chat_search` and the server's `media`, `timing`, `init`), `crate::contacts::chat_suggest::ChatPerson`, `crate::tasks::shared::{ROOM_TYPE, MAX_SHARED_BOARDS}`, `crate::search::chat::{ChatDoc, Removal, list_thumbnail}`, `crate::webhooks::ChatMeta`, `crate::web_push::{ChatPush, ChatSource}`, `crate::unread_badge::ChatBadgeRoom`, `crate::realtime::events::ChatTypingUser` (rave-core's, re-exported), `crate::users::shutdown::CHAT_OWNER_FILE` |
| `rave-files` (`crates/files`) | Files without the server around it: the rows and the content-addressed blob store, names and kinds, retention and the retention lock's rules, maintenance and the export manifest, ingest, scan folders, people outside the server, the rows of *Make scans searchable*, the document fields' rows and rules with the payment details kept per file, the import jobs' tables, the zip archives' limits (`archive`), why a mail attachment or a file may be dangerous (`attachment_risk`), and WebDAV's paths, XML, locks and ownCloud properties | `crate::messages::attachment_risk`, `crate::files_import::takeout::{directory_of, MAX_*}`, `crate::files::{db, store, names, kinds, retention, retention_lock, marker, blank, ingest, scan_folders, external, maintain, export_manifest}`, `crate::files::searchable` (its rows), `crate::files::docs::{store, rules, payment::apply, payment::found, Doc}`, `crate::files_import::db`, `crate::webdav::{path, xml, locks, oc, scratch}`, `crate::dav::escape` |
| `rave-contacts` (`crates/contacts`) | Contacts without the server around them: what Rave reads of a vCard and its surgical edits, contacts as CSV, what is kept of the address books' cards and the contacts made from them, likely duplicates, merges with the merge log and undo, contacts of different books linked as one person, links that fill in both books or move into one, people in chats who look like a contact, and the dispatch of writes to a contact's book (`books::Books`, which writes through rave-sync's `GoogleBooks` and `DavBooks`) | `crate::contacts::{vcard, csv, duplicates, merge, people, book_merge, chat_suggest}`, `crate::contacts::address_books` (but the sync and the CardDAV writes: see `rave-sync`), `crate::contacts::books` (but `global`), `crate::routes::contact_groups` (the contact groups' routes, which need only the session, the user's database and `AppError`) |
| `rave-mail` (`crates/mail`) | The mail protocols without the server around them: the IMAP client for the user's mailbox (its sessions per login, the connection with TLS and SSO login, FETCH answers parsed, COPYUID), the SMTP client and the message types, the ManageSieve client, the transport built once at start (TLS connectors, connect addresses), other accounts' IMAP servers under the admin's policy with a byte budget, Gmail's labels and categories, delivery over LMTP, import plans and autoconfig, the fetch errors and their codes, which addresses a server may connect to, a host's registrable domain (`domain`), `TLS_CA_CERT_PATH`, the split inbox's header facts, the header lines on fetched mail, how a connection failed, and the mock IMAP and SMTP clients (`test-support`) | `crate::imap::*`, `crate::smtp::{client, error, types, provider_smtp}`, `crate::sieve::client` (as `rave_mail::managesieve`), `crate::mail_transport::{MailTransport, TransportSettings}`, `crate::fetch::{remote, guard, gmail, lmtp, import_plan, autoconfig, FetchError, codes, is_lockout, is_throttled}`, the header helpers in `crate::fetch::{deliver, source, matching}`, `crate::net_guard`, `crate::smtp::identity::registrable_domain`, `crate::extra_ca`, `crate::inbox_tabs::signals`, `crate::error::{ConnectError, describe_io, mentions_quota}`, `crate::auth::oidc::{MailEndpoint, MailOAuthError}` |
| `rave-images` (`crates/images`) | Images from outside the mailbox: the privacy image proxy for remote images in mail (`image_proxy`: the rewritten HTML with signed `/api/img/...` URLs and no tracking pixels, the per-user cache with its prune, prefetching new mail's images, the guarded fetch on public addresses that sender images and Google contacts' photos use), sender images (`avatars`: BIMI with its SVG rebuilt from an allow-list, Gravatar/Libravatar, website icons, cached per user and limited per user and domain) and the user's choice of what loads by itself (`remote_images`: proxy, known senders, never, the allow list). No host: `main` builds the proxy with rave-db's deleted users' gate and installs it (`IMAGE_PROXY_ENABLED`) and the sender images' service (`AVATARS_ENABLED`); the routes (`routes::image_proxy`, `avatars`, `remote_images`) stay in the server. A proxy or service for one test thread and the fake network are `test-support` | `crate::image_proxy`, `crate::avatars`, `crate::remote_images` |
| `rave-tasks` (`crates/tasks`) | Tasks without the server around them: VTODOs read and written, the task lists and tasks with the three-way merge, boards with their columns and card order, labels and milestones, links between cards, the shared boards' projection of their rooms and their outbox, comments, what others changed on a board since the user looked, the bundled pushes of a board's changes, the activity log's entries, the notes for task webhooks, and creating, changing, moving and deleting a task in whichever kind of list it is (synced lists written through rave-sync's `CalDavTasks` and `GoogleTasksApi`), and what Settings shows of a Google account's tasks and switches (`GoogleTasksView`, `GoogleSwitch`, at `rave_boards::host`) | `crate::tasks::*` (but `caldav`, `google`: see `rave-sync`; `ops`: see `rave-boards`) |
| `rave-itinerary` (`crates/itinerary`) | Bookings from mail without schema.org data (#272), written from the public specifications only: IATA boarding passes (BCBP, Resolution 792) with the flight's year from the date of issue or the mail's date, the UIC 918.3 rail ticket container (records, `U_HEAD`, the `U_TLAY` layout as text; FCB not decoded yet), Apple Wallet passes (`pass.json`: BCBP barcode, semantic tags, primary fields), the per-sender rules in TOML (`rules/*.toml`, examples for made-up senders in `rules/examples/` with their mails in `fixtures/`), what a decoded barcode is, and merging the same booking from several sources, all behind one entry point (`rave_itinerary::bookings`; the schema.org reader, still in the server, hands its bookings in). No pixels: barcodes are found in pictures and PDF pages by `rave-decode`'s `ocr::barcode` in the OCR worker | `crate::bookings::itinerary` maps its `Booking` 1:1 to `bookings::Booking` |
| `rave-core` (`crates/core`) | What the routes have in common, so that routes can live in crates of their own: the API's error (`AppError`, its JSON envelope and status, the error codes, the answers of `DbError`, `FetchError` and IMAP errors), the signed-in session a route takes (`Extension<SessionState>`: `AccountSession`, `AuthMethod`, `ServerEndpoint`, an agent's `AgentAccess`), the CSRF check, route registration with the demo's rules (`Routes`, `Demo`, `RouteRule`, `Routes::authed`) and the route-table probes (`test-support`); the configuration (`AppConfig` and `DemoConfig`, read from the environment at start; `AppConfig::test_defaults` under `test-support`) with what it checks settings against (the demo's frame ancestors, chat settings and example accounts in `demo`, the PGP key servers in `pgp_keyserver`) and the Files stores' `Dirs` for it; the folder ids the web sees (`folder_cipher`); stored secrets sealed with a key per purpose (`secret_box`), the server's key files (`key_file`), free disk space and the clock (`disk`); who a request comes from behind `TRUSTED_PROXIES`, whether its cookies are Secure, and the per-address rate limits keyed by it (`client_ip`, `rate_limits`); app tokens and OAuth access tokens checked (`app_tokens`) and an AI agent's reach into shared mailboxes read for a tool call (`agents`); the guarded HTTP client for URLs users type (`http`: calendar sources, OIDC, webhooks, imports); the link proxy's signed links (`link_proxy`); the real-time event bus and its events (`events`, with shared-mailbox presence and chat typing; `EventBus::with_observer` is how Web Push sees them, set where `main` creates the bus); the users' push language, cached (`lang`); the server's version for User-Agents (`version`, installed by `hosts::install_all`) | `crate::error::*`, `crate::secret_box`, `crate::link_proxy` (with its key files), `crate::body_cache::{free_bytes, now}`, `crate::client_ip`, `crate::routes::RateLimits`, `crate::auth::app_tokens`, `crate::mcp::oauth::ACCESS_PREFIX`, `crate::shared_mailbox::agents::load`, `crate::calendar::http`, `crate::realtime::events`, `crate::shared_mailbox::presence::{Present, State}`, `crate::push_text::{lang_for, forget, supported}`, `crate::ocr::langs::meta_key`, the types of `crate::auth::session` (not `SessionStore`), `crate::auth::csrf`, `crate::routes::{Routes, Demo}`, `crate::config`, `crate::pgp_keyserver`, `crate::folder_cipher`, `crate::demo::{DemoAccount, frame_ancestors}`, `crate::demo::{Class, RouteRule}`, `crate::shared_mailbox::agents::AgentAccess`, `crate::test_support::probe` |
| `rave-prefs` (`crates/prefs`) | The routes of a user's settings and saved things, which need only the session, the user's database and `AppError`: the vacation reply, notification preferences, recent and saved searches, templates, PDF signatures, relay senders, the calendar's stickers (feature `stickers`, which the server's turns on) | `crate::routes::{vacation, notification_preferences, recent_searches, saved_searches, templates, pdf_signatures, relay_senders, stickers}` |
| `rave-pgp` (`crates/pgp`) | PGP's routes: the user's keys, a recipient's key from their domain's Web Key Directory and from the key servers `PGP_KEYSERVERS` names (its module `pgp`, the routes module as it was) | `crate::routes::pgp` |
| `rave-identities` (`crates/identities`) | The sender identities' routes (`/api/identities`); what they need of the server goes through `host::IdentitiesHost` (the identities' own outgoing servers, the inbox's classification by account and its backfill), which `hosts::install_all` installs (`routes::identity_smtp::IdentitiesHost`) | `crate::routes::identities` |
| `rave-boards` (`crates/boards`) | The tasks' and boards' operations as the web and agents use them, with the API's errors (`ops`), the routes below `/api/tasks` (`web`: tasks, labels and links, comments, what was seen, shared boards), and with chat (feature `matrix`, which the server's turns on) the board rooms: waking the workers, power levels, making a room and reading its state (`rooms`), the cards' comment threads (`threads`), a board's activity log (`activity`) and the board worker (`worker`: one per chat client, started by the server's `ChatHost::spawn_boards`; the rooms' live events into the projection, sending the outbox, the comments' counts, the users' notifications in Rave and by push through rave-push, the bundles of a board's changes). What it needs of the server goes through `host::BoardsHost`, installed by `hosts::install_all` (`tasks::BoardsHost`): who may read a mail folder, Google Tasks, the event bus (`BoardUpdate` `seen`), the chat routes' slow-request log | `crate::tasks::ops`, `crate::routes::{tasks, task_marks, task_comments, task_seen, boards}`, `crate::matrix::boards::{spawn, rooms_changed}` (the worker and the rooms' wake-up, for `ChatHost`), `crate::tasks::google::GoogleTasksView`; the server's `matrix::board_activity`, `matrix::board_comments` and `matrix::board_digest` are gone (only the crate uses them) |
| `rave-fetch` (`crates/fetch`) | Other accounts without the server around them: the service with its stored secrets and OAuth states, the fetch runs and their workers (IDLE, polling, backoff), the ledger, delivery over LMTP or IMAP APPEND, the Rspamd scan, cleanup and deletions at the source (`cleanup`, `mirror`), read, starred and answered sent back (`flags`), spam reported back, matching fetched mail to its account (`source`, `matching`), "Import the whole account" (Gmail and other IMAP servers) with the removal of its originals at the source, the mail import from files (Google Takeout, mbox, Outlook .pst) with its resumable uploads, OAuth sign-in (Google, Microsoft), the Activity log (`activity_log`: its entries, kinds and recording, which the server's calendar, Files and sign-ins write with too) and the in-memory remote server for tests (`fake`, `test-support`). What it needs of the server goes through `host::FetchHost`, which `main` installs before `fetch::init` (`fetch::Host`): the login the background watch keeps, and waking the user's sync after a delivery | `crate::fetch::*` (the server's `fetch` is the re-export and `Host`), `crate::activity_log` |
| `rave-search` (`crates/search`) | Search and the readers behind it: the per-user Tantivy indexes of mail (`engine`, with the attachments' fields and the mailbox rebuild), chat (`chat`), Files (`files`) and the notebook (`notebook_index`), the snippets' highlighting, an attachment's text through Rave's readers and the worker (`builtin`, `extract`, `attachments`), the OCR (`ocr`: the worker's limits and slots, its languages per user, feature `ocr`; HEIC/HEIF with `heic`), the worker's renders and video frames (`ocr::render`, `ocr::video`), videos made playable (`video_transcode`), Office previews through a converter (`office_preview`), chat search (`chat_search`, feature `matrix`) and per-user slots for slow work (`user_slots`); its test helpers (fake readers, the PDF worker, test clips) are `test-support`. The mail search (`search::mail`, which reads the mail core) and what keeps the notebook's index in step with its database (`notebook::index::{sync, changed}`) stay in the server | `crate::search::{engine, chat, files, extract, builtin, attachments, highlight, rebuild}`, `crate::ocr`, `crate::video_transcode`, `crate::office_preview`, `crate::notebook::index`, `crate::files::mail_thumbs::UserGate`, `crate::matrix::chat_search` |
| `rave-app` (`crates/app`) | The shared services as the crates take them (`Services`): the part of the server's `AppServices` whose types live in crates (configuration, mail transport and clients, HTTP client, search engine, event bus, databases, other accounts, Office previews, the link proxy's secret), the outbox worker's bell (`OutboxBell`: crates that queue mail wake the user's worker) and the users' mail logins (`MailLogins`: the sessions signed in, the kept login, an app password's session, for mail sent for a booking page's owner or a CalDAV client's meeting; the server's `ServerLogins` over its session store and MCP state), from the request's extensions like `AppServices` (rave-mcp's, rave-files-app's, rave-calendar-app's and rave-notebook's code takes it; server code passes `AppServices::base()`). The server keeps the rest in `AppServices` (sessions, the IDLE, sync and outbox workers, MFA, drafts' locks, the administrators' state, MCP); `AppServices::from_extensions` builds the whole for the server's MCP tools | – |
| `rave-mcp` (`crates/mcp`) | The MCP server for AI agents: `POST /api/mcp` (JSON-RPC, the origin check, the token's checks), the per-token limits (`McpState`, `McpLimits`), the one place every tool call goes through (`run_checked`: call limit, scope, offered, suspension, send limits, kept login, shared-mailbox reach, the audit log), `GET /api/mcp/audit`, OAuth for MCP clients (`oauth`), the tool registry (`tools`: `ORDER`, `all()`, the untrusted-data wrapper, `answer`/`outcome`) and the tools of the domains in crates (tasks and boards, comments, labels and milestones, contacts, Files, notes through rave-notebook, chat with feature `matrix`, keyboard shortcuts, calendars and events through rave-calendar-app). The server's tools (mail with `respond_to_invitation`, and for now settings) stay in `src/mcp/tools/` and are registered with `tools::install_server_tools`; the server's side goes through `host::McpHost` (the background watch's logins, consent re-authentication, new-connection notices), both installed by `hosts::install_all`. `McpState` has no `Default`: it is built with the kept logins (`mcp::kept_logins()`) | `crate::mcp`, `crate::mcp::{oauth, tools}` |
| `rave-sync` (`crates/sync`) | Calendars, address books and task lists at other servers: WebDAV for the CalDAV and CardDAV clients (`dav`: credentials pinned to the account's origins, Basic and Digest, the XML; `dav::collection`: listings, sync-collection, multigets, conditional writes), CalDAV (`calendar::caldav`: discovery, a calendar's objects), the CalDAV accounts with their scheduler, sync and limits (`calendar::caldav_accounts`) and changes to their events (`caldav_accounts::edit`), ICS subscriptions with their scheduler (`calendar::subscriptions`), Google accounts (`calendar::google`: OAuth with the refresh tokens sealed by `google_token.key`, their calendars' sync, recurring series and what is kept when a feature is turned off), Microsoft calendars through Graph (`calendar::graph`, `calendar::graph_accounts`, with the fetch accounts' tokens from rave-fetch), a calendar account's refusals as API errors (`calendar::errors`: read-only, CalDAV writes), CardDAV (`contacts::carddav`), an account's address books, their sync and the contacts made from them (`contacts::address_books`; the accounts are rave-contacts' `DavBooks`), Google Contacts with their photos through the image proxy (`contacts::google`, rave-contacts' `GoogleBooks`), the writes to a contact's book with the services set up (`contacts::books::global`), the contact form's and agents' saves and deletes (`contacts::write`) and the Contacts list and autocomplete (`contacts::lookup`), CalDAV and Google task lists (`tasks::caldav`, `tasks::google`; rave-tasks' `CalDavTasks` and `GoogleTasksApi`, and rave-boards' `GoogleSwitch`), installed by `tasks::install_backends` from the server's `hosts::install_all`, and the routes of subscriptions, CalDAV accounts and Microsoft calendars (`web`). `main` starts the four services (`subscriptions::init`, `caldav_accounts::init`, `google::init`, `graph_accounts::init` after `fetch::init`; not in demo mode). Its test helpers for the server (`GoogleCalendar::for_tests`, `api_error::DISABLED_ANSWER`) are `test-support`. Google's OAuth callback (`routes::google_calendar`) stays in the server: it shares the fetch accounts' sign-in | `crate::dav`, `crate::calendar::{caldav_accounts, subscriptions, google, graph_accounts}`, `crate::calendar::errors::{read_only, caldav_service, caldav_refusal}`, `crate::contacts::{address_books, books, google, write, lookup}`, `crate::tasks::{google, install_backends}`, `crate::routes::{calendar_subscriptions, calendar_caldav, calendar_graph}` |
| `rave-push` (`crates/push`) | Push notifications: Web Push (`web_push`: the VAPID key, RFC 8291 encryption, the subscriptions and the Android app's devices, what each event on the bus is pushed as, the kinds' switches and Do not disturb, badge pushes, reminders, board and account notices), the push relay for the Android app (`native_push`, `NATIVE_PUSH_RELAY`), pictures in notifications (`push_images`: signed paths, `GET /api/push/img/{token}`, made small once per picture), the pushes' texts per interface language (`push_text`, the catalogs `push_text/<lang>.json` built in) and why a webhook was turned off (`reasons`). The server's side through `host::PushHost` (`unread_badge::PushHost`, installed by `hosts::install_all`: a sender's contact photo, the badge's unread count); `main` starts it (`push_images::init`, `web_push::init`) and makes Web Push the event bus's observer; contact photos and chat pictures come from rave-contacts and rave-chat (feature `matrix`) directly. The routes (`routes::push`, `routes::push_actions`) stay in the server | `crate::web_push`, `crate::native_push`, `crate::push_images`, `crate::push_text`, `crate::webhooks::reasons` |
| `rave-files-app` (`crates/files-app`) | Files as the application has it, over rave-files: the placement checks (`FILES_DIR`) and the hourly sweep, a user's files as the web, WebDAV and agents change and find them (`files::ops`, taking rave-app's `Services`; the server passes `AppServices::base()`), sharing with public links and other users and the views of it (`files::sharing`, `files::share_views`), the passwords' checks, thumbnails and the mail attachments' (`files::thumbs`, `files::mail_thumbs`), the text for the Files search and the page counts (`files::text`, `files::pages`), *Make scans searchable* and its jobs (`files::searchable`, `files::searchable_job`), the document rules' run and the payment details read (`files::docs::{auto, payment::run}`), the external people's digest, `files-move` (`files::relocate`), the imports into Files (`files_import`: Google Drive, Takeout, Paperless-ngx; the jobs resume after a restart), Immich (`immich`) the handlers of `/dav/files/` (`webdav::files`, which the server's `/dav` dispatcher calls once the app password is checked), and the Files routes (`web`: `/api/files` with its previews, versions, trash, tags and uploads, chat files, document fields, Immich, imports, retention, searchable jobs, sharing and public links with `public_layer`, a file's text, Files' video conversions, and the previews' answers mail, chat and notes share, `web::preview`). `main` starts it as before (`files::spawn_sweep`, `files::sharing::spawn_prune`, `files::text::spawn`, `files_import::spawn_resume`, `files::docs::auto::init`, `files::searchable::init`, `files::searchable_job::init`, `immich::init`, `files_import::paperless_api::init`). The routes reach the server through `host::FilesHost` (`files::FilesHost`, installed by `hosts::install_all`: `messages::may_read` for the mail attachments listed, the administrators' re-authentication for a shorter retention, a chat message's file). Saving from mail (`routes::files_save`: it fetches from IMAP and the image proxy), the administrators' retention routes (`routes::files_retention_admin`) and the routes of people outside Rave (`files_external`, `files_guest`, `files_external_digest`) stay in the server. Its test timings and hooks, the faked PDF worker (`files::thumbs::test_support`), the Immich stand-in (`immich::test_support`), chat clients as if running (`web::files_chat::test_support`) and the route table's probes are `test-support`; feature `matrix` (chat video posters' keys, chat files) | `crate::files::*` (but `filter_save`), `crate::files_import`, `crate::immich`, `crate::routes::{files, files_chat, files_docs, files_immich, files_import, files_retention, files_searchable, files_share, files_text}`, `crate::routes::video_preview::{file, file_of}` |
| `rave-calendar-app` (`crates/calendar-app`) | The calendar as a feature: writing an event wherever its calendar is (`calendar::events`: Rave's own calendars, a calendar another user shares, Google, Microsoft and CalDAV; the agents' check before an answer goes by mail, `MailGate`), the guests' invitations (`calendar::scheduling`: planned from the change, queued in the outbox with their limits, held for the next sign-in without a login, deferred, withdrawn, the answers that come back by mail and SCHEDULE-STATUS), invitations in mail (`calendar::invite`), calendars shared between users (`calendar::sharing`, with the lookups' misses in rave-core), free/busy (`calendar::freebusy`), reminders pushed through rave-push (`calendar::reminders::spawn`), the refusals as API errors (`calendar::errors`), the routes of `/api/calendar` (`web::calendar`), booking pages and calendar share links (`booking`: pages, slots, bookings, their mails and limits, the hourly expiry of unconfirmed bookings, `booking::sweep::spawn`, started by `main`; routes `web::booking`, whose public side the server layers with Files' public headers), meeting polls (`polls`: proposed times, answers, picking the time as an event with its guests invited through `booking::mail`, holds in voters' calendars, and the sweep of reminders, deadlines and old polls, `polls::sweep::spawn`, started by `main`; routes `web::polls`, the public side layered as booking's), the texts of the mails to bookers, guests and poll participants in their language (`mail_text`: the catalogs `mail_text/<lang>.json` built in, as rave-push's `push_text`; the language the page sent, kept with the booking or participant, else the owner's from rave-core's `lang`) and the CalDAV server (`caldav_server`: principals, calendars, objects, sync, free/busy, scheduling of what a client writes; the server's `/dav` dispatcher (`webdav`) checks the app password and calls `caldav_server::handle`, `/.well-known/caldav` stays in `build_router`, the CardDAV server takes its address-book home from `caldav_server::addressbook_home_href`). Its feature functions take `rave_app::Services` (the server passes `AppServices::base()`); mail it queues rings the user's outbox worker through `Services::outbox` (the server's `OutboxWorkerManager`, layered in `build_router` as `rave_app::OutboxBell`), and an answer mailed to the organizer of a CalDAV event goes through `host::CalendarHost` (`calendar::host::CalendarHost`: `messages::invite::mail_reply`), installed by `hosts::install_all`; mail for a booking page's owner and a CalDAV client's meeting takes the login from `Services::logins` (`rave_app::MailLogins`). `main` keeps its starts (`scheduling::configure`, `scheduling::shared::set_env`, `reminders::spawn`); held invitations still go out at the next sign-in (`routes::auth` calls `held::settle_soon`). Its MCP tools (`list_events`, `find_free_time`, `list_calendars`, `create_event`, `update_event`, `delete_event`) are rave-mcp's; `respond_to_invitation` stays in the server (it may answer an invitation mail) | `crate::calendar::{events, scheduling, sharing, invite, reminders, freebusy, errors, notify, prune_changes}`, `crate::booking`, `crate::caldav_server`, `crate::routes::{calendar, booking}`, `crate::carddav_server::home_for` (now `caldav_server::addressbook_home_href`), `routes::oidc::public_url` (now `AppConfig::public_url`), `crate::messages::invite::MailGate`, `crate::caldav_server::sched::record_status` (now `scheduling::held::{record_status, with_status}`), `crate::sharing::lookup_misses` (rave-core) |
| `rave-notebook` (`crates/notebook`) | Notes: each user's notebook (`notebook`: the notes' rows in the user's database (migration V152), links and backlinks, the HTML a body may hold (`sanitize`), HTML to Markdown (`html_md`), Trilium's import in the background (`trilium`), a subtree as a zip of Markdown (`export`), a mail as a note and the Inbox (`capture`), the search index's upkeep (`index`, over rave-search's `notebook_index`), the notebook as the web and agents use it (`ops`, taking rave-app's `Services`; the server passes `AppServices::base()`) and the hourly sweep of leftovers, old revisions and the trash (`notebook::spawn_sweep`, started by `main` as before)) and its routes (`web::notebook`: `/api/notebook` with its switch `guard`; `web::notebook_capture`: the Inbox, a mail as a note, where a note's mail is now). Attachments are blobs of rave-files-app's store (the Files quota counts them); a mail captured from a folder is checked with rave-files-app's `host::may_read_mail` (the server's `FilesHost`), so the crate needs no host of its own. Its notes tools (`list_notes`, `search_notes`, `get_note`, `get_day_note`, `create_note`, `update_note`, `add_to_day_note`) are rave-mcp's. The route table's probe of `guard` is `test-support`; feature `ocr` only links the C++ runtime into its test binaries (build.rs) | `crate::notebook::*`, `crate::routes::{notebook, notebook_capture}` |

The server re-exports each module at its old path (`pub use rave_decode::ocr::pdf` and the like),
so the rest of its code does not know the difference: `src/db/mod.rs` is `pub use rave_db::*` plus
the calendar's tables (rave-calendar, with the iCalendar code that reads a series' RDATEs) and
the tables whose queries need the server's own code, which stay there (the tag and bulk jobs':
their undo reads the job plans). Fetching calendars (subscriptions, CalDAV accounts, Google,
Microsoft), the routes, the CalDAV server's handlers and store, sharing, scheduling, reminders and
free/busy stay in the server: they need its state, HTTP client or mail. The server does not
depend on matrix-sdk: what chat needs of it goes through `rave_chat::host::ChatHost`, a trait
object the server installs at start (`src/matrix/host.rs`): events to the bus (`ChatEvent`, the
`MailEvent`s of the same names), Web Push, webhooks, the Chat badge's count, the chat search
index (Tantivy, `search::chat`) and its file readers, the shared boards' worker, task removal, the
signed-in user and configuration of a chat request (`web::ChatUser`, `web::ChatConfig`) and how
a chat error answers (as the `AppError` of the same shape, `From<ChatError>`); secrets are sealed
with the server's `SecretBox` (`host::Sealer`) and external homeservers checked against its list
of private hosts (`host::AddressGuard`), both handed to `rave_chat::init` with the key file. The
server registers the chat routes (with the session check, CSRF and the demo's rules) and keeps
their contract docs; serving media, e-mails, avatars and video posters stays in its
`routes::chat_media`. Shared boards (`matrix::boards`, `board_*`) stay with the tasks and reach
their rooms through `rave_chat::handle::{RoomHandle, ClientHandle}`, which take IDs as strings and
events as JSON; chat search stays with the search engine (`matrix::chat_search`). Files' placement checks and sweep, sharing, thumbnails, the text for search, the OCR jobs, the document rules' run after a file's text is read, the importers' runs, the WebDAV handlers of `/dav/files/` and the routes (but saving from mail, the administrators' and external people's) are `rave-files-app`, and the MCP Files tools rave-mcp's; the `/dav` dispatcher and the filter action *Save attachments to Files* (`files::filter_save`) stay in the server (`store::Store::of` takes the configuration through `store::Dirs`, which rave-core implements for `AppConfig`). Notes (the notebook, its routes, Trilium's import, capture from mail, the sweep) are `rave-notebook`, and the MCP notes tools rave-mcp's. Of contacts, CardDAV (discovery, the sync, the writes, `contacts::carddav` and the `CalDavAccounts` side of `address_books`), Google's People API (`contacts::google`) and the contact form's and agents' writes and lookups (`write`, `lookup`) are `rave-sync`, and the MCP contact tools `rave-mcp`; the routes and the CardDAV server stay in the server: a write to a contact's book goes through `rave_contacts::books::{GoogleBooks, DavBooks}`, which rave-sync implements for `GoogleContacts` and `CalDavAccounts` (`contacts::books::global` hands in those that are set up), and a link's writes are tested in rave-sync against its fakes of both (`contacts/book_merge_tests.rs`). The mail protocols (`rave-mail`) get an SSO mailbox's XOAUTH2 token through `rave_mail::oauth::MailOAuth`, which `auth::oidc::init` installs, and their transport from `mail_transport::TransportSettings` (the server's `MailTransportExt::from_config`; its `smtp_login` checks custom servers with `smtp::identity`, and `fetch::net_policy` builds the other accounts' `NetPolicy`). Fetching itself (the runs and workers, the ledger, delivery, cleanup, mirror, flags, the imports and OAuth) and the Activity log are `rave-fetch`, which reaches the server through `host::FetchHost` (`fetch::Host`, installed by `hosts::install_all` before `fetch::init`: the background watch's login, and waking the user's sync after a delivery, as `realtime::background` or a running sync worker); the mail import's jobs read the tag jobs' table with no undo (their kind has none), the server's `db::tag_jobs` with the bulk jobs' `plan_undo`. Its tests run without the server, except the one that a delivery wakes the sync (`fetch/tests.rs`, with `fetch::Host` installed), which uses the crate's `fake` (`test-support`). The identities' outgoing servers, IDLE and the routes stay in the server. Of the tasks (`rave-tasks`), the web's and agents' operations (`tasks::ops`, which the server calls as before), the routes, the board rooms' helpers, threads and activity log, and the board worker with what it does live (`worker`: the event bus, Web Push through rave-push, the digests' bundles, sending to the room; the server's `ChatHost::spawn_boards` starts it through `matrix::boards::spawn`) are `rave-boards`, and the MCP tools rave-mcp's. rave-boards reaches the server through `host::BoardsHost` (`tasks::BoardsHost`: `messages::may_read`, Google Tasks switched on and off and its view, the event bus from the request's extensions, `matrix::timing::slow_requests` for the board routes, called through `rave_boards::host::slow_requests` so the route table's layers are unchanged). For the rest of the tasks: the crate writes synced lists through `rave_tasks::{CalDavTasks, GoogleTasksApi}`, which rave-sync implements for `CalDavAccounts` and `tasks::google::GoogleTasks` (the CalDAV and Google sync, `tasks::{caldav, google}`, are rave-sync's); the server installs both with `tasks::install_backends` (from `hosts::install_all`; `Backends::global` finds whichever is set up), tells the webhooks of a change through `hooks::set_toucher` (installed with them) and words a board's digest in the push's language through `digest::Words` (`push_text::Texts`); its tests run without either (`Backends { caldav: None, google: None }`), those against the CalDAV and Google fakes are rave-sync's (`tasks/caldav_tests.rs`, `google_tests.rs`), and the server keeps `tasks/tests.rs`. Of the routes, what they have in common is in `rave-core`: `AppError` with its `From` impls (`DbError`, `FetchError`; `ChatError` converts both ways in rave-chat's `error`), the session types the auth guard puts into the request, CSRF and `Routes` with the demo's declarations. `Routes::authed` checks the session with the server's `auth::middleware::auth_guard`, which `hosts::install_all` installs with `rave_core::routes::install_auth_guard` (`main` calls it at start, `routes::app_routes` before it builds the routes); the configuration (`AppConfig`, with the demo's and the key servers' parsers it checks settings with) and the folder ids (`folder_cipher`) are there too; so are the client address rule with the rate limits keyed by it (`client_ip`, `RateLimits`); the sessions' store, the sign-in and `AppServices` stay in the server. A routes module that needs no more than that moves into a crate as it is (`rave-prefs`, `rave-pgp`, the contact groups in `rave-contacts`; one that needs a few of the server's services takes them through a small host trait the server installs in `hosts::install_all`, as `rave-identities` and `rave-boards` do, following rave-chat's `WebHost`; its `lib.rs` names `rave_db` as `crate::db` and rave-core's modules as `crate::error`, `crate::routes` and `crate::auth::session`, so the module's code is unchanged); the server merges its `routes()` in `app_routes` as before and re-exports the module at its old path, and its route tests stay in `routes/tests/`. A new migration goes in `crates/db/migrations/` (the server database's in
`crates/db/migrations_server/`). What the crates need of the server stays in the server (routes,
sessions, the mail core): a crate never depends on the server. A crate has only
the dependencies and features it uses; the server's features `ocr`, `heic`, `matrix`, `stickers`
and `ts-export` turn on the crates' own. Dependencies used by more than one member are
`[workspace.dependencies]` in `backend/Cargo.toml`, profiles and `[patch]` stay there too. The
crates have the fixed version `0.0.0` (never published; a release bumps only the server).

`cargo build`, `cargo test` and `cargo clippy` in `backend/` take every member;
`cargo test -p rave-decode` (or `-p rave-sieve`, `-p rave-doc-fields`, `-p rave-db`, `-p rave-text`, `-p rave-smime`, `-p rave-calendar`, `-p rave-chat --features matrix`, `-p rave-files`, `-p rave-contacts`, `-p rave-mail`, `-p rave-tasks`, `-p rave-itinerary`, `-p rave-core`, `-p rave-prefs`, `-p rave-pgp`, `-p rave-identities`, `-p rave-boards --features matrix`, `-p rave-fetch`, `-p rave-images`, `-p rave-search`, `-p rave-push`, `-p rave-app`, `-p rave-mcp --features matrix`, `-p rave-sync`, `-p rave-files-app`, `-p rave-calendar-app`, `-p rave-notebook`) runs one
crate's tests without building the server. `cargo test --bins` runs only the server's: add `--lib`
for the crates'. A crate's test fixtures the server's tests use are behind its `test-support`
feature (the server's dev-dependency turns it on): rave-db's makes a new user database in tests a
copy of one migrated once per process, and has `pool::open_test_db` and the like. To split out
another crate, move leaf modules (few `use crate::` edges into the rest of the server), make what
the server uses `pub`, and re-export it at the old path (the `Dockerfile` finds the new crate's
manifest for its dependency layer by itself). A host trait the crate needs goes in `src/hosts.rs`
(AGENTS.md, "Host traits"). Before and after the move, compare `scripts/dev/spawn-inventory.py --by-fn` (where
background work is spawned) and `scripts/dev/startup-log.sh <release binary>` (the lines the
server logs at start): both must come out the same.

## Errors in database code

Queries return `rave_db::DbResult<T>`, a `Result<T, DbError>` (`crates/db/src/error.rs`). A
`rusqlite`, pool, `serde_json`, migration or I/O error converts with `?`; say what failed with
`.context("Failed to list folders")` (from `DbContext`), which keeps the logged text as it read
when these were strings. The variants are what callers tell apart: `NotFound`, `Conflict` and
`Invalid` carry a message for the user (a refusal: no such tag, the name is taken, a setting out
of range), `Unavailable` is the database that cannot be reached (pool, busy, the user's data being
removed, disk or permissions), `Corrupt` is data that does not read (a column of the wrong type,
bad JSON) and `Sql` is any other SQLite error, with `is_unique()`, `is_no_rows()` and
`is_missing_table()` to look at it: match on those, not on the error's text. In the server,
`AppError::from` answers a refusal with 404, 409 or 400 and its message, anything else as an
internal error (500, logged, never shown). `with_user_db` and `with_server_db` take a closure
whose error is anything `From<DbError>`; one still working in `String` says so
(`Ok::<_, String>(...)`), and `String: From<DbError>` lets those call converted queries. A
closure that only calls converted queries is `Ok::<_, DbError>(...)` (or `.map_err(|e: DbError| …)`
after it); it says `String` only when it also calls code that is not database code and answers
in strings (a job's own error, a search index). A limit that a caller answers in its own way (`codes::TOO_MANY_EVENTS`,
`codes::TOO_LARGE`, `api_codes::LIMIT`) is a `DbError::Conflict` carrying the code, matched with
`DbError::Conflict(m) if m == codes::TOO_LARGE`, never by the error's text. A route that
answered every database error with a 500 keeps doing so (`AppError::InternalError(e.to_string())`,
the tag and booking routes' `db_err`), and one that answered with a 400 keeps that too (the
templates' and saved searches' limits are `DbError::Conflict`, still answered
`AppError::BadRequest(e.to_string())`), so turning a closure's error into `DbError` does not turn
a refusal inside it into a 404 or 409. An error enum of its own keeps the `DbError` in its
database variant, not its text: rave-files' `FilesError::Db` and `DocError::Db` (both
`From<DbError>`, so `?` works), `IngestError::Internal` and the notebook's `NotebookError::Db`
(what is not the database, writing an export or the search index, is `NotebookError::Internal`).
rave-tasks' queries return `DbError`
too, and its operations' `TaskError` takes one with `From<DbError>`: not found and invalid keep
their meaning, `store::check_limits`' conflict (`store::is_limit`) is `TaskError::Limit`,
anything else `TaskError::Internal`. The scheduling's `Refusal` and the booking flow's `FlowError`
(both `Clone`, which `DbError` is not; the booking's mails answer in `FlowError` too) and the calendar sharing's `ShareError` (its CalDAV callers still hand it
strings) take a `DbError` as its text. Code that runs a job or talks to another server (the tag and bulk
jobs, a mail import, the Files searchable job, the notebook's Trilium import, the contacts' book
merge writing to Google or CardDAV) keeps a `String` for the job's own error and takes `DbError`
from the database part (`tag_jobs::db_call`, `searchable_job::db_call`, the Trilium jobs' rows). Validation
that is not database code may keep `String` too: the token scope lists (`token_scopes`) and the
calendar's repeat rule (`calendar_series::validate_rule`).

## Writing a backend test

Tests sit next to the code (`#[cfg(test)] mod tests`); the route tests, which go through the whole
router, are in `backend/src/routes/tests.rs` and a file per area in `backend/src/routes/tests/`.
Each test makes its own state, so the suite runs in parallel without locks:

- **A database:** `crate::db::pool::open_test_db()` is an in-memory user database with the full
  schema, a copy of one migrated once per test process (rave-db's `test-support`; the values the
  migrations make random, such as `sender_trust_version.db` and the default calendar's uid, are
  drawn again for every copy). `ServerDb::open_in_memory()` is the same for the server database.
  Write a migration test with `user_data::test_template::migrate_to(conn, version)` and the
  embedded list `test_template::MIGRATIONS`, never a list of files of your own.
- **The config:** `AppConfig::test_defaults()` is every setting at its default, as an install
  without environment variables has it (the Figment defaults `AppConfig::load` starts from).
  Change what the test is about on top: `AppConfig { files_enabled: true, ..AppConfig::test_defaults() }`.
  Never write out a whole `AppConfig`.
- **A route test:** `TestEnv::builder(login)` in `routes/tests.rs` makes a data and a static
  directory of the test's own (removed once the test and anything it started, such as a
  task still writing to the user's database, have let go of it), the config (the defaults with what the route
  tests are written against: an IMAP host, custom servers allowed, OCR and avatars off), the user
  signed in, their database provisioned, an in-memory server database, the services and the router:

  ```rust
  let t = TestEnv::builder("alice@example.com").files(true).build();
  t.db().execute("INSERT INTO …", [])?;                         // fixtures
  let (status, body) = t.json("POST", "/api/files/folders", Some(json!({ "name": "Docs" }))).await;
  let (bob, _bob_hash) = t.add_user("bob@example.com");        // a second user
  let (status, _) = t.json_as(&bob, "GET", "/api/files", None).await;
  ```

  The builder's options: `.config(|c| …)` for any setting, `.files(bool)`, `.ocr(bool)`,
  `.smtp_host()` (an SMTP server configured), `.imap(mock)` and `.smtp(mock)` for the mail
  servers, and `.data_dir(&dir)` when a fixture helper's caller keeps the directory. `t.raw`
  sends any body and returns the headers; `t.change_services(|s| …)` changes anything else in
  `AppServices` and rebuilds the router. `unique_login("name")` gives a login no other test has,
  for what the server keeps per user for the whole process (running imports). A file of route tests wraps it in
  its own `env()` with that area's fixtures (see `routes/tests/files.rs`). Tests that need no
  signed-in user (the static files, the login page) use `test_services`, whose data directory is
  still one per test.
- **Process-wide state:** keep it out of tests. Something the server keeps per process (a cache,
  the running jobs) is keyed so that two tests' users or databases never meet; when that is not
  possible, give each env a login of its own (as the notebook tests do) rather than a lock.
- **The tables that guard moves** (into crates, #241) fail when a route, a tool, a host or a
  feature goes missing on the way: `routes/tests/route_table.txt` (every route's methods,
  middleware, rate limit and demo rule), `route_table_external.txt` (what the listener of
  people outside Rave lets through) and `route_table_base_path.txt` (with BASE_PATH; every route
  is also checked below it as at the root), rewritten with
  `ROUTE_TABLE_UPDATE=1 cargo test --all-features route_table`; `mcp_tools.txt` (below, "Adding
  an MCP tool"); `hosts_are_installed` and `hosts::tests::every_host_is_listed` (every crate's
  host is installed by `hosts::install_all`); `crate_features_match` (a crate's `matrix`, `ocr`,
  `heic` and `stickers` follow the server's).
- **Speed:** the dev profile builds the password hash (`argon2`, `blake2`) with optimisation, so
  a test that signs in or sets a password takes milliseconds rather than seconds. A test that
  is slow for no reason of its own shows in
  `RUSTC_BOOTSTRAP=1 cargo test -- -Z unstable-options --report-time`.

## Adding an MCP tool

The tools AI agents use ([mcp.md](mcp.md)) live in a file per domain: in
`backend/crates/mcp/src/tools/` for domains in crates (`tasks.rs`, `board.rs`, `chat.rs`,
`files.rs`, `notebook.rs`, `shortcuts.rs`, ...), in `backend/src/mcp/tools/` for the server's (`mail_read.rs`,
`mail_draft.rs`, `mail_organize.rs`, `send.rs`, `events.rs`, `settings.rs`, ...).
`backend/crates/mcp/src/tools.rs` is the core every tool goes through: the registry and its
order, the limits, and the helpers for results (the server's `mcp/tools.rs` re-exports it and
holds `SERVER_TOOLS`). A new tool touches its domain's file and two lines in the registry:

1. **Definition and handler together.** In the domain's file, a `pub(super) const NAME: ToolDef`
   with the tool's name, title, scope, `needs_login` (true when it uses the mail server over
   IMAP; index, database and calendar tools don't), `read_only`, the description the agent reads,
   its JSON schema, and `run: run!(handler)`. The handler is
   `async fn handler(ctx: &ToolCtx, a: Args) -> Result<ToolOutput, ToolError>` with a
   `#[derive(Deserialize)] struct Args` for the arguments (`run!(handler, no_args)` for none).
   Then add `domain::NAME` to `TOOLS` in rave-mcp's `tools.rs` (or `SERVER_TOOLS` in the
   server's), and its name to rave-mcp's `ORDER`, where it should appear in `tools/list`. The
   server's tools get the request's `AppServices` in their `ToolCtx` (the server's `run!`).
2. **Scope.** Use an existing scope from `auth::app_tokens` when the tool fits one. A new scope
   goes in `MCP_SCOPES` and in Settings → Apps & access (`frontend/src/hooks/useAppTokens.ts` and `settings.agents.scopes`, with its translations), and is never ticked
   for existing tokens. `run_checked` in rave-mcp's `lib.rs` refuses a tool whose scope the token lacks
   and checks the mail login before the handler runs (every call counts against the rate limit);
   a tool that reaches other people (sends mail or a chat message, mails an event's guests) also
   goes in `open_world` in rave-mcp's `tools.rs` and under a send limit in `run_checked`.
3. **Call the feature module, not a route.** The handler calls the same function the web's route
   does (`crate::tasks`, `crate::filters`, `crate::tags`, `crate::outbox`, `crate::notebook`, ...)
   and turns its error into the agent's with `outcome(...)`. If that logic still sits in a route
   handler, move it into the feature module first (its own commit) and call it from both; see
   `tasks/ops.rs`, `messages.rs`, `drafts.rs`, `search/mail.rs` or `contacts/lookup.rs`. A
   helper the feature needs (an error mapper such as `calendar::errors`, a path check) moves
   with it, so the routes import from the feature and not the other way round. The shared
   services are `crate::app::AppServices`; the mail helpers (who may read or change a folder,
   the IMAP login, the cache and index, attachments, message types, invitations) are in
   `crate::messages`, sending in `crate::send`, the client's address and Secure cookies in
   `crate::client_ip` (rave-core's), the JSON error answer in `crate::error`. A route module may re-export
   what it uses, but nothing outside `routes/` imports from it except the router wiring
   (`routes::Routes`, `RateLimits`). Mail folders, messages and the identities an agent may
   write as are resolved in `tools/mailbox.rs` only (shared mailboxes are left out there).
4. **Untrusted data.** Anything written by other people (mail, events, tasks from other apps,
   contacts, files, notes, chat) goes back inside `untrusted(summary, &data)`, the user's own
   configuration inside `user_configured`. The summary line is Rave's own text and never quotes
   that data; keep results under the limits in `tools.rs` (fewer rows, shorter bodies).
5. **Audit.** Every call is logged with its arguments summarized (`mcp::summarize_args`: long
   texts only as their length). Set `ToolOutput::count` to the rows or messages it returned or
   changed, and `detail` for a change worth reading back later (ids, a name cut to
   `AUDIT_NAME_CHARS`, recipients' addresses), never a message body.
6. **Tests and docs.** Test the tool through MCP in `backend/src/routes/tests/mcp.rs` (scope
   refused, happy path, refusals, the audit row), and add it to the scope table and the tools
   list in [mcp.md](mcp.md). The tool table `routes/tests/mcp_tools.txt` (`tools/list` in its
   order, with each tool's scope, login, hints and schema) changes with it: rewrite it with
   `MCP_TOOLS_UPDATE=1 cargo test --all-features mcp_tools_snapshot` and check the diff.

## Built-in OCR (cargo feature `ocr`)

The OCR worker's Tesseract is behind the cargo feature `ocr` (on in the Dockerfile, so in the
image and the release tarballs). Without it everything else builds and runs as before, and the
OCR's decoders (images, PDF pages, CCITT, JBIG2) and the worker protocol are still tested. With
it, the build needs Leptonica and Tesseract as static libraries and libclang (for the bindings):

```bash
scripts/build-tesseract.sh "$HOME/.local/rave-ocr"          # cmake, ninja, a C++ compiler; ~1 min
scripts/fetch-tessdata.sh "$HOME/.local/rave-ocr/tessdata" swe eng
cd backend
PKG_CONFIG_PATH=$HOME/.local/rave-ocr/lib/pkgconfig cargo build --features ocr
OCR_TESSDATA=$HOME/.local/rave-ocr/tessdata PKG_CONFIG_PATH=$HOME/.local/rave-ocr/lib/pkgconfig \
  cargo test --features ocr ocr::            # real Tesseract on testdata/ocr, every input form
```

`rav-email-server ocr-worker --kind image|pdf --tessdata DIR --langs swe+eng < file` prints what
the server would index for a file.

## craft-libs readers and the corpus check

The `.xlsb` reader and the second try at `.doc`/`.ppt` files come from
[craft-libs](https://github.com/storytold/craft-libs) (`backend/crates/decode/src/search/builtin/craft.rs`),
which is not on crates.io: `backend/Cargo.toml` pins it by `rev`. Bump the `rev` on purpose (once
per release cycle at most) and check it against a corpus of old Office files first: upstream
moves fast, and its document models are an editor's, not a stable reading API.

The hidden `text-probe` command reads files in this process, without the worker's limits (for
checks only):

```bash
# One file: its text on stdout, {"ms","rss_kb","status"} on stderr.
#   own: Rave's own reader; craft: the craft-libs reader alone;
#   full: what Rave does (its reader, then craft-libs for a doc/ppt it gives up on).
rav-email-server text-probe full doc old-letter.doc
# Random mutations of a set of files: a summary and any panics on stdout.
rav-email-server text-probe fuzz craft xlsb 5000 42 corpus/*.xlsb
```

Run every file of a corpus (Apache POI's `test-data` has hundreds of doc, ppt, xls and xlsb files;
keep it out of the repository) through `own` and `full` before and after a bump, compare the
word recall against a reference extractor, and run `fuzz` on the craft readers: no panics, and
no file much slower than before. `backend/testdata/extract/make-binary-fixtures.py` writes the
small `sample.xlsb` and `word95.doc` the unit tests use.

## Building on modest hardware

The Rust build is heavy, and the chat code (the cargo feature `matrix`, the Matrix SDK) roughly
doubles its time and memory. On a 16 GB machine or in a small sandbox:

- **Build without chat when you can.** Plain `cargo build` / `cargo test` leave the Matrix SDK
  out; you need `--features matrix` only for `backend/src/matrix` and the chat routes. Pull
  requests are built and tested with chat in CI anyway.
- **Debug info:** debug and test builds already keep only line tables (`[profile.dev]` in
  `backend/Cargo.toml`); `CARGO_PROFILE_DEV_DEBUG=0` drops them too.
- **Fewer parallel jobs:** `CARGO_BUILD_JOBS=4` (or 2) stops the build from swapping, which is
  what makes the machine unusable.
- **A faster linker:** with [mold](https://github.com/rui314/mold) installed,
  `RUSTFLAGS="-C link-arg=-fuse-ld=mold"` (or `lld`) shortens every link.
- **[sccache](https://github.com/mozilla/sccache)** (`RUSTC_WRAPPER=sccache`) keeps compiled
  dependencies between fresh sandboxes.
- **Only the tests you touch:** `cargo test chat::` or `cargo test --features matrix matrix::`
  instead of the whole suite (over 2,000 tests).
- **VS Code / rust-analyzer:** copy [`contrib/vscode/settings.json`](../contrib/vscode/settings.json)
  to `.vscode/settings.json`: no chat features unless you need them, `cargo check` instead of
  clippy on save, and a target directory of its own so it doesn't rebuild after every terminal
  build.

## Release artifacts

A release is built once, on develop, and then promoted. The release commit ("Release X.Y.Z",
version edits by `scripts/release.sh bump X.Y.Z`) is pushed to develop (a patch release to
`release/X.Y`, [below](#patch-releases-from-releasexy)), where
[CI](../.github/workflows/ci.yml) tests it and pushes its images as a release candidate
(`ghcr.io/henrikekblad/rave:candidate-<sha>`, the same for `rave-office` and `rave-aio`, the AIO
image tested by `deploy/aio/test.sh`), runs the stack's end-to-end test (`deploy/stack/test.sh`:
a fresh install, an existing Maildir, the OCR) on the candidate's Rave image by digest, and keeps
its release tarballs; a candidate whose stack test fails gets no digests, so release.yml refuses
it. Every push to develop also
updates `:edge`. The version tag (`vX.Y.Z`, matching `backend/Cargo.toml`) on that commit then
compiles nothing: [release.yml](../.github/workflows/release.yml) checks the candidate's green run
and gives its images the release tags (`X.Y.Z`, `X.Y`, `latest`) and makes the GitHub Release
with tarballs for installing without Docker:

```
https://github.com/henrikekblad/rave/releases/download/vX.Y.Z/rave_X.Y.Z_linux_amd64.tar.gz
https://github.com/henrikekblad/rave/releases/download/vX.Y.Z/rave_X.Y.Z_linux_arm64.tar.gz
https://github.com/henrikekblad/rave/releases/download/vX.Y.Z/SHA256SUMS
```

Each holds one directory:

```
rave-X.Y.Z/bin/rav-email-server     the server
rave-X.Y.Z/share/rave/web/          the web app (STATIC_DIR)
rave-X.Y.Z/README-INSTALL.txt       requirements, layout and a minimal run command
rave-X.Y.Z/VERSION                  version=, commit=, target=
rave-X.Y.Z/LICENSE
```

Migrations are compiled into the binary. The server needs glibc 2.36 or newer (Debian 12 and
13, Ubuntu 22.04+), `libssl.so.3` and CA certificates, and is configured like the image
([configuration.md](configuration.md)); outside Docker set at least `STATIC_DIR` (to
`share/rave/web`) and `DATA_DIR` (the default `/data` is the image's volume). The web app is built
for the site root, as in the image.

The binary and web app are the image's own: each architecture's `docker` job builds the image on
a native runner, exports the `release-artifacts` stage of the [Dockerfile](../Dockerfile) (from
the same build cache, so nothing is compiled twice; Debian bookworm's glibc), packs it with
[`scripts/package-release.sh`](../scripts/package-release.sh) (sorted entries, mtimes from the
commit, root owners), checks that it needs no glibc newer than 2.36 and that the unpacked server
answers `/api/health`. The `release` job then writes `SHA256SUMS`, a build provenance attestation
(`gh attestation verify rave_X.Y.Z_linux_amd64.tar.gz -R henrikekblad/rave`) and uploads both
to the release.

To build one locally:

```bash
docker buildx build --target release-artifacts -o type=local,dest=dist/artifacts .
scripts/package-release.sh --bin dist/artifacts/bin/rav-email-server --web dist/artifacts/web \
  --arch amd64 --out dist
```

(or `--bin backend/target/release/rav-email-server --web frontend/out` after a local build,
which then needs the build host's glibc).

### Patch releases from release/X.Y

When develop already holds the next minor, a patch release (X.Y.Z with Z > 0) comes from a branch
`release/X.Y`, which CI treats like develop for candidates (it never moves `:edge`):

1. Branch from the last release tag of that minor: `git switch -c release/X.Y vX.Y.0` (or reuse
   `release/X.Y` from an earlier patch).
2. Cherry-pick or merge the fixes, with their CHANGELOG lines.
3. `scripts/release.sh bump X.Y.Z`, commit the result as "Release X.Y.Z" and push it to
   `release/X.Y`; its CI run is the release candidate.
4. Once CI is green, tag that commit `vX.Y.Z` and push the tag. release.yml finds the candidate on
   `release/X.Y` and gives the images `X.Y.Z` and `X.Y` (`latest` only if it is the newest
   release).
5. Merge `release/X.Y` back into develop, so the fixes and the CHANGELOG section are there too.
   `main` moves on with develop's next release.
