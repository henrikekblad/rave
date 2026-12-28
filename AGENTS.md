# Notes for AI coding agents (and the people driving them)

Rave is a self-hosted webmail: a Rust server (Axum, Tokio, async-imap, Lettre, Tantivy, SQLite)
that also serves a Next.js 16 / React 19 web app built as a static export, plus an Android app in
`android/`. Start with [docs/development.md](docs/development.md); this file adds what an agent
tends to get wrong.

## Build and check

```bash
cd backend && cargo test && cargo clippy --all-targets -- -D warnings
cd frontend && bun install && bunx vitest run && bun run lint && bunx tsc --noEmit
```

Run both before you say a change is done. A change to the API or to shared behaviour usually needs
a test on both sides.

## Rules

- **Check the documentation a change affects** (docs/, READMEs, examples, diagrams) and update it
  in the same change.
- **Do not run `cargo fmt` or rustfmt on the tree.** The code is not rustfmt-formatted; a
  reformat buries the real change in thousands of lines. Match the style around your edit.
- **No AI attribution** in commits or pull requests: no `Co-Authored-By:` trailers for AI tools,
  no "Generated with …" lines. You (the human) own what you send.
- **Commit messages:** English, one short line that says what changed for the user and why, in the
  repo's style (see `git log`), e.g. `Forward as attachment: 7bit also for messages with base64 parts`.
  Say why, not every place you touched; details go in the body if they are needed at all.
  An area prefix (`Backend:`, `Roadmap:`, `docs:`) is fine for non-feature changes.
- **Every special case needs a cause.** When you add handling for an edge case (a fallback, a
  retry, a guard, an extra branch), say in the commit or a comment how that case actually arises:
  which server, client, input or sequence of events produces it. If nobody can say, don't add it;
  fix the root cause instead. Unexplained special cases pile up and nobody dares remove them later.
- **Test data and docs use generic names only:** `alice`, `bob`, `example.com`, `mail.example.com`.
  Never real people, addresses, domains or hostnames, not even your own.
- **Dates and times the user types use `DateTimeField`** (`components/shared/DateTimeField`),
  never `<input type="date|time|datetime-local">`: it follows the *Date format* setting (ISO
  typed as 2026-12-03), the browser's field does not. Lint refuses the raw field.
- **Every user-visible string is translated**, in all 13 files in `frontend/src/messages/`
  (`en.json` is the source). A missing key fails `tsc`. Write the other languages as well as you
  can; native speakers fix them later. See [docs/translating.md](docs/translating.md).
- **Database changes are new migrations** in `backend/crates/db/migrations/` (`V<next>__what.sql`, refinery; the server database's in `migrations_server/` next to it).
  Never edit a migration that has shipped. Each user has their own SQLite database.
- **Outbound HTTP to hosts from untrusted input** (mail content, user-entered servers) goes through
  `net_guard::guarded_client` so the server cannot be used to reach the LAN (SSRF).
- **Never log secrets:** passwords, tokens, keys, message bodies. Errors may say *what* failed,
  not with which credential.
- **Mail HTML and anything from a remote server is hostile.** Keep sanitizing, the CSP and the
  image/link proxies in the path; don't add `dangerouslySetInnerHTML` without the sanitizer.
- **State-changing API calls** use the existing auth and CSRF pattern in `backend/src/routes`
  (session cookie plus `X-Requested-With`); copy a neighbouring route rather than inventing one.
- **User-facing changes get a line in [CHANGELOG.md](CHANGELOG.md)** under `[Unreleased]`, written
  for users (what they will notice), not for developers: a bold lead and one or two plain
  sentences on what changed and why, then a link to the docs and the GitHub issue or pull request
  as a full link (`([#123](https://github.com/henrikekblad/rave/issues/123))`), never a board card's
  number: readers outside the board cannot open it, and a bare `#N` links to the wrong issue. Leave the list of
  every case, format and setting to the docs page. Update the matching page in `docs/` when
  behaviour or settings change. (Don't worry about getting it perfect: entries are edited for
  style before a release.)
- **Known issues in the changelog are problems we mean to fix,** each with a card or an issue, and
  leave the list when fixed. Things Rave does not do on purpose, or that another project decides,
  go to [docs/limitations.md](docs/limitations.md) instead and are not repeated in every release.
- **Keep pull requests to one topic.** For anything larger than a fix, agree on the approach in
  [Discussions](https://github.com/henrikekblad/rave/discussions) (Ideas) first. Stacked PRs are
  fine; say which one goes first.
- **New MCP tools** (for AI agents) follow [Adding an MCP tool](docs/development.md#adding-an-mcp-tool):
  a file per domain in `backend/src/mcp/tools/` (or `backend/crates/mcp/src/tools/` when the
  domain lives in a crate), calling the feature module, results with untrusted content wrapped.
- **Host traits** (how a crate in `backend/crates/` calls back into the server, e.g.
  `rave_boards::host::BoardsHost`): the server installs every one in `backend/src/hosts.rs`
  (`install_all`, which `main` and `routes::app_routes` call), and the crate has an
  `installed()` that `hosts::missing` checks, so the server refuses to start without it. Its
  `NoServer` fallback (used while nothing is installed) refuses whatever decides access
  (`may_read` and the like answer "not found" or `false`, never "allowed"), and does nothing
  for the rest.
- **Don't add dependencies casually.** A new crate or npm package needs a reason in the PR; prefer
  what the project already uses.

## Refactor while you're there

Some code is being moved to a new shape a piece at a time. When a change touches one of
these places, move what you touch (in its own commit, before the change itself) and leave
the rest:

- **`Result<_, String>` in database code:** rave-db, rave-calendar, rave-contacts, rave-files,
  rave-tasks and the server's database code return `rave_db::DbError` (see "Errors in database
  code" in docs/development.md). Still on `String`: the notebook (Trilium import, search index,
  `NotebookError`), the Files searchable job, the booking mails and the Matrix host's
  `remove_task` (trait method), where the database part sits inside a job or a mail with errors
  of its own. When you change one of those functions, return `DbError` instead (with
  `.context("...")`) rather than adding more strings, and match a limit by its kind
  (`DbError::Conflict(m) if m == code`), never by text.
- **Frontend:** a component you change that's over ~800 lines (ComposeDialog, NoteEditor,
  MessageList) gets split along the part you touch; new queries use a query-key factory;
  new menus and selects use the shared ones in `components/shared/`.

Remove an item here once that part is done.

## Where things are

| Path | What |
|---|---|
| `backend/src/routes/` | HTTP API, one file per area; thin handlers over the feature modules (a few areas' in route crates such as `backend/crates/prefs/`, `pgp/`, `identities/`, `boards/`, registered here) |
| `backend/src/app.rs` | Shared services (`AppServices`); the client address, rate-limit key and Secure cookies are rave-core's (`crate::client_ip`) |
| `backend/src/messages*`, `send.rs`, `drafts*` | Mail features for the web, MCP and workers: access checks, cache and index, invitations, sending, drafts |
| `backend/crates/mail/` (`crate::imap`, `crate::smtp`, protocol parts of `crate::fetch`), `backend/crates/fetch/` (`crate::fetch`, `crate::activity_log`) | Mail server access, sending, fetching other accounts (the runs, workers, ledger, imports and OAuth in `rave-fetch`; the server's side through `host::FetchHost`, `src/fetch/mod.rs`) |
| `backend/crates/db/` (`crate::db`), `backend/crates/db/migrations/` | Per-user and server SQLite, queries and migrations (calendar tables in `backend/crates/calendar/`; the tag jobs' table reads bulk undo through `backend/src/db/tag_jobs.rs`) |
| `backend/crates/search/` (`crate::search`, `crate::ocr`, `crate::video_transcode`, `crate::office_preview`, `crate::notebook::index`) | rave-search: the Tantivy indexes (mail, chat, Files, notes), attachment text readers' limits and worker (`builtin/`), built-in OCR (Tesseract in a worker process, feature `ocr`; HEIC with `heic`), renders, video transcodes, Office previews; the mail search (`backend/src/search/mail.rs`) and the notes index's sync stay in the server |
| `backend/crates/push/` (`crate::web_push`, `crate::native_push`, `crate::push_images`, `crate::push_text`, `crate::webhooks::reasons`) | rave-push: Web Push to browsers and the Android app's relay, pictures in notifications, the pushes' texts per language (`push_text/<lang>.json`); the server's side (badge count, senders' contact photos) through `host::PushHost` (`src/unread_badge.rs`), installed by `hosts::install_all`; Web Push observes the event bus from `main`; the push routes stay in the server |
| `backend/crates/files-app/` (`crate::files`, `crate::files_import`, `crate::immich`, `crate::routes::files*`) | rave-files-app: Files over rave-files: placement and the sweep, a user's files as the web, WebDAV and agents change them (`files::ops`, taking rave-app's `Services`: pass `AppServices::base()`), sharing, thumbnails, the text for search, searchable PDFs and their jobs, document rules, `files-move`, the imports (Drive, Takeout, Paperless-ngx), Immich, the handlers of `/dav/files/`, and the Files routes (`web`: `/api/files`, public links, the previews' answers shared with mail and chat); the server's side through `host::FilesHost` (`files::FilesHost`: mail folders' access, re-authentication, chat files), installed by `hosts::install_all`; saving from mail (`routes::files_save`), the administrators' retention routes (`routes::files_retention_admin`), the routes of people outside Rave (`files_external`, `files_guest`, `files_external_digest`), the `/dav` dispatcher (`src/webdav/`) and the filter action `files::filter_save` stay in the server |
| `backend/crates/notebook/` (`crate::notebook`, `crate::routes::notebook`, `crate::routes::notebook_capture`) | rave-notebook: Notes: the notes' rows, links, the allowed HTML, HTML to Markdown, Trilium's import, the Markdown export, notes captured from mail, the search index's upkeep (the index is rave-search's `notebook_index`), the notebook as the web and agents use it (`notebook::ops`, taking rave-app's `Services`), the hourly sweep (`notebook::spawn_sweep`, started by `main`) and the routes (`web`: `/api/notebook`); attachments are blobs of rave-files-app's store, and capture from mail asks who may read a folder through rave-files-app's `host::may_read_mail`; the notes tools are rave-mcp's |
| `backend/crates/` | Crates split out of the server, re-exported at their old `crate::` paths: `decode` (OCR decoders, the worker process, attachment text readers, picture edits), `sieve` (filter rules as Sieve scripts), `doc-fields` (dates and payment details read from documents), `db`, `text`, `smime`, `calendar` (iCalendar, time zones, .ics and feeds, CalDAV objects, the calendar tables, other calendars' events through one view (`calendar::store`), free time (`free_time`, formerly `crate::mcp::free_time`)), `chat` (all of the Matrix chat and matrix-sdk: the clients and their sync, rooms, notification levels, history removal, media and uploads, bridges, verification, the chat routes' handlers; feature `matrix`; the server is its host, `src/matrix/host.rs`), `files` (Files' rows and blob store, names, document fields, import jobs' tables, WebDAV's XML, paths and locks, why an attachment may be dangerous (`messages::attachment_risk`)), `contacts` (vCards, CSV, the address books' cards and contacts, duplicates, merges, linked people, chat suggestions, the dispatch of writes to a book; Google and CardDAV are `sync`'s behind `books::{GoogleBooks, DavBooks}`), `mail` (the IMAP, SMTP and ManageSieve clients, LMTP, other accounts' IMAP servers under the admin's policy, `net_guard`, `extra_ca`; SSO mailbox tokens through `rave_mail::oauth::MailOAuth`, installed by `auth::oidc`), `tasks` (VTODOs, lists and boards, card order, labels, links, the shared boards' projection and outbox, comments, digests, webhook notes; the board worker is `boards`', CalDAV and Google task lists are `sync`'s, synced lists written through `CalDavTasks`/`GoogleTasksApi`), `core` (`AppError` and its codes, the session types routes take, CSRF, `Routes` with the demo's rules and the per-address `RateLimits`, the client address (`client_ip`), `AppConfig`, the folder ids, app tokens and an agent's shared-mailbox reach, the guarded HTTP client for URLs users type (`http`, at `calendar::http`), the link proxy, the event bus and its events (`events`, at `realtime::events`; Web Push is its observer, set where `main` creates it), the users' push language (`lang`); `Routes::authed` runs the server's `auth_guard`, installed by `hosts::install_all`), `prefs` (the routes of the vacation reply, notification preferences, recent and saved searches, templates, PDF signatures, relay senders and stickers), `pgp` (PGP's routes), `identities` (the sender identities' routes; the server's side through `host::IdentitiesHost`), `boards` (`tasks::ops`, the tasks' and boards' routes, the board rooms' helpers, comment threads and activity log, and the board worker with its live events, notifications and pushes (`worker`, started per chat client by `ChatHost::spawn_boards`); the server's side through `host::BoardsHost`, installed by `hosts::install_all`; the MCP tools are rave-mcp's), `fetch` (other accounts: the fetch runs and workers, ledger, delivery, cleanup, mirror, flags, spam, the imports from accounts and files, OAuth sign-in, the Activity log; the server's side through `host::FetchHost`, installed by `hosts::install_all`), `images` (the privacy image proxy, sender images and the remote-images choice; `main` installs the proxy and the sender images' service, the routes stay in the server), `sync` (calendars, address books and task lists at other servers: WebDAV for CalDAV and CardDAV (`crate::dav`), CalDAV accounts and their calendars' sync and edits, ICS subscriptions, CardDAV address books and the contacts made from them, CalDAV task lists, Google accounts (calendars, contacts, tasks), Microsoft calendars (Graph), the contact form's writes and lookups, a calendar account's refusals (`calendar::errors`), the task backends (`tasks::install_backends`), and the routes of subscriptions, CalDAV accounts and Microsoft calendars (`web`); `main` starts the four services; Google's OAuth callback (`routes::google_calendar`) stays in the server), `calendar-app` (the calendar as a feature, at `crate::calendar`, `crate::booking`, `crate::caldav_server` and `crate::routes::{calendar, booking}`: events wherever their calendar is, the invitations planned, queued, held, deferred and answered (`calendar::scheduling`, `calendar::invite`), calendars shared between users, free/busy, reminders, the refusals as API errors, the `/api/calendar` routes (`web::calendar`), booking pages and share links with their routes (`booking`, `web::booking`) and the CalDAV server (`caldav_server`; the server's `/dav` dispatcher and `/.well-known/caldav` call in); its feature functions take `rave_app::Services` (`AppServices::base()`), mail it queues in the outbox rings the user's worker through `Services::outbox`, mail for a booking's owner or a CalDAV client's meeting takes the login from `Services::logins`, and an answer mailed to the organizer goes through `host::CalendarHost` (`src/calendar/host.rs`), installed by `hosts::install_all`); the contact groups' routes are in `contacts`; see docs/development.md, "Backend layout" |
| `backend/src/realtime/` | WebSocket and background sync (the event bus and its events are rave-core's, at `realtime::events`) |
| `backend/crates/mcp/` (`crate::mcp`), `backend/src/mcp/` | MCP server for AI agents: rave-mcp has the protocol, tokens, limits, audit, OAuth, the tool registry (`tools::ORDER`) and the tools of domains in crates (tasks, boards, contacts, Files, notes, chat, shortcuts, calendars and events); the server's tools (mail with `respond_to_invitation`, settings) are in `backend/src/mcp/tools/`, a file per domain, registered through `host::McpHost` (`hosts::install_all`) |
| `backend/crates/app/` | rave-app: `Services`, the part of `AppServices` whose types live in crates, with the outbox worker's bell (`OutboxBell`) and the users' mail logins (`MailLogins`); rave-mcp, rave-files-app, rave-calendar-app and rave-notebook take it, the server passes `AppServices::base()` |
| `frontend/src/app`, `components`, `hooks`, `lib` | Web app |
| `frontend/src/messages/` | Translations |
| `deploy/` | Docker stack, all-in-one image, app-store packages, LXC installer |
| `docs/` | User and admin documentation |
