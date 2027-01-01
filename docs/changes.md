# What Rave adds to Rav

Rave is a fork of [naust-mail/rav](https://github.com/naust-mail/rav) (itself a fork of
[c0h1b4/oxi](https://github.com/c0h1b4/oxi)), used daily against a Dovecot server with a large
(100k+ message) archive. It combines fixes that were waiting upstream with new features.

**Included from others:** the bug fixes from [heraldb](https://github.com/heraldb/rav)'s deployment
branch (search index, sync, sessions, UI and ports of oxi fixes), and two security fixes from
[roniahmadi](https://github.com/roniahmadi/rav) (print XSS, draft path traversal).

**Added in Rave:**

*Sent and Drafts*

- **The recipient in the list** ([mail.md](mail.md#sent-and-drafts-show-the-recipient)): rows of
  messages in `lib/outgoingFolders.ts`'s folders (those of All Sent and All Drafts) take their name
  and circle from `to_addresses` (`hooks/useRowPerson.ts`).

*Server side*

- **Answered and forwarded on the server** ([mail.md](mail.md#reading-and-writing), board #325):
  a message sent (`send::send_and_keep`, once the SMTP server took it and its Sent copy was
  kept) returns `Sent::marks` (`send::original::Pending`): `\Answered` for the message its
  In-Reply-To names, `$Forwarded` for the one `SendJob::forwarded` names. The send route spawns
  it, the Outbox worker runs it after announcing the entry sent: every cached copy by Message-ID
  (`db::messages::copies_by_message_id`, at most `MAX_COPIES`, 50), in the personal folders for
  the user's own sends (`original::personal`: not under `shared/` nor Stalwart's
  `Shared Folders/`, whether or not the shared mailboxes' registry is loaded), in the mailbox for
  a send as it (which replaces the single `\Answered` `shared_mailbox::assign::record_answer`
  set); `UID STORE` per folder in chunks, the cache changed for what the server took, and each
  folder announced as `FlagsChanged`. The forwarded Message-ID comes from Compose
  (`SendRequest.forwarded`), is kept in the Outbox (`outbox.forwarded`, V181) and in a forward's
  draft (`X-Rave-Forwarded`). An undone or failed send never reaches it. Fetched mail's
  `\Answered` goes back to its source through `fetch::flags`, which reads the cache.
- **Combined views** ([mail.md](mail.md#all-sent-all-drafts-and-all-archive), board #267):
  `in:all-sent`, `in:all-drafts` and `in:all-archive` in the search syntax
  (`search::mail::Combined`, `combined_folders`): the user's own folder of the kind
  (`db::folders::special_folder` for Sent and Drafts, `tag_jobs::find_archive` over the own
  folders for the archive), each shared mailbox's (`SharedRoot::kind_of`) in the user's folder
  list, and every folder under one of them, as `PostFilters::in_folders` (`folder IN (...)`,
  applied by every stage; an empty set matches nothing; negated, the folders join `-in:`). A
  view (no words, no `filename:`) is answered by the cache alone, so it now pages
  (`SearchFilters::offset`, `oldest_first`) and `total_count` is the whole count
  (`db::messages::count_messages_sqlite`). `SearchResultItem.fetched_from` (optional) for the
  rows' account. Bulk jobs: archive, trash and spam move each step to its own mailbox's folder
  of the kind (`routes::bulk_jobs::per_mailbox_targets`), refusing a set with a mailbox that has
  none; steps already there are dropped, for the archive also those in a folder under their
  destination (`Archive/2023`; the web's `useBulkActions` does the same for a selection). No
  migration. The web app mirrors the folder set in
  `lib/combinedFolders.ts` for the entries (`CombinedFolderEntries`) and the rows' chips;
  `useSwipeActions().foldersOf` and the bulk bar pick each row's own mailbox's folders, and
  drafts open through `hooks/useOpenDraft`.
- **Risky attachments and links** ([privacy-security.md](privacy-security.md#risky-attachments-and-links),
  board #268): `messages::attachment_risk` (the one rule list) assesses each part in
  `prepare_body_for_cache` from its name, declared type and data (magic bytes; a zip's central
  directory through the `zip` crate, at most 10,000 entries) and stores the reasons in the cached
  `attachments_json` (`AttachmentMeta.risk`, kind/level/detail, exported with ts-rs); a list
  cached before has `risk` missing and is checked by name when opened. `messages::link_hosts`
  scans the HTML and text for `http(s)://` hosts (at most 300) and returns the international ones
  and brand homoglyphs (`sender_trust::lookalike`, same skeleton only) as
  `MessageDetailResponse.link_hosts`; hrefs are read with html5ever's tokenizer (entities
  decoded, script and style text left out) and parsed with the `url` crate (WHATWG), text
  addresses with `url` too, and a plain host under a multi-label public suffix is listed with its
  `site` (`smtp::identity::registrable_domain`, PSL) for the web's `sameSite`. Old binary
  Word/Excel files (OLE) are checked for a `VBA` storage with `cfb` (directory only);
  `AttachmentRiskKind::WebPage` covers web-page names and sniffed HTML/SVG. Files → Mail
  attachments (`MailAttachmentItem.risk`, from the cached list, by name for an older one) uses the
  reading pane's gate (`useAttachmentGate`). MCP `get_message` adds `risks` to an attachment that
  has any. No migration. The reading pane's link hint and question (`mailLinkGuard.ts`,
  `lib/linkCheck.ts`) decode the link proxy's `u` parameter in the browser.
- **Moving events by dragging, and updates held back meanwhile** ([calendar.md](calendar.md#moving-and-resizing-events),
  board #270): the web saves a drag through the event form's `PUT /api/calendar/events/{id}`
  (`?scope=` for a repeating event) with `?defer=true`. For Rave's own calendars
  (`calendar::scheduling::deferred`) a change whose messages are only whole-event REQUESTs then
  goes into the outbox due `DEFER_SECS` (60 s) later instead of now, its `itip_log` row (`queued`)
  carrying a `baseline` (per-user V167: the event's iCalendar object as its guests last had it,
  JSON; rows written before also carry their answers, no longer read). A further deferred change to the same UID while the entry still waits
  deletes it (`superseded`) and queues one due a minute from then with the same baseline; a change
  that brings the object back to the baseline (no difference in what guests see, the same guests)
  queues nothing (`invitations.status` `withdrawn`). While an update waits each guest's
  `guest_status.sent` stays at the SEQUENCE they last got (`own::record_deferred`), so their
  REPLY to it is current and an undo keeps it; the outbox worker raises it, asking them again,
  when it sends a whole-event REQUEST of an own meeting (`own::note_delivered`, by the entry's
  `itip_log` row). A change sent at once meanwhile (the form, an agent, a deletion) takes the
  waiting entry's recipients it covers (`superseded`) and sends the rest now (`deliver::queue`);
  a change not sent (quiet, `Mode::Skip`, `Mode::Hold`) and any deletion, its cancellation
  refused or not, withdraw what waits for the UID (`deferred::drop_pending`, `superseded`). The answer's `invitations` has
  `status: "deferred"`, `outbox` (entry ids, for *Send now*: `POST /api/outbox/{id}/send-now`) and
  `due`. Superseded entries do not count against the hourly and daily limits. Other calendars, the
  event form and agents send as before.
- **Kept signatures for signing PDFs** ([files.md](files.md#signing-a-pdf), board #265):
  `pdf_signatures` in the user database (V166: kind `signature`/`initials`, source
  `drawn`/`typed`, the PNG and its size), at most 20 per user. `GET`/`POST /api/pdf-signatures`
  (`?kind=&source=`, the PNG as the body, at most 512 KB and 4000 px a side, its header read to
  check it), `GET /api/pdf-signatures/{id}/image` (`nosniff`, a sandboxing CSP, cached as
  immutable) and `DELETE /api/pdf-signatures/{id}`. The server never sees the PDF being signed,
  only the finished file the browser saves or sends.
- **Shared mailboxes** ([shared-mailboxes.md](shared-mailboxes.md)): `shared_mailboxes` and
  `shared_members` in the server database (V019); the owner is a directory login with a random
  password sealed under `DATA_DIR/shared_mailbox.key`, refused at sign-in and hidden from the
  user list. Rights are Dovecot ACLs per `user=<login>` (never `anyone`, never `admin`), set by
  `doveadm acl` and reconciled after every change, at start and hourly. Members reach the mailbox as
  `shared/<owner>/…` with their own login; routes refuse folders of mailboxes they are not in
  (`404`, the same as a mailbox that does not exist). Removal marks the member `revoking`, which
  shuts the routes, then removes the ACLs, then deletes the member's cached copy and index
  entries. Mail sent as a shared identity (`identities.shared_mailbox_id`, V154) uses the owner's
  identity SMTP route after checking the member's role at send time. Admin routes
  `/api/admin/shared-mailboxes…` (administrator, two-step, recent sign-in; hidden in
  `DEMO_MODE`) and `/api/admin/shared-mailbox-accounts…?mailbox=` for its connected accounts.
- **Shared mailboxes: presence, assignments, answered by** ([shared-mailboxes.md](shared-mailboxes.md#working-together),
  board #262): `shared_assignments` (mailbox × thread key → assignee, by, at) and
  `shared_answers` (mailbox × answered Message-ID × member, with the thread key and an agent's
  token name) in the server database (V027), gone with the mailbox; a removed member's
  assignments are dropped. The thread key is `messages.thread_id` (the References root), the same
  in every member's cache. A process-wide copy of the assignments (`shared_mailbox::assign`,
  loaded at start with the owners) lets `list_filter` take `assigned=me|none`
  (`ListFilter.threads`, one `json_each` parameter) for lists, *Select all N matching* and
  conversation rows alike. Presence (`shared_mailbox::presence`) lives in memory only: a window
  heartbeats every 15 s, an entry not heard from for 45 s goes (a 5 s sweeper tells the
  members). A reply sent as the mailbox records the answer and sets `\Answered` on the answered
  message with the member's login. WebSocket events `SharedConversations` (with `assigned` for the
  new assignee) and `SharedPresence`; the assignee's push is a `notice` gated by the mail
  notifications' switch. Routes (members only, 404 otherwise; not in the demo):
  `GET /api/shared-mailboxes/{id}/members`, `POST /api/shared-mailboxes/{id}/conversations`
  (`threads`, or `folder_id` + `uids`), `POST /api/shared-mailboxes/assign`
  (`{folder_id, uids, assignee}`, *Can edit* only, assignee with *Can edit*), `GET`/`POST
  /api/shared-mailboxes/{id}/presence` and `…/presence/leave`. MCP: `get_assignments`
  (`mail.read`) and `assign_conversations` (`mail.organize`); the `assign` shortcut (Shift+A).
- **Shared mailboxes for AI agents** ([shared-mailboxes.md](shared-mailboxes.md#ai-agents)):
  `shared_mailboxes.agents_allowed` (off by default) and `app_token_shared_mailboxes`
  (token × mailbox, cascading on both sides) in the server database (V026); the outbox keeps
  the sending token's id and name (`agent_token_id`, `agent_token_name`, per-user V161). An MCP
  call loads what the token reaches (ticked, `agents_allowed`, an active member, token not
  disabled) onto its session, and the existing shared-folder guards use the member's role.
  Sending as the mailbox needs `mail.send`, the *send* role and `agents_allowed`, checked at
  enqueue and again by the outbox worker; the activity entry carries `{"agent": <token name>}`.
  Removing a member deletes their ticks for that mailbox. A stored draft From an identity the
  token may not write as, or from a shared mailbox's address that is no longer the user's identity
  (`shared_mailbox::is_mailbox_address`: its login or an address it sends as), is refused by
  `send_draft` and `update_draft` (`mailbox::draft_identity`), never sent or saved again without
  an identity. Routes:
  `PUT /api/admin/shared-mailboxes/{id}/agents` (`{allowed}`), `GET /api/tokens/shared-mailboxes`
  (what a member may tick), and `shared_mailboxes` on token create/update/list (adding one needs
  a recent sign-in; refused for badge tokens, `400 SHARED_MAILBOX_AGENTS`). Webhooks: shared
  folders are left out of `all` and only taken in their canonical `shared/<owner>/…` spelling
  when picked; delivery needs membership and `agents_allowed`.
- **First-run setup** ([configuration.md](configuration.md#first-run-setup)): `GET /api/setup`
  tells the sign-in page whether the server has a user directory that lists nobody;
  `POST /api/setup` (`code`, `login`, `password`; CSRF header, rate-limited per address) adds the
  first user through `USER_DIRECTORY_COMMAND` with the setup code printed in the log at start
  (about 99 bits, new on every start, compared in constant time). The user list is read again
  under a lock before the addition, so concurrent requests make one administrator; afterwards
  `DATA_DIR/first-admin.json` closes the page for good (`410 SETUP_CLOSED`). That login is an
  administrator while `RAVE_ADMINS` is empty (`AppConfig::is_admin`); with `RAVE_ADMINS` set only a
  login it names can be made (`SETUP_LOGIN_NOT_ADMIN`). Off in `DEMO_MODE`.
- **`COOKIE_SECURE`** ([configuration.md](configuration.md#cookies-over-http-and-https)): `auto`
  (default), `true`, `false`, in place of `ENVIRONMENT` for the `Secure` flag of every cookie
  (`client_ip::SecureCookies`): with `auto` any sign of https (an https `WEBAUTHN_RP_ORIGIN`,
  `X-Forwarded-Proto`/`Forwarded: proto=https`, an https `Origin` or `Referer`) makes it `Secure`;
  headers only ever add the flag.
- **Passkeys for two-step verification** ([privacy-security.md](privacy-security.md#two-step-verification-and-passkeys)):
  a second kind of passkey, asked for after the password like TOTP (webauthn-rs `SecurityKey`,
  user verification preferred, no PRF), in its own table `mfa_second_factor_keys` (V092). The
  login answers `mfa_required` with `mfa_methods` (`passkey`, `totp`) and a challenge before the
  password is checked; the login is sent again with `passkey_assertion`. Challenges are bound to
  the account's data directory and to sign-in or re-authentication, used once, valid five
  minutes, and at most five wait per account, purpose and source (that source's oldest
  replaced; a full pool refuses new ones); wrong answers count towards the lockout of their
  source (5 in a row, 15 minutes). Settings → Security lists, names and removes them
  (`/api/mfa/second-factor/*`); a password change keeps them. Administrators' re-authentication
  takes one (`/api/mfa/second-factor/challenge`, `PASSKEY_REQUIRED` without it), they count for
  `RAVE_ADMIN_REQUIRE_2FA` and the users list's two-step column (now `twoStep`), and
  `POST /api/admin/users/{login}/reset-two-step` removes a user's TOTP, passkeys and passkey-only
  mode (logged). Refused in the demo. Passwordless passkeys check
  `getClientCapabilities()["extension:prf"]` before enrolment and explain a `PRF_NOT_SUPPORTED`
  failure.
- **Sign-in and two-step verification hardened** (see the CHANGELOG's Security section):
  the data directory of a login is found without case (`users::login_case`; server database
  rows, identities at start), a spelling whose directory lacks another's second factor is refused
  (`ACCOUNT_NEEDS_ADMIN`), a user directory admits only listed logins; logins on custom mail
  servers get a directory bound to (login, server) (`custom_host_dirs`, server migration V011;
  `server-db bind-host` for older ones) and `ALLOW_CUSTOM_MAIL_SERVERS` defaults to `false`;
  sessions record how they signed in (`AuthMethod`, persisted) and the admin routes want a
  two-step one; passwordless passkeys count as two-step only with passkey-only; failures are
  counted per source (`mfa_lockout_sources`, V093) and per account only after the right
  password; challenges are capped per account and purpose; factor changes need
  `POST /api/mfa/reauth` within ten minutes; reads that fail refuse sign-in (503); *Reset
  two-step* signs the user out and revokes their tokens unless `keepSessions`. After a second
  review: the client's address comes from `X-Forwarded-For` read from the right (`X-Real-IP` only
  with `CLIENT_IP_HEADER`); the lock check, comparison and count of a TOTP code are one write
  transaction (`totp::check_code`, rolled back if the commit fails), and account locks in a row
  double (`lock_count`, V094; a source's lock stays 15 minutes); challenges are capped per
  account, purpose and source, and per source across accounts (20), and fake passwordless ones
  are not stored; the configured server is host, port and TLS together,
  custom directories are bound to all three (server V012), plain IMAP to custom servers needs
  `CUSTOM_SERVERS_ALLOW_PLAIN_IMAP`; `LOGIN_REQUIRE_ADDRESS`; persisted sessions come back only in
  the directory `login_case::resolve` gives them (or a `bind-host` one); tokens of directories
  used with custom servers are revoked once at start (`server_meta`); a re-authentication with a
  second factor steps up a passwordless-passkey session; a failed move or deletion takes its
  deleted mark back (`UserGate::abort_delete`, `recover`); `bind-host` takes `--port`, `--plain`
  and needs `--force` for a directory with a factor or in use; `user-dirs` lists every directory
  of a login, `deluser`/`purge` remove them all, and leftovers are recorded (`orphaned_dirs`) and
  never attributed again; the server database lower-cases logins in Unicode (`rave_lower`).
- **Message bodies are no longer kept for ever** ([body-cache.md](body-cache.md)): the
  database keeps the bodies of the last 30 days' mail and of mail opened in the last 14 days
  (`BODY_CACHE_DAYS`, `BODY_CACHE_RECENT_OPEN_DAYS`); the rest is dropped once it is in the search
  index and fetched from IMAP when opened. The search index has its own cursor (`indexed`, V070)
  instead of "body cached"; a rebuild no longer needs the cached bodies (headers and cached bodies
  at once, the rest fetched again by the deep indexer, resumable). The space comes back to the disk
  with incremental auto_vacuum, after a one-time `VACUUM` at night when the disk has room, or from
  Settings → Status → *Reclaim space*. On a 125k-message mailbox: from about 4.5 GB to well under 1 GB.
- **Durable commits**: the per-user databases use `synchronous=FULL` (was NORMAL, which could lose
  the last commits on a power cut). The fetch ledger and the deletion records decide what cleanup
  trashes at another account, so they must survive. Measured on an NVMe disk: a single-row commit
  went from 0.02 ms to 0.42 ms, a 50-row transaction from 0.4 ms to 1.0 ms.
- **Cleanup at the source does not trust the ledger alone**: a fetched message is trashed at the
  source only while its copy here is still present, or after it was deleted here on purpose
  (deletion records, V071). Mail whose copy is just gone is kept and listed as "missing here"; the
  ledger row is written as `pending` before delivery, so a crash in between leads to a check, not
  to a cleanup decision or a second delivery.
- **Built-in user directory for a Dovecot passwd-file** (`rav-email-server user-directory
  passwd-file <path>`): `list`, `add`, `set_password`, `disable`/`enable` (the extra field
  `nologin`: no login, mail still delivered) and `delete`, as JSON on stdin with the password
  change helper's exit codes, under the same flock as `deploy/stack/rave-stack`. It takes the
  password change input as `set_password`, so the stack's `PASSWORD_CHANGE_COMMAND` points at it
  and Settings → Security → Password works there; the command may carry arguments now.

- **Attachment contents in Rave's own index** ([search.md](search.md)):
  Rave reads the text of PDF, Office (including xlsb and Word/Excel 95), OpenDocument, RTF, text
  and HTML attachments itself, within size, time and memory limits, and scans and photos with its
  built-in OCR, and indexes the text, with per-message state,
  retries with backoff and a resumable backfill for mail indexed before. Results name the
  attachment that matched; `filename:` searches names. `SERVER_SEARCH=auto` stops asking the IMAP
  server once Rave's index covers the mailbox, so Dovecot can run without FTS.
- **Accounts** ([other-accounts.md](other-accounts.md)): Settings → Accounts is built around
  accounts, like Apple's Internet Accounts: *Your mailbox* (the sign-in mailbox and its addresses,
  each with sender name, signature, Reply-To and *Send through*) and *Connected accounts*, a card
  per account with its services (receive, send, sender identity, Google calendar; CalDAV and
  contacts marked as coming later). Adding one takes the address, finds the servers, lets you pick
  the services and signs in once (one Google sign-in serves mail and calendar). Identities, fetch
  accounts and Google calendar connections are linked (V069); removing an account asks about its
  identity and calendar and never touches mail already here.
- **Other accounts** ([other-accounts.md](other-accounts.md)): fetch mail from other IMAP accounts
  into the mailbox, in the background with IDLE, deduplicated by a ledger of Message-IDs, delivered
  over LMTP (so Sieve, quota and duplicate checks run) or IMAP APPEND. Spam folder fetching and spam
  reporting back to the source both ways, found from the cache so moves in any client count.
  Cleanup at the source moves only mail known to be here into the source's trash (Gmail: All Mail →
  Trash, as Gmail IMAP only drops a label otherwise). Server found by ISPDB/autoconfig/SRV; *Sign in
  with Google / Microsoft* with XOAUTH2. *Deliver to folder* puts an account's mail into a folder of
  its own (APPEND, made when missing; with LMTP and filters Sieve decides). Optionally
  (`fetch_accounts.flags_to_source`, V169) read, starred and answered go back to the source after
  each fetch run, one way: `db::fetch_flags` compares the state in Rave's cache with what was last
  sent (`fetch_ledger.flags_sent`, set for all mail when it is turned on), so every way of
  changing a flag counts (a run looks only at rows marked `fetch_ledger.flags_dirty`, per-user
  V170: new rows, and triggers on `messages` insert, delete and changes of `flags`, `folder` or
  `message_id` while an account has the option on; `candidates` clears the rows with nothing to
  send in one statement first), and `fetch::flags` sends the net change with `UID STORE`, in All Mail
  for Gmail mail no longer where it was fetched from. `UID STORE` and `UID EXPUNGE` at the source
  check their tagged answer (`RealSession::tagged`: async-imap's `uid_store`/`uid_expunge` streams
  end quietly on a `NO` or `BAD`); a refusal is `FETCH_REFUSED` and keeps the session. A folder
  that refuses is left unsent and the run ends as failed (the usual backoff) after the other
  folders; `flags::GIVE_UP` (3) refusals in a row give it up (per-user V173,
  `fetch_accounts.flags_refused`: folder → refusals in a row, cleared when the option is turned
  off or the account repointed), its changes settled as `refused` without a STORE, and
  `AccountView.flags_refused` lists it for the card. The own mailbox's flag and keyword STOREs
  (`imap::client::store_uids`) check theirs the same way. The other way is a setting of its own
  (`fetch_accounts.flags_from_source`, per-user V174, board #269): `fetch::flags_in` runs after
  each fetch, before sending back, and finds changes at the source with CONDSTORE
  (`RemoteSession::select_condstore` + `changed_since`, `UID FETCH 1:* (UID) (CHANGEDSINCE m)`,
  mark per folder in `fetch_flags_marks`; All Mail on Gmail) or, without it, a scan of the newest
  fetched mail by UID every 15 minutes. `db::fetch_flags_in::SourceRow::merge` brings per flag
  what differs from `fetch_ledger.flags_source` (the state Rave last saw or left at the source,
  else `flags_fetched`), except a flag changed here and not sent yet (Rave wins); it is set with
  the user's IMAP login on every copy outside Sent, the cache and `flags_sent` updated in the same
  step so nothing goes back, and the sync woken.
- **Send through, per identity**: send through a connected account or any SMTP server (relay),
  chosen by the From identity on every send path including the outbox worker.

- **Server-side Sieve as the source of truth** (`SIEVE_SCRIPT`): the filter editor reads and writes
  the Sieve script on the server over ManageSieve, so rules made in Roundcube, Thunderbird or by hand
  show up in Rav and survive. Unchanged rules keep their exact text (an untouched script round-trips
  byte for byte, CRLF included); Roundcube's `# rule:[name]` and `if false #` conventions are used;
  anything the editor cannot show is kept and edited as Sieve text. New "domain contains/is"
  conditions (`address :domain`). ManageSieve now uses STARTTLS.
- **Empty trash / Empty spam**: a button above the trash or spam folder's list, and an entry in
  its folder menu, delete everything in it for good after asking (`POST /api/folders/{folder}/empty`,
  refused for any other folder; mail arriving meanwhile stays). The trash or spam folder is the one
  flagged `\Trash` or `\Junk`, or one named Trash, Spam, Junk (and a few more) when no folder
  has that flag; the server and the web decide alike. The dialog names the folder and its whole
  count; the button is hidden while a year, account or quick filter narrows the list. The server
  marks and expunges `1:<last UID>` (plain `EXPUNGE` when `UID EXPUNGE` is refused). Refused in
  the demo.
- **Junk from the reading pane** uses the server's detected junk folder and reports a missing folder
  or a failed move. The success confirmation appears after the move succeeds.
- **"Always junk from this sender"**: after *Mark as Junk* the confirmation offers to block the
  sender. Blocked senders go into a "Spam senders" Sieve rule that is kept first in the script;
  *Not Junk* takes the sender out again.
- **Privacy image proxy** (`IMAGE_PROXY_ENABLED`): remote images load through the server, so senders
  never see the reader's IP, browser or cookies; tracking pixels are removed; images of new mail are
  prefetched on sync (like Apple Mail Privacy Protection), so opening a message reveals nothing.
  Remote stylesheets and web fonts (e.g. Google Fonts) are dropped, as Gmail does. The removed
  trackers are listed in the reading pane (#181): `rewrite_html` returns them
  (`image_proxy::BlockedTracker`: address, host, the service from `TRACKER_SERVICES`, the kind and
  the signed proxy URL), and the message has them as `blocked_trackers` (optional). An empty
  `<span data-blocked-tracker=N>` marks where each one was; *Show* puts the image back there in the
  reader. The choice is not stored: a shown image is cached under its own address (`#shown` at the
  end, which is never sent), and is shown again (`shown`) as long as the cache has it.
- **Android app push** (`NATIVE_PUSH_RELAY`, [android.md](android.md)): devices running the app get
  the Web Push payloads through a push relay and FCM, encrypted for the app's own key and padded to
  one size; OAuth sign-ins started in the app are bounced back to it from the Custom Tab.
- **Web Push** (`PUSH_SUBJECT`): notifications for new mail also while Rav is closed, on the desktop
  and on phones. VAPID keys are generated on first start; payloads are encrypted for the browser
  (RFC 8291), so the push service only carries ciphertext. Pushes cover INBOX (after filtering) and
  the other folders picked under Settings → Notifications; a click opens the message. Spam and
  Trash never notify. Settings → Notifications can send a test notification now or in 1 or 5
  minutes, stamped with its send time, to see how long a sleeping phone takes to show it.
- **One set of notification switches** (`db::notification_preferences`): besides mail
  (`enabled`) and chat, reminders, boards and account notices have switches of their own
  (`user_meta` keys `notify.reminders`, `notify.boards`, `notify.notices`; no migration). A key
  that is not set follows the mail switch, so nobody's notifications change until they touch one;
  changing the mail switch stores the others as they were, so it is mail's alone from then on. Do
  not disturb is kept on the server (`notify.dnd`: on, start, end, the browser's zone, and `until`
  for *Mute everything for a while*), read in the calendar's saved zone, else the saved one, else
  UTC. Every push asks one gate (`WebPush::gate`) for its kind's switch and Do not disturb;
  reminders and notices of new access to the account come through Do not disturb, the test push
  always goes. The app badge follows mail or chat (where the user has chat). `GET /api/tasks/boards/notify` lists every shared board's level
  for the Notifications page. Quiet hours a browser kept in `localStorage` are sent to the server
  once and dropped.
- **Pushes in the user's language** (`push_text`): a catalog per interface language
  (`backend/src/push_text/<lang>.json`, built in), with CLDR plural rules (Russian one/few/many,
  French 0–1), English for a missing key. The language is the user's chosen one, else on *auto* the
  browser language last seen (`ui_language:` server meta), else English, cached per user and
  forgotten when either changes. Board, account and webhook notices pass what happened, so each
  user's push is worded for them; mail pushes carry `lang` and every plural form of the count
  title (`count_titles`) for the service worker, which also words reminder times with
  `Intl.RelativeTimeFormat`. The app's payload leaves both out. Activity log entries stay English.
- **Mail is watched without an open window**: for users with push notifications or the vacation
  responder on, the server keeps IMAP IDLE and the sync running after the last Rav window closes, so
  notifications and out-of-office replies do not depend on a browser being open somewhere. The IMAP
  login of the last session is kept encrypted with a server key (`DATA_DIR/background.key`) in the
  user's database so this survives restarts; it is deleted on sign-out or after the session timeout without
  a client. Note that whoever has the whole data directory can decrypt it; `BACKGROUND_WATCH=false`
  turns this off.
- **Message list previews**: the first line of each message, taken when bodies are cached (quoted
  text and signatures left out), and filled in for already cached mail. HTML-only mail is now
  full-text indexed as well.
- **New mail in every folder at once**: when the server offers IMAP NOTIFY (RFC 5465, e.g. Dovecot),
  the IDLE connection also hears about new mail in all other folders, so mail that server-side filters
  file straight into a folder appears within seconds instead of at the next 30-second check. The deep
  indexer yields to waiting new mail.
- **Sessions survive restarts** (`SESSION_PERSIST`): stored encrypted with a key derived from the
  session cookie, which never touches the disk. Database migrations also run when a user's database
  is first opened, so a new one does not wait for the next login.
- **Pages are served `no-cache`** and hashed assets as immutable, and an open app notices a new
  deploy: it reloads in the background (not while a message is being written) or offers *Reload*.
- Server key files (`*.key` in `DATA_DIR`) are created readable by the owner only.
- **Tags are IMAP keywords**: a tag is stored on the server as a keyword, so Thunderbird and other
  clients see the same tags. The keyword is made from the name as Thunderbird does (lowercase,
  characters an IMAP atom can't hold become `_`, non-ASCII as modified UTF-7, `A` appended on a
  collision, at most 50 bytes for Dovecot); Thunderbird's built-in tags map to `$label1`–`$label5`.
  Renaming keeps the keyword; colors stay in Rave. A message has a tag when its cached flags carry
  the keyword, so the sync's flag reconcile (CONDSTORE) keeps tags current both ways. Tagging is a
  `UID STORE +FLAGS`, shown at once in the app; deleting a tag removes its keyword from the cached
  messages that have it, folder by folder. Keywords set elsewhere become tags with a readable name
  (modified UTF-7 decoded, `_` as a space); system and status keywords (`$Forwarded`, `$MDNSent`,
  `$Junk`/`NonJunk` and the like, `$Important`, Apple Mail's flag bits) are not tags. Folders whose
  PERMANENTFLAGS lack `\*` keep tags in Rave only (`message_tags`), with a note in the app; tags given
  before this change are pushed to the server once on the next sync.
- **"Select all N matching"** (`routes::bulk_jobs`, `crate::bulk_jobs`): `POST /api/bulk-jobs/count`
  counts a set (a folder with its list query string, or a search with its operators: the cache and
  Rave's index, as the results list); `POST /api/bulk-jobs` runs one action over it (read, unread,
  star, unstar, archive, move, trash, spam, delete, tag, untag) as a `tag_jobs` row of kind
  `bulk:<action>`. The set is fixed at the start (a whole folder from the server's UID list, a
  filtered list or a search from the cache), kept per folder as an IMAP sequence set with how far
  each got, and worked through in batches of 500 that are harmless to repeat, so a restart resumes
  it. Progress of every job is pushed as `JobProgress` over the WebSocket. A move keeps the
  server's COPYUID per batch (saved before the batch counts as done), and
  `POST /api/tag-jobs/{id}/undo` moves the messages back (once, a move that has ended); the job's
  `undo_count` of `moved` says how many it can. Each step keeps its folder's UIDVALIDITY (and the
  undo's, the destination's), checked by STATUS before every batch and before Undo: a change stops
  the job, or refuses with `BULK_FOLDER_RENUMBERED`. `expected` (the count the user saw, required
  for `delete`) makes the start refuse with `BULK_SET_CHANGED` and the new count as `detail` when
  the set differs; a whole folder is counted by STATUS, as the job takes the server's UID list.
  `delete` needs `confirmed` and refuses (`DELETE_NOT_CONFIRMED`) anything outside the trash
  (`folder_kind::emptiable`, not a leaf name) unless the account has none. At most 100,000 messages; refused in the demo.
  The same resolution serves the mbox export's `{"kind":"matching","set":…}` (at most 50,000).
- **Create filter from a search or a message** ([#88](https://github.com/henrikekblad/rave/issues/88)):
  the set of "Select all N matching" can also be a filter's conditions (`rule`: `conditions`,
  `match_mode`), alone or within a search (`query`): the cached messages the conditions match as
  the filter judges them (`db::filters::cached_matches`; a body condition looks at the snippet, the
  trash and junk are left out), and only what the filter would have seen on arrival
  (`db::filters::FilterScope`): the inbox plus the folder the search names with `in:`, no message
  from the user's own addresses (`db::follow_up::own_addresses`). `as_filter: true` takes a
  search's own results the same way; the action `filter` always does. A condition without a value
  is refused (400). The bulk action `filter` takes the rule's `actions` and
  `filter_name` (the job's title): flags and tags per batch, then the first move or delete (to the
  `\Trash` folder) as a move that can be undone; forwarding is never applied to mail already there
  (only forwarding: 400). `GET /api/filters` says with `sieve_push` whether Rave's own rules are
  handed to ManageSieve for this login. `sieve::is_sieve_capable` now asks that every condition
  and action has a Sieve form and that there is a condition: a regex condition, or no condition,
  had been left out of the generated script while the IDLE path skipped the rule as "in Sieve",
  and the sender-domain conditions are now generated as `address :domain`. Mail search's `cc:` /
  `-cc:` are `PostFilters` on `cc_addresses`. A condition field
  `subject_or_body` (Rave's own path only: either field matches, a negative comparison needs both)
  takes a search's free text. `POST /api/filters` with `first: true` (the web's rules from a search
  or a message) puts the rule first: in the list the lowest priority, in a server-side script at
  the top after the *Spam senders* rule and any spam test on top (`X-Spam-*`, `spamtest`,
  `virustest`; `Script::add_first`); agents' rules always go last. A From "contains" condition
  looks at the display name too (`MessageContext::from_name`; `header :contains "from"` in Sieve),
  is/starts/ends with at the address (`address`). Server-script rules carry `version` (a hash of
  their text): `PUT /api/filters/{id}` (`version`) and `DELETE /api/filters/{id}?version=` refuse a
  rule that changed place with 409 `FILTER_CHANGED`. In server-script mode Delete is written as
  `fileinto` the `\Trash` folder (listed back as Delete), no longer `discard`. ManageSieve push
  (`sieve::push_filters`): folder names in `fileinto` are UTF-8, Delete files into the `\Trash`
  folder, pushes run per login in the order asked, and the IDLE path leaves Sieve-capable rules
  to the server only while the server accepted the script they make (`sieve::pushed`), pushing
  again when new mail comes; a pushed rule's stop now also stops the Rave-only rules after it.
- **Filter preview** (board card #266, no migration): the filter editor restates the rule in plain
  words (`lib/filterPreview.ts`: a translated clause per condition and phrase per action, joined
  with `Intl.ListFormat`) and counts what it matches now with `POST /api/bulk-jobs/count` and the
  rule's set (`rule`, or the search itself while the conditions are still its), debounced 400 ms
  and cancelled (the request's `AbortSignal`) when the rule changes. For a `rule` the answer also
  carries `uncountable` (the places of the conditions the cache cannot judge:
  `db::filters::countable` gives `No` for `marked_spam` and for body or subject-or-body tests
  other than "contains") and `at_least` (a body "contains" is judged on the snippet, which is part
  of the text new mail is judged on); both are left out when empty or false, and `count` is still
  what an "Also apply" job takes. The editor offers no "Also apply" while `uncountable` is
  non-empty, nor with `at_least` for a rule that deletes or moves to the trash. The link to the search (`ruleSearchQuery`) is the conditions as
  operators with `in:INBOX` (or the search's own folders and dates), only when every condition has
  one and the rule needs all of them.
- **Filter suggestions** ([#89](https://github.com/henrikekblad/rave/issues/89),
  `crate::filter_suggest`, migration V145): the user's own moves (`POST /api/messages/move`,
  `/messages/move/bulk`) into a folder that is not a standard one (`tag_jobs::is_special_folder`)
  and tags added (`POST /api/tags/{id}/messages`, `/messages/bulk`) to a message that did not have
  it are counted per sender address, with its domain, and target (folder name or tag id) in
  `filter_learning`: at most 50 times per row, none older than 90 days, once per sender per request.
  Sessions an AI agent acts through (`AccountSession::is_agent`, account id `mcp:…`) are not
  counted; filters, bulk jobs and sync do not go through these handlers. The answer carries
  `filter_suggestion` (`key`, `by_domain`, `sender`, `kind`, `target`, `count`) when ≥ 3 times in
  30 days and ≥ 80 % of the sender's (or, with ≥ 2 senders, the domain's) filings of that kind went
  there, the domain is not webmail (`is_freemail`), no rule moves/tags there with a From condition
  all those senders match (`covered`; the ManageSieve script's rules in `SIEVE_SCRIPT` mode), and
  the key is not dismissed or paused (`filter_suggestion_muted`, 7 days after being shown).
  Messages from the user's own addresses or moved out of Sent or Drafts are not counted, and a
  domain of the user's own addresses is never suggested.
  `GET/PUT /api/filters/suggestions` (`enabled`; off clears the counts),
  `POST /api/filters/suggestions/dismissed` and `/dismissed/remove` (`key`).
- **Filter action *Save attachments to Files*** (`save_files`, `crate::files::filter_save`, no
  migration): the action's value is JSON (`folder_id`, absent for *Saved from mail* and `0` for
  the top of My files; `tag_id`; `kinds` `pdf` | `pdf_images` | `all`). Pictures with a
  Content-ID or under 20 KiB (`SMALL_IMAGE_BYTES`) and S/MIME or PGP signature parts are never
  saved. Rave runs it in `realtime::idle::process_new_messages` before the rule's other actions,
  also for a rule the ManageSieve server runs (`sieve::is_sieve_capable` and the generator leave
  the action out; a rule with nothing else is not written), and, while Rave pushes to
  ManageSieve, on mail a sync stores in another folder (`filter_save::folder_arrivals`: the rules
  the server runs, in order with their stops, for mail with attachments that arrived after the
  rule's `updated_at` and within 7 days; not Sent, Drafts, Trash, Junk, Gmail's virtual folders
  or shared mailboxes). `POST /api/filters/apply` runs it; bulk filter jobs leave it out, as they
  do forwarding. Once per rule and content: the file's version has `created_by`
  `filter:<rule id>`, and bytes with that mark and SHA-256 (in Files or its trash) are not saved
  again, checked again under the user's Files lock. The save goes through Files' ingest (upload
  slot, `FILES_MAX_UPLOAD_MB`, the quota: when full the rest is skipped and logged), with the
  `attachment:<folder>/<uid>/<n>` source, the message's tags and the action's tag, and the text
  read for search. Refused for agents (`filters::AGENT_ACTIONS`). In a server-side Sieve script
  (`SIEVE_SCRIPT`) the action is a comment in the rule's block, `# rave:save_files <options JSON>`
  (`sieve::script::SAVE_FILES_MARK`; first in the block, one line, the options checked and
  compacted by `filters::checked_save_files`; a rule that only saves has an empty block, valid
  Sieve); the parser reads it back as the action, and untouched rules keep their text. New mail
  is matched against the script's enabled, non-raw rules down to the first raw rule with `stop`
  or `return` in it (`sieve::script_rules`, read over
  ManageSieve without the edit lock, only when new mail has attachments, cached 5 minutes per
  login, 1 minute after a failed read, and dropped when Rave saves the script): in the inbox
  (`filter_save::script_inbox_arrivals` from `process_new_messages`, which runs no other action
  there) and in other folders as above. A script rule's `updated_at` is when Rave first read it
  (empty for the rules there at the first read since start), and its files' `created_by` is
  `filter:sieve-<hash>` of its match mode, conditions and save options (`filter_save::save_key`),
  since its id is its place in the script.
- **Global search** ([#116](https://github.com/henrikekblad/rave/issues/116),
  [search.md](search.md)): `GET /api/search/all?q=&limit=` asks each product's own
  search at once (the handlers of `POST /api/search` without the IMAP server, `GET /api/chat/search`,
  `GET /api/files/search`, `GET /api/contacts`, `GET /api/tasks` (plus the comments in
  `task_comments`; items with `list_name`, open before done, title matches first), and a `LIKE` over the title,
  place and description of the own and the shown other calendars' events), each within 800 ms,
  and answers `{query, groups: [{kind, status, total, items}]}` in the order mail, chat, files,
  contacts, calendar, tasks. `status` is `ok`, `off` (Files not enabled, no chat index, a mail-only
  query for chat), `timeout` or `error`; a slow product never holds up the others. Each group's
  items are that product's own search items, `limit` (1–10, default 5) per group. In the app it is
  an overlay (Ctrl/⌘+K, `/`, the rail's search button, the phones' *Search* tab) with the groups,
  *Show all in …* and quick jumps (chats and folders by name; commands are in the command palette,
  which the overlay's *Commands* link opens); mail search no longer shows chat hits.
- **Command palette context actions** ([keyboard-shortcuts.md](keyboard-shortcuts.md), board card
  #245 from issue #167): `lib/paletteContext.ts` keeps what mounted components offer
  (`usePaletteContext`, refs as `useViewActions`): the reading pane's action bar for the open
  message, `useBulkActions` for the selection, `TaskDetail` for the open task
  (`components/mail/paletteMailContext.tsx`, `components/tasks/paletteTaskContext.tsx`). The
  palette shows one context, the selection before the message, only in its own view, as the
  `context` group before every other (typed or not); entries run the component's own handlers
  once the palette's dialog is gone (`whenFound`), are not noted as recent, and show the key of
  their shortcut action (or the task panel's fixed key).
- **MCP: the command palette's actions and `list_shortcuts`** ([mcp.md](mcp.md), board card
  #251 from issue #168): `unsnooze`, `mute`, `unmute` and `mark_folder_read` (`mail.organize`)
  run the web's own routes (`routes::snooze::unsnooze_messages`, `routes::mute`,
  `routes::messages::mark_all_read`) with the agent's session; mute only in the user's own
  folders, `unsnooze` only in the Snoozed folder, answers are counts. `mark_folder_read` without
  a folder marks the badge's folders (`unread_badge::counts`) one by one, shared mailboxes left
  out. `list_shortcuts` (`settings.read`, `mcp/tools/shortcuts.rs`) resolves the user's keys as
  `resolveBindings`/`withoutAdvanced` do, from `backend/src/mcp/shortcuts.json`: the frontend's
  sets written out by `frontend/src/lib/shortcuts/shortcutTable.ts`, whose test fails when the
  file differs (`UPDATE_SHORTCUT_TABLE=1` rewrites it). `ACTION_TOOLS` maps actions to tools; a
  tool is named only when the token has its scope and the server offers it. Not added: forward,
  report spam (rspamd training), empty office documents, global search.
- **Shortcut set on the onboarding page** ([keyboard-shortcuts.md](keyboard-shortcuts.md),
  [sso.md](sso.md), board card #250 from issue #168): the SSO invitation page
  (`app/onboarding/page.tsx`) offers the four sets as radio cards, none picked (the default
  stays). A pick is kept in `localStorage` (`rav-onboarding-shortcuts`, with its time; dropped
  after 8 days, `lib/shortcuts/onboardingChoice.ts`) because the page has no session; the first
  `PreferencesLoader` load after sign-in takes it once and saves it as `keyboard_shortcuts`, the
  setting Settings → Keyboard shortcuts writes. No server change.
- **Command palette prefix searches** ([search.md](search.md), board card #224): a leading `@`
  searches contacts, `#` notes and `!` tasks (`components/shared/palettePrefix.tsx`), through
  each product's own search as the global search's groups do (`GET /api/contacts?q=`, one row
  per person; `GET /api/notebook/search`; `GET /api/tasks?q=&status=all`, open cards and title
  matches first, the list name from `/api/tasks/lists`), at most 8 hits and *Show all in …*. A
  prefix is plain text while its product is off. Rows are drawn by `useDescribeHit`
  (`components/shared/searchHitRow.tsx`), shared with the global search. The prefixes are fixed;
  with nothing typed a hint line under the list names them (`/` included).
- **Command palette from any view**: every command of the Ctrl/⌘+P palette works wherever you
  are; one for another product switches to it and acts once it is on screen (`lib/crossView.ts`:
  views offer New/Upload with `useViewActions`, `runViewAction` waits for them). New commands for
  creating things in each product, Files' New and Upload, Settings sections from the settings
  registry, *Mark all mail as read* (asks first) and *Search everything*; each shows its key in
  the shortcut set in use and has keywords in every language plus English.
- **Text inside files** ([search.md](search.md#files)): a Tantivy index per
  user for Files (`DATA_DIR/<user>/tantivy-files/`, `search::files`) with each live file's name
  and the text of its current version, read by `search::extract::Extractor` (Rave's readers and the
  built-in OCR) under the attachment rules. `files::text` reconciles it with the database
  after every change (the routes' and imports' `FilesChanged`, the hourly maintenance) from the
  file rows and the index's fast fields, so the reading queue lives in the index (no migration)
  and a restart resumes it; at start every user with files is reconciled once (the backfill), and
  one reader for the server works through the queue, a content (SHA-256) read once and its text
  kept while its blob is. `GET /api/files/search` matches free words in the name or text (name
  matches first, then by score), `content:` in the text only, `name:` in the name only, and adds
  `snippet`/`snippet_highlights` to text matches; `GET /api/status` has `search.files_text`
  (`files`, `pending`).
- **Paperless-ngx date syntax in the Files search** ([files.md](files.md#working-with-files)):
  `files::query` reads `created:` (the same range as `date:`, which now takes the same values),
  `added:` (`files.created_at`) and `modified:` (`files.modified_at`; mail attachments and chat
  files use the message's date for both) with Whoosh's forms: a day, month or year, `today`,
  `this|previous week|month|quarter|year`, a signed relative time (`-1 month`, `-2weeks`, alone
  meaning from then until now) and `[A to B]` ranges with `now` and open ends (`*`). Relative
  times use calendar months and years (chrono) from the request's time, days in UTC. The Files
  query uses `search::mail::tokenize_query_brackets`, which keeps a `[...]` after the colon of
  `date:`, `created:`, `added:` or `modified:` in one token (as `search-parser.ts`); mail's `tokenize_query` and its `date:`/`after:`/`before:` are unchanged.
  The Paperless import turns saved-view rules 13–16 (added/modified before/after, the day left
  out) and 43–46 (created/added to/from) into such ranges, and the relative dates Paperless
  keeps in the full-text rule (20, comma-separated, `created:[-1 week to now]`,
  `added:"previous month"`) into the same operators.
- **Payment details of Nordic and Swiss invoices** ([files.md](files.md#document-fields), board
  card #237): `files::docs::payment` gains `lines` (the Finnish virtual bar code, versions 4 and 5,
  and the Danish FI payment line `+71/73/75/01/04/15`, both `Source::Slip`), the Swiss QR-bill in
  `qr` (`SPC` payload, QRR only with a QR-IBAN, SCOR, due date from the Swico `//S1` `/11/` date
  and `/40/` net term, at most 3650 days; QR amounts finite and at most 999 999 999.99, EPC's too), and in `text` Norwegian account numbers (mod 11), Danish reg. + account
  numbers (no check digit, so `Account::checked` is false and they are never strong by
  themselves), KID (Luhn or mod 11, `-` for 10; the whole run of digits, at least 5), the Finnish reference (7-3-1) and labels that
  only give a checked reference (`FI_REFERENCE_CHECKED`, `CH_REFERENCE_CHECKED`, passed over after
  `NOT_PAYMENT_REFERENCE`). New `AccountKind`s `NoAccount`, `DkAccount`, `Fik(card)` and
  `ReferenceKind`s `Kid`, `FiReference`, `QrReference`, `Fik`; their `kind` keys in the *Payment*
  section are `no_account`, `dk_account`, `fik`, `dk_giro` and `kid`, `fi_reference`,
  `qr_reference`, `fik`. `found::READERS` is 5, so kept results are read again. Bare
  `betalingsservice` and `avtalegiro` no longer make an invoice a direct debit (FI cards and giros
  offer them); phrases that say it is paid that way do. No migration.
- **Searchable PDFs in Files** ([files.md](files.md)): `ocr::searchable` builds the PDF in
  Rust (lopdf) from Tesseract's hOCR, with Tesseract's glyphless font (Type0/Identity-H, render
  mode 3), JPEG passthrough and the image placement tracked by `ocr::pdf`'s page walk;
  `ocr-worker --kind searchable` (exit 67: skip). `files::searchable` runs after `files::text`
  read a file with OCR when the user's `files_searchable_pdf` (user_meta, no migration) is on: a
  version with `created_by = "searchable-pdf"` and the original name in its note, the original
  version pinned, a picture renamed to `.pdf`; `restore_version` and old-version downloads take
  the name and type back from the note. `GET/PUT /api/files/settings`.
- **Scan folders** ([files.md](files.md)): `files::scan_folders` keeps the user's list as JSON in
  the `user_meta` key `files_scan_folders` (no migration): `[{id, name, folder_id, tag_id}]`, at
  most 12, names up to 40 characters and unique ignoring case, a live folder and an existing tag
  checked on `PUT /api/files/settings` (`scan_folders`, the whole list; ids kept, made for new
  entries); an entry kept as it was may keep a folder deleted since, which `GET` marks `broken`.
  The web app sends the usable ones to the Android app as `scan-presets` (launcher shortcuts);
  a shortcut's `scan-result` carries `preset`, and the save dialog tags each uploaded file with
  the existing `PUT /api/files/{id}/tags/{tag}`.
- **OCR language order per file** ([search.md](search.md#languages), issue #161): the OCR's
  languages stay `OCR_LANGS` or the derived list, but which comes first is chosen per file from
  its content (`ocr::order`, whatlang limited to those languages): a mail's subject and text for
  its attachments, a PDF's text layer for its scanned pages, else the configured order; then one
  more reading when the first reading is clearly in another of the languages (also after a
  mail's text chose the order: the page itself decides). `Ocr::key` keeps the configured list, and a change that
  only drops or reorders languages reads nothing again (mail and Files).
- **WebDAV modification times and checksums** ([files.md](files.md#working-offline-two-way-sync),
  board card #261): `webdav::oc`. `X-OC-Mtime` (Unix seconds, a fraction cut off) on PUT,
  COPY and MOVE sets `files.modified_at` (`files::db::set_modified`, as the imports'
  `keep_modified`; no migration) and answers `X-OC-MTime: accepted`, so `getlastmodified`,
  `Last-Modified` and the web app's *Modified* are the client's time; `file_versions.created_at`
  stays the save time, and `If-Modified-Since` compares the later of the two. Not on a stale
  save's conflict version. PROPPATCH sets it from `DAV:lastmodified` (rclone's `SetModTime`),
  `DAV:getlastmodified` (Unix seconds or an HTTP date; 409 when neither, removal 403) and
  `Win32LastModifiedTime` (kept when it reads as a date, else taken and dropped as before);
  other `DAV:` properties stay 403 and the files root's times too. The current version's
  SHA-256 is `oc:checksums` (`SHA256:<hex>`, asked for by name or in `include`, not in
  `allprop`) and `OC-Checksum` on GET, HEAD and PUT. A PUT's `OC-Checksum` (`SHA256`, `SHA1`,
  `MD5`; others skipped) is checked as the body streams (SHA-1/MD5 hashed beside the staging's
  SHA-256 only when sent): 400 and nothing kept when it differs. rclone's webdav backend reads
  only `SHA1:`/`MD5:` from `oc:checksums`, so no hash is shared with it; storing a SHA-1 would
  need a column on `file_blobs` and was left out. `vendor=nextcloud` does not fit (it wants
  `/dav/files/<user>` for chunked uploads and asks the server to recalculate a hash with
  `PATCH`); `owncloud` (and `rclone`) do. Names that differ only in case stay one file (the
  case-insensitive `name_key` is the design: Finder and Explorer address files in any case).

- **Split inbox** ([mail.md](mail.md#split-inbox), board card #50, issue #70): Gmail's five
  categories (Primary, Promotions, Social, Updates, Forums), one per message in
  `messages.category` (V162, 0 = Primary, also for mail not classified yet). `inbox_tabs`
  classifies when the sync stores a row (`upsert_headers`, the cold-start path too) from header
  facts kept as bits in `messages.mail_signals` (List-Id, List-Unsubscribe, List-Post,
  Precedence, Auto-Submitted, bulk-mail service headers, `X-Rave-Gmail-Category`; `list_id` is
  stored too) and the user's data: sender rules (`sender_tabs`), a reply to mail in Sent whose
  To or Cc has the sender, a contact, someone written to or an own identity (cached per
  `sender_trust_version`). First match wins: per-message choice (`messages.category_manual`, kept
  apart from the facts so the backfill still reads them and Undo never touches them), sender
  rule, reply to the user, known person without list headers, Gmail's category on fetched mail
  (only away from Primary: Rave does not write `X-Rave-Gmail-Category` yet, and fetching and
  importing remove any copy a message brings), a social network's domain (compiled-in list),
  auto-generated, list headers (List-Post or `Precedence: list` = Forums, a no-reply sender =
  Updates, else Promotions), a bulk-mail marker or no-reply sender = Updates, else Primary.
  No DNS lookups, no lists fetched. The header fetch asks for the extra fields; older mail is
  filled in by `backfill_categories` only while the user has the split inbox on (the inbox,
  then folders accounts deliver into; cached raw headers first, else a narrow
  `UID FETCH (BODY.PEEK[HEADER.FIELDS (…)])`, 2000 rows per cycle; a failed fetch is bisected as
  the header backfill does, and a message that still fails or that the server no longer has is
  classified without facts; it reads the sender rules inside its write; once done it goes round
  again when the tab counts still see unclassified mail). `idx_messages_folder_unclassified` is
  partial on the inbox only (`folder = 'INBOX'`, named literally in the queries): outside the
  folders with tabs nothing is ever read. Which categories have a tab
  is the setting `display.inbox_tabs` (`display.split_inbox` turns it on, off by default): a tab
  is `category = ?` (`idx_messages_category_folder_date`, category first so that queries without a
  category term keep their older indexes), Primary `category IN (the categories without a tab)`,
  whose page walks `idx_messages_folder_date_thread` in list order and whose count reads a range
  per category, so changing the tabs changes no row and needs no backfill; unread per tab comes
  from V074's partial unread index, as the per-account counts. Routes: `tab=` on the folder
  list (and *Select all N matching*), `GET /api/folders/{folder}/tabs?source=`, `POST /api/inbox-tabs/move` (teaches
  the senders by default, `only_message` marks the messages; one pass per tab folder for all
  the senders, at most 500 distinct senders, else 400) and `POST /api/inbox-tabs/undo`
  with what the move returned. List rows carry `thread_key` (their conversation), so a selected
  conversation stays selected when its row comes to stand for another of its messages.
- **Inbox types** ([mail.md](mail.md#inbox-type), [#200](https://github.com/henrikekblad/rave/issues/200)):
  `display.inbox_type` (`default`, `unread`, `starred`, `sections`) and `display.inbox_sections`
  (a JSON array of at most four `{kind: search|tag|account, id, name}`) in `user_meta`. The web
  app shows each section as its own list: `section=<spec>` and `except=<spec,…>` on
  `GET /api/folders/{folder}/messages` (`unread`, `starred`, `tag:<id>`, `source:<id>|direct`,
  `search:<saved search id>`; `db::messages::SectionCondition` in `ListFilter`), each section
  leaving out those before it, so a message shows in the first it matches. With conversations on
  (`except_threads`) a conversation with a message in an earlier section is left out whole
  (`thread NOT IN (SELECT … AND <earlier>)`, under the list's other filters). A saved search is
  resolved to the UIDs it finds in the folder (`search::mail::matching_in_folder`, 5000 newest).
  A section's list is not acted on as a whole: `parse_list` (conversations, *Select all N
  matching*, exports) refuses `section`/`except`, and the web app sends the inbox's own list
  there. The split inbox's tabs are off with any type but Default (the web app asks for no tab).
- **S/MIME signatures checked** ([mail.md](mail.md#smime), board card #258, phase 1): the
  `rave-smime` crate (`backend/crates/smime`) reads S/MIME from a message's top-level
  Content-Type (`multipart/signed` with the PKCS#7 protocol, `application/pkcs7-mime` with
  `smime-type` signed-data or enveloped-data, else the blob's own type) and checks a signature
  with OpenSSL (`openssl` crate, already linked through native-tls): `PKCS7_verify` over the
  exact bytes of the signed part (retried in canonical CRLF form for mail stored with bare LF),
  then the signer's chain apart (`X509_verify_cert`, purpose S/MIME signing, the certificates the
  signature carries as intermediates) against the OS roots (`X509_STORE_set_default_paths`),
  then From against the certificate's rfc822Name and emailAddress. Dates are judged at the
  signing time, as Thunderbird and Outlook do: the first signer's signingTime attribute
  (`PKCS7_get_signed_attribute` through openssl-sys; signed), or without one the Date header,
  when that time falls within the signer certificate's validity and is no more than
  `CLOCK_SKEW_SECS` (an hour) in the future (`judged_at`); otherwise now. An implausible
  signingTime is not replaced by the Date (unsigned); a store is made per check with that time
  (`X509_VERIFY_PARAM_set_time`). A chain valid then but expired now stays `valid` with
  `expired_on` (the first expiry in the chain) and `signed_at` in the status. Verdicts, worst
  first: `invalid`, `unknown_issuer`, `expired` (also not yet valid, anywhere in the chain),
  `address_mismatch`, `valid`, `not_checked`; no OCSP or CRL. OpenSSL reads the BER that NSS
  and others send (RustCrypto's `cms` is DER only). Signatures over 1 MiB and blobs over 64 MiB
  are not read; malformed input is an invalid signature (truncation and noise tests).
  `fetch_body` takes the content out of opaque signed-data (no verification there), so the
  reading pane, the cache, search and agents get its text and attachments; the outer header
  stays. For `multipart/signed` it reads only the signed part (`rave_smime::signed_part`, child
  0) and lists the signature part (child 1, `signature_part`) after its files, so a part added
  after the signature is never the body or an attachment; `verify` makes a multipart/signed with
  more than two children `invalid` ("the message has parts outside the signature", the
  signer's details kept, its certificate not), and so does the browser for a decrypted message
  whose delimiter after the signature is not the closing one (`InnerSignature.outside`; it
  shows only the signed part). The paperclip leaves out a signature part only as child 1 of a
  multipart/signed (`imap::parse::has_attachments`), and an opened signed message clears it only
  when what it lists is its signature and nothing else (an empty list keeps it). `messages::read` checks the signature each time (`smime::status`, one
  `fetch_raw_bytes`, on a blocking thread; never cached) and returns it as `smime_status`
  (`kind`, `verdict`, `signer`: subject, issuer, addresses, validity, SHA-256 fingerprint,
  serial; `opaque`, `reason`, `signed_at`, `expired_on`); encrypted mail needs no fetch. A body
  cached as its `smime.p7m` blob (before this) is fetched again. MCP `get_message` adds `smime`
  (kind, verdict, signer addresses). The web shows the line above the body with the details in a
  popover (and *Certificate expired on … (valid when signed)* with `expired_on`), hides
  `smime.p7s` (and an encrypted message's `smime.p7m`) from the attachment chips and from
  forwards, and says an encrypted message cannot be opened yet. Test messages:
  `backend/testdata/smime` (`make.sh`, a self-signed certificate); the crate's tests make a
  root, an intermediate and end-entity certificates as they run.

- **S/MIME, phase 2** ([mail.md](mail.md#smime), board card #258): per-user migration V163
  adds `smime_certs` (senders' certificates: one row per address, keyed by SHA-256 fingerprint
  and address, the DER, subject, issuer, serial, validity, the signature's SMIMECapabilities
  attribute as DER, a `trust` column for a later "trust this certificate", first and last
  seen) and `smime_identities` (the user's own: certificate and issuer chain as DER, addresses,
  details, and `private_key_enc`, the browser's sealed PKCS#8), so encrypting and signing need
  no migration. `smime::status` keeps a `valid` signature's certificate (`keepable`,
  `db::smime::record_seen`; last seen only moves forward); no backfill (it would read every
  signed message whole from IMAP). `TrustStore::system` adds `MOZILLA_EMAIL_ROOTS`
  (`crates/smime/roots/mozilla-email.pem`, 83 roots with `CKA_TRUST_EMAIL_PROTECTION
  CKT_NSS_TRUSTED_DELEGATOR` from NSS 3.135's certdata.txt, roots with an email distrust-after
  date left out; `roots/generate.py` checks the pinned SHA-256 and writes the bundle; MPL 2.0,
  in NOTICE). `sender_trust::with_smime` sets `SenderTrust::smime_signer` for a `valid`
  signature whose certificate names From; the web's `trustLevel` shows it as verified after
  the warnings and lists it in the details. The reading pane's invalid line adds the mailing
  list hint. Decrypting: `GET/POST /api/smime/identities`, `GET/DELETE
  /api/smime/identities/{id}` (the server reads the certificate itself, refuses a key that is
  not a sealed JSON envelope or a certificate without an address); `GET
  /api/messages/{folder}/{uid}/smime-envelope` (the enveloped-data read by OpenSSL CMS and
  written as DER, so BER from NSS reaches the browser definite-length) and `POST
  /api/messages/{folder}/{uid}/smime-signature` for a signature inside a decrypted message,
  which never sends the message: the browser (`lib/smime/inner.ts`) sends the signed-data
  without its content and the digest of what was signed, made with the SignerInfo's digest
  algorithm (WebCrypto's SHA-1/256/384/512): for `multipart/signed` the first part in canonical
  form (CRLF), for opaque signed-data the eContent, cut out of the signature byte for byte by a
  small BER walker (`lib/smime/ber.ts`; PKI.js re-encoding could change signed bytes). The
  server (`rave_smime::verify_digest`, `crates/smime/src/digest.rs`) refuses a signature with
  content (400), checks every SignerInfo's signature over its signed attributes
  (`CMS_SignerInfo_verify`), compares messageDigest with the digest sent, then judges the
  signer's chain at signing time with the cached From and Date as for an outer signature
  (`judge`), and keeps a valid certificate; no signed attributes, another digest algorithm or
  one the browser lacks is `not_checked`, shown as such without sending anything. Per user 30
  checks at once, then 2 a second (429 `RATE_LIMITED`); the body is limited to a base64
  signature of `MAX_SIGNATURE_BYTES`. The browser
  (`lib/smime`, PKI.js 4 and asn1js, BSD-3-Clause, loaded on demand) reads PKCS#12 (PBES2 only;
  3DES/RC2 files throw `legacy-pkcs12`; the certificate kept is the one whose public key is the
  private key's, RSA modulus and exponent or EC point by JWK export, localKeyId first, else
  `key-mismatch`), seals the key (PBKDF2-SHA-256 600,000 rounds,
  AES-256-GCM), picks the identity a recipient info names (issuer and serial or key id) and
  decrypts: RSA PKCS#1 v1.5 key transport in `rsa.ts` (WebCrypto lacks it; BigInt CRT with
  message blinding and exponent blinding, a random 64-bit multiple of p - 1 and q - 1 added
  each time; a ciphertext shorter than the modulus is left-padded as OpenSSL does, a longer one
  refused; a padding failure gives a random key, RFC 3218), RSA-OAEP through PKI.js, ECDH
  key agreement in `decrypt.ts` (X9.63 KDF with SHA-1/256/384/512, SHA-224 schemes are
  `unsupported-cipher`; AES key wrap; PKI.js puts an absent ukm into the shared info as an
  empty one), AES-CBC content; authEnveloped-data (AES-GCM) is `unsupported-format`. Decrypted
  HTML is shown with remote and proxied images held back (only `/api/inline/` parts), as
  decrypted PGP mail is. Test data: `src/lib/smime/__tests__`
  (`make-fixtures.sh`), the crate's tests (BER envelope, capabilities).

- **S/MIME revocation** ([mail.md](mail.md#smime), board card #258): `rave-smime`'s
  `revocation` module checks the verified chain (`chain_result` now returns it, the signer
  first) of a `valid` or `address_mismatch` signature at `now`, whatever the signing time, from
  the CRLs the signature carries (PKCS#7 `crls`, `CMS_get1_crls` for the digest check, at most
  16) and those of the `TrustStore`'s `CrlSource` (`with_crls`), which hears every http(s)
  cRLDistributionPoints URI of every certificate but the anchor (`wanted`, at most 4 a
  certificate). A list counts when its issuer name is the certificate's issuer, it verifies with
  the issuer's key (`X509_CRL_verify`), it is not a delta CRL, it has an
  issuingDistributionPoint only when it came from the certificate's own point, its thisUpdate is
  not ahead (the clock skew), and for "not revoked" when it is current (nextUpdate, or 7 days
  without one); a revocation in an out-of-date list still counts, a certificateHold there does
  not. Any revoked certificate in the chain makes the verdict `invalid` ("certificate revoked" /
  "issuer certificate revoked"), drops `expired_on` and the certificate to keep; the status gets
  `revocation` (`state` good/revoked/unknown, `source` fetched/signature, `list_issued`,
  `revoked_at`, `revoked_reason` in RFC 5280's names, `issuer_revoked`, `unknown`:
  no_list/pending/unusable/stale), `None` when there is nothing to check with. The server
  (`src/smime_crl.rs`, `SMIME_CRL_FETCH`, off by default; never in the demo) keeps the lists in
  `DATA_DIR/smime-crls` (a file per URL's SHA-256, `index.json`, at most 500): a newly wanted
  URL is due after a random 5–60 minutes, a fetched list at its nextUpdate clamped to 1–24
  hours, a failure after an hour doubling to a day, conditional requests with ETag and
  Last-Modified, and a list no certificate wanted for 90 days is dropped; a task looks every
  10 minutes, at most 20 lists a round. Fetches use `CalendarHttp::for_signed_files` (the
  calendar client's resolver policy, redirect checks and timeouts, plain http to public hosts
  allowed, `SMIME_CRL_ALLOWED_PRIVATE_HOSTS`, `MAX_CRL_BYTES` = 32 MiB). OCSP is not asked
  (neither online nor stapled responses in `otherRevocationInfo`). Test data: the crate's tests
  make lists with `X509CrlBuilder` (reason codes, stale, forged, the issuer revoked, lists inside
  the signature); `backend/testdata/smime/test.crl` (`make-crl.sh`) for the store's tests.

- **Only the signed part of OpenPGP signed mail** ([mail.md](mail.md#pgp)): `parse_body`
  reads child 0 of an OpenPGP `multipart/signed` (`pgp_signed_parts`, as `rave_smime::signed_part`
  for S/MIME) for the text, HTML and files, lists child 1 when it is `application/pgp-signature`,
  and detects the PGP status on the whole message; `PgpMessageStatus.outside` is set for more
  than two children, and the web then shows *Invalid signature* without verifying. Per-user
  migration V172 marks signed messages (an attachment list naming a PKCS#7 or PGP signature, or
  such headers) `indexed = 0` with their attachment indexing reset, so the deep indexer replaces
  index entries made with the parts beside the signed one (V171 had dropped the S/MIME bodies
  but kept them indexed), and drops cached OpenPGP signed bodies.

- **Bookings found in mail** ([calendar.md](calendar.md#bookings-found-in-mail), board card
  #264): `bookings::extract` reads a mail's HTML with html5ever's tokenizer (the version ammonia
  already brings) into a small element tree: `<script type="application/ld+json">` blocks (also in
  an HTML comment, with `&quot;` or trailing commas; a list or an `@graph` gives several objects)
  and top-level microdata items (`itemscope` without `itemprop`; values from `content`, then
  `href`/`src`/`datetime`/`value` as microdata defines them, else the text; no `itemref`),
  both as JSON objects with `@type`. `bookings::normalize` makes the seven reservation kinds
  into a `Booking` (kind, status, name, number, from/to/place, start and end as the wall clock
  where they happen plus their UTC offset in minutes, reference, seat, gate, party size, people,
  an http(s) link): flight numbers get the airline's IATA code in front, dates are read with a
  space or a `T`, without seconds, with fractions, with `+0100`, `+01:00`, `Z` or no offset, or a
  date alone (years 2000–2100); an end before the start is dropped; reservations nested in an
  order (`subReservation`, `reservation`, `itemListElement`, ...) are found, at most 20 a mail,
  and the same booking for several people is merged. No text heuristics. Per-user V165:
  `mail_bookings` (Message-ID × index: item key, kind, the booking as JSON, start and end in
  epoch seconds, times without an offset counted as UTC), `mail_booking_scans` (messages read,
  with the count and the reader's `bookings::VERSION`; only mail that mentions schema.org gets a
  row) and `mail_booking_links` (per item key: the calendar event and dismissed; when a newer
  reader reads a message again and a booking's key changes, `store::save` copies the link to the
  new key for the same index, kind and start). The item key is
  a SHA-256 of the kind, the reference and the trip (flight/train/bus number and departure) or
  place, else what and the start date. A message is read once, when `messages::read` returns its
  body (fetched or cached) and in the deep indexer, never in junk or trash or without a
  Message-ID; `MessageDetailResponse.bookings` gives the count. Routes: `GET
  /api/messages/{folder}/{uid}/bookings`, `POST|DELETE
  /api/messages/{folder}/{uid}/bookings/{idx}/calendar` (`calendar`, `time_zone`, and the
  title and description the web app writes in the user's language; the event goes through
  `calendar::events::create` in one of Rave's own calendars, source `mail`, quiet, UTC times when
  both ends have offsets (an arrival without one after a departure with one stays floating when
  the booking names two different places, else takes the departure's offset), else floating in
  `time_zone`, all day `{first}T00:00:00`–`{last}T23:59:59` for dates as the form stores them;
  a linked event that still exists is updated through `calendar::events::update` instead), `GET
  /api/bookings/upcoming?days=` (1–90, default 14; under way included; the newest mail of each
  item key outside junk and trash; long-over rows of uncached mail pruned) and `POST
  /api/bookings/{key}/dismiss` (`dismissed`, default true). The web app: `BookingCard` in the
  reading pane, `HappeningSoon` in the calendar toolbar and drawer, `lib/bookings`.

- **Bookings without schema.org data** ([calendar.md](calendar.md#boarding-passes-wallet-passes-and-senders-without-schemaorg),
  board card #272): a new crate, `rave-itinerary` (`crates/itinerary`), written from the public
  specifications only (no code or extractor rules from other itinerary readers, which are
  LGPL): `bcbp` parses IATA BCBP "M" texts (mandatory items of each leg, the first leg's unique
  conditional items for the date of issue, the repeated ones for the marketing carrier; the
  security part is not checked) into one all-day flight booking per leg, the day of the year
  given its year from the date of issue (first such day on or after it) or else the mail's date
  (`when::day_of_year_near`: first such day on or after the mail's date less 7 days, within a
  year); `pkpass` reads `pass.json` from a `.pkpass` zip (8 MB, 500 entries, 1 MB inflated) and
  takes a BCBP barcode first (its time from the semantic tags or `relevantDate` on the same
  day), then the semantic tags (flights, trains, buses, events), then a boarding pass's two
  primary fields; voided passes, coupons, store cards and boats give nothing; `uic` reads the UIC
  918.3 container (`#UT` v1/v2, zlib records at most 64 kB inflated, `U_HEAD`, `U_TLAY` as a text
  grid) but no booking until FCB (`U_FLEX`, ASN.1 UPER) is decoded; `rules` are TOML files
  (`from` domains, `subject` and `markers`, `source` body/pdf/ticket, fixed values, `each` to
  split the text, a regex per field with named groups for dates and times, a year from the mail
  when missing, a time alone for the end on the start's day or the next), checked when loaded,
  matching nothing unless every marker and the fields a booking needs are found; `merge` makes
  one booking of the same kind, day and number (and reference when both have one). `rave_itinerary::bookings(&Sources, &Rules)` is the one entry point (the mail's text, the schema.org reader's bookings, Wallet passes, barcode contents, PDF texts in; every booking out, merged); the server's schema.org reader still runs in the server and hands its bookings in, and is meant to move into the crate. Rave ships
  sender rules (`rules/*.toml`): `sj.toml` (SJ's Swedish booking confirmation, `each` journey
  from its date line, the train line's `tåg <n>`, the travellers by the line before their fare
  category; tested on a made-up mail in its text and HTML forms, the HTML through the server's
  `html_to_text`), and `eurowings`, `swiss`, `brusselsairlines`, `iberia`, `amadeus`,
  `fcmtravel`, `regiojet-bus`, `regiojet-train` and `aohostels`, tested in `rules/senders.rs` on
  KDE Itinerary's CC0 sample mails (`autotests/extractordata/`, CC0 per its `REUSE.toml`; only
  the samples, never its LGPL extractor scripts) with the personal data replaced and a REUSE
  `.license` file beside each (`fixtures/README.md`), the HTML one through `html_to_text`
  (`rave-text` as a dev-dependency). SWISS's mail is HTML whose cells may come out on one line or
  several, so its patterns take `\s+` between cells and the test reads both forms. A rule has one
  kind, so RegioJet's buses and trains are two rules told apart by the connection (`(SA)` against
  `(RJ, RJ 1010)`). `norwegian`, `bookingcom`, `bookingcom-sv`, `witbooking` and
  `witbooking-es` are tested on hand-written fixtures modelled on the layout of real
  confirmations, with no real data (`fixtures/README.md`); the one language per rule (markers
  must all be there) makes Booking.com and WitBooking two rules each, and their subjects keep the
  same domain's other mail (property messages, offers, reviews, taxi bookings) out. Norwegian's
  `each` is the flight row (`XY1234-2027 mar 12 07:05 <city>`); a second flight as a second row
  is assumed, only one-flight mails being known. Checked first: Airbnb's confirmations carry
  schema.org JSON-LD (HTML-escaped, which the reader takes) and Ryanair's microdata, so they need
  no rule. `merge::same` without a number no longer joins two bookings with the same
  reference and different times (both ways of a bus ticket on one day); `rules/examples/` has five for made-up senders with their mails in
  `fixtures/`. `BOOKING_RULES_DIR` adds an administrator's rule files
  (`Rules::builtin_with_dir`: `*.toml` by name, at most 200 of 64 kB; each skipped one, and each
  that replaces a built-in rule by its id, comes back as `rules::Loaded` for the log), loaded
  once at start into `bookings::rules()`, which `scan` and the attachment readers use. Dependencies: `serde`, `serde_json`, `chrono`, `regex`, `flate2`, `zip`
  (all already in the tree) and `toml` 1 (MIT/Apache, already in the lock file). Barcodes in
  pixels: `rave-decode`'s `ocr::barcode` with [rxing](https://github.com/rxing-core/rxing) 0.9
  (Apache-2.0, a pure-Rust ZXing port, no unsafe code; without default features, so no image,
  imageproc or 1D codes), PDF417, Aztec, QR and Data Matrix, the first two PDF pages rendered at
  3000 px; Aztec and Data Matrix detectors start at the picture's centre, so when the whole
  picture gives nothing the dense patches (cells a quarter to three quarters dark) are cut out
  and tried, at most 12; contents as bytes (ISO 8859-1 back to bytes), base64 in JSON from
  `ocr-worker --kind barcodes --input image|pdf` (`ocr::render::barcodes_in`, the worker's
  limits and the user's slot). The server: `bookings::VERSION` 3; `bookings::scan` now also runs
  the rules over the HTML made plain (or the plain text) with the message's From, subject and
  date (`store::facts_of`), and returns `Scanned` (found, read now, date); when a message was
  read now, is at most 60 days old and has a Wallet pass, a PDF or a picture sent as a file
  (`itinerary::input_of`: 10 MB, pictures from 2 kB, at most three files),
  `bookings::read_attachments` reads them (`itinerary::from_attachments`) and merges what they
  hold into the message's bookings (`store::add`, which also records the scan): on opening in
  the background (a cached body's attachments fetched with `fetch_attachments`), in the deep
  indexer inline. When that changed what the message has (`store::Added::changed`: a booking
  more or one filled in, compared with what was kept), the user whose data it is gets the
  WebSocket event `BookingsFound { folder, uid, count }` (for a shared mailbox's folder that is
  the member who opened it; never pushed, no badge): the web app sets the cached message's
  `bookings` to `count` (or loads the message again when its answer has not come yet), and
  loads the message's bookings and "Happening soon" again (`lib/bookings`
  `applyBookingsFound`). `itinerary::{from_itinerary, to_itinerary}` map the crate's `Booking`
  to the server's field by field. No migration, no API change.

*In the app*

- **Signing PDFs** ([files.md](files.md#signing-a-pdf), board #265): *Sign* in the attachment
  and Files previews (`components/pdfsign/`). The browser stamps the pages with
  [`@cantoo/pdf-lib`](https://github.com/cantoo-scribe/pdf-lib) (MIT; the maintained fork of
  pdf-lib, chosen for its incremental save and its decryption of owner-password PDFs), loaded
  only when signing; `lib/pdfSign.ts` turns places kept as fractions of the page as pdf.js shows
  it (crop box within the media box, `/Rotate` applied) into the page's own coordinates and
  saves an incremental update, so the original bytes and an earlier digital signature stay as
  they were (a PDF encrypted with only an owner password is decrypted and written anew). The
  page view is the attachment preview's `PdfPreview` with a layer over each page (`pageOverlay`,
  `onPageChange`, `data`). Typed signatures use Dancing Script or Caveat (SIL OFL 1.1, Latin and
  Latin Extended, in `public/fonts/signature/` with their licences, loaded with the FontFace API)
  drawn to a canvas; drawn ones come from a pointer-events pad; both are PNGs with a transparent
  background cut to the ink. The date is Helvetica text in the user's date format, digits only.
  Reply attaches the copy through the forward's draft upload (`attachToOpenCompose`, Send waits
  for it); Forward replaces the one attachment (`attachForwardedFiles(message, replace)`).
- **Keyboard shortcut sets** ([keyboard-shortcuts.md](keyboard-shortcuts.md)): Gmail (default),
  Outlook or Thunderbird keys, or none (Settings → Reading, saved with the account). Actions are
  defined once (`lib/shortcuts/presets.ts`); a set maps them to keys, including two-key sequences
  (`lib/shortcuts/engine.ts`), and drives both the key handler and the `?` list. Keys for what an
  action bar does run that bar's own code (`lib/shortcuts/handlers.ts`), so a key and its button
  behave the same, Undo included.
- **Tag menu with a filter field** ([keyboard-shortcuts.md](keyboard-shortcuts.md#actions), issue
  #156): the tag menus that `l` opens (reading pane, selection bar, phone selection bar) share
  `components/mail/TagFilterMenu.tsx`: a combobox that narrows the tags by substring (any case),
  moves an `aria-activedescendant` highlight with the arrow keys, picks with Enter and closes with
  Esc, giving the focus back to the element that had it. A name no tag has (any case) offers
  *Create tag "…"*, which uses the existing `POST /api/tags` (`useCreateTag`) and then applies the
  new tag to the same target. The field is not focused on phones or touch screens.
- **The selection after an action** ([keyboard-shortcuts.md](keyboard-shortcuts.md), issue
  #156): `useBulkActions` keeps the selection after read, unread, star, unstar, tag and untag (also
  as jobs over *all matching*, `KEEPS_SELECTION`); moves end it as before, and the phone's `SelectionAppBar` ends it after every action
  (`endsAlways`). `afterKeptAction` lets
  go of a row selected only for a key (`isCursorSelection`, or the `l`/`.` menus' implicit row).
  The keyboard hook drops selected keys whose rows left the same list on the next load. `g`
  jumps and the palette's folder commands go through `lib/showFolder.ts`: the plain list of that
  folder shown already (`isShowingFolder`: no search, tag, year, account or quick filter) calls
  `useUiStore.backToListTop`, which closes the open message and sets `listCursorToFirst` to
  `"withSelection"` so `useFirstRowCursor` moves the cursor despite the selection.
- **Click again for the next unread** ([mail.md](mail.md#reading-and-writing), issue #164): a
  second click on the Mail, Chat or Tasks icon (rail and bottom bar) opening the oldest unread
  message, the next unread chat or the next changed board is now a setting, off by default and
  for existing users too: `display.nav_next_unread` in `user_meta` (no migration), `nav_next_unread`
  in `GET`/`PUT /api/settings/display`. Off, the icons do what they do without unread. On, the
  click that switches into the view never opens one (the `useOpen…` hooks check the view), and a
  click on the same icon within 400 ms of the one before is ignored whole
  (`hooks/useNavDoubleClick.ts`), so a double-click is one click in both modes.
- **Who reacted, in full** ([chat.md](chat.md#what-you-can-do), board card #252): a long press
  (touch, 500 ms, `hooks/useLongPress.ts`) or a right-click on a reaction chip opens
  `ReactionsDialog` (`components/chat/MessageReactions.tsx`; the shared Dialog, a bottom sheet on
  phones), as does *Reactions* in the message's ⋮ menu and phone sheet (`MessageHandlers.reactions`,
  only with reactions). It has an *All* tab and one per emoji; `reactorList` (`lib/chatActions.ts`)
  lists each person once, the user first as *You*, and counts those the server did not name. The
  chip's `contextmenu` is prevented and stopped (no browser menu, no message sheet), the click that
  ends a long press does not toggle, and the chip is `select-none` with no touch callout; a chip the
  user may not toggle is `aria-disabled` instead of `disabled`, so it still opens the sheet. Avatars
  come from the loaded timeline (`ReactorAvatars`, `sender_avatar` by user ID). No server change:
  the timeline already names up to 30 people per reaction (`MAX_REACTORS` in
  `matrix/chat/render.rs`), with `count` for all.
- **Members panel and invites** ([chat.md](chat.md#what-you-can-do), board card #285):
  `GET /api/chat/rooms/{id}/roster` (joined page by page, all invited with the first page, bridge
  bots left out, counts, `invite.mode`), `POST /api/chat/rooms/{id}/invites` and `DELETE
  /api/chat/rooms/{id}/invites/{user}` (`rave_chat::routes::members`, the server's
  `routes::chat_members`). Whether a room takes invites is `RoomKind` + power levels
  (`user_can_invite`, `user_can_kick_user` for a revoke): a Matrix room yes (not a bridge's
  ghost; on the internal homeserver only its own server), a portal of this server's bridge only
  with `member_actions.invite` (revoke: `revoke_invite`) at level 1 or 2 in its trusted
  `com.beeper.room_features` and only for that bridge's ghosts, and never a room with bridge
  state Rave does not trust (an external account's portals) or a board or management room. The
  bridges' handlers (`HandleMatrixMembership`) turn the ghost's invite into an add on the network
  and the kick of an invited ghost into a revoke only where they say so. The room summary has
  `members: {joined, invited}` (joined without the bridge bots), so a membership change sends a
  `ChatRoomUpdate` and the open panel loads again (`useRosterFollowsRoom`). `POST
  /api/chat/people` takes `contacts: true` for the people linked to a contact
  (`ContactNames::links`). Frontend: `ChatMembersPanel` (with `InviteDialog`) in the profile
  panel's place, `hooks/useChatRoster.ts`.
- **Reply from a row's menu** ([mail.md](mail.md#reading-and-writing), issue #171): the row
  menu (`MessageRowMenu`, `lib/rowMenu.ts`) starts with *Reply*, *Reply all* and *Forward*
  (not on drafts). They load the row's message through the message cache (`ensureMessage`) and
  its saved reply draft (`ensureReplyDraft`), then run the same code as the reading pane's
  buttons, which moved into `hooks/useReplyActions.ts`. No server change.
- **Notification buttons** ([mail.md](mail.md#reading-and-writing),
  [android.md](android.md#buttons-on-notifications), issue #170): Settings → Mobile, saved as
  `display.notification_actions` in `user_meta` (no migration), `notification_actions` in
  `GET`/`PUT /api/settings/display`: a comma list of `reply`, `read`, `archive`, `delete`, each
  once, at most three, in order ("" for none; default `reply,read,archive`). Mail pushes that name
  their mails (new mail, a snoozed mail back, a follow-up) carry it as `mail_actions`, to the app
  too; the web payload's labels gained `delete`. The service worker shows the first two it can
  (no `reply`), the app all of them (`NotificationActions.mailButtons`); about several mails both
  keep only `read`. Without `mail_actions` (an older server) both keep their 0.26 buttons. Delete
  is `POST /api/push/actions/mail` with `trash`, as the app already sent it.
- **Hint to tap the circle** ([mail.md](mail.md#reading-and-writing), issue #166):
  `components/mail/SelectHint.tsx`, a line above the rows of the phone list (sender circles on,
  rows loaded, nothing selected). Seen is `display.hint_select_seen` in `user_meta` (no
  migration), `hint_select_seen` in `GET`/`PUT /api/settings/display`; `useUiStore.selectHintSeen`
  mirrors it (null until loaded, so nothing flashes) and `useSelectHintSync` in PreferencesLoader
  saves it when × or the first phone selection (list or search results) sets it.
- **Your own keys** ([keyboard-shortcuts.md](keyboard-shortcuts.md#your-own-keys), issue #39):
  single keys changed on top of a set, per set, in `user_meta` (`display.shortcuts.<set>`, JSON
  action → keys; no migration). `PUT /api/settings/display` takes `shortcut_overrides`
  (`preset`, `actions` with keys or null for the set's own, `reset`) and changes only the actions
  given, so two devices merge; `GET` gives `keyboard_shortcut_overrides`. The server checks shape
  and size only; the app keeps actions it knows (`parseShortcutOverrides`). Recording, reserved
  keys and conflicts (same key, or a single key that starts another action's sequence) are in
  `lib/shortcuts/customize.ts`; everything that handles or shows a key reads
  `useShortcutBindings`/`currentShortcutBindings`.
- **Keyboard shortcuts page and keys for palette commands**
  ([keyboard-shortcuts.md](keyboard-shortcuts.md#your-own-keys), issue #168): Settings →
  Keyboard shortcuts (tab `shortcuts`, `ShortcutsSettings`) holds the set (radio cards by
  familiarity), the `?` list and the key editor with a search over names and keys; Reading keeps a
  link row. The palette's commands no set has an action for are actions too (`PALETTE_ACTIONS`,
  ids as the palette's, e.g. `newTask`, `goToTrash`), stored with the set's own keys in
  `display.shortcuts.<set>` (no migration, no server change: the server takes any ASCII action
  name). `lib/shortcuts/paletteActions.ts` maps every palette command to its action
  (`COMMAND_ACTIONS`, a `Record` over the palette's labels, so a new command cannot be left out);
  the palette shows that action's key. The keydown handler runs a palette action through the
  palette's own `run` (`runPaletteAction`; the palette is mounted closed while any of them has a
  key, a key pressed while its code loads runs once it has, within 5 s); palette actions are never
  allowed while typing. Conflicts, export and import cover them like the set's actions.
- **Unread count on the app icon on Linux**: Chrome ignores web app badges there;
  [`contrib/linux-badge`](../contrib/linux-badge) shows it on the icon in Dash to Panel, Dash to
  Dock, Plank or KDE. It asks Rave with an app token (`--rave`), or counts over IMAP (IDLE) itself.
- **Webhooks** ([webhooks.md](webhooks.md), Settings → Webhooks): per user, at most 5, in the
  user database (`webhooks`, `webhook_events`, `webhook_attempts`, V115). Events
  `message.received` (new inbox mail seen by the IDLE watcher, after the same Sieve and dedupe
  filtering as push; more than 100 at once give one `burst` log row), `chat.message.received`
  (a matrix event handler; filter `notify`, `direct_or_mention` or `all`, accounts `main` and
  `external`) and `webhook.test`. Metadata only. The URL and secret are sealed with `webhook.key`
  (SecretBox, AAD bound to user and hook); the list shows `scheme://host[:port]` only. Each POST
  carries `X-Rave-Signature: sha256=HMAC(secret, "<ts>.<body>")`, `X-Rave-Timestamp`,
  `X-Rave-Delivery` (stable across retries) and, for 24 h after a new secret,
  `X-Rave-Signature-Previous`. A durable queue per hook (one in flight, in order, 8 server-wide)
  retries 408/425/429/5xx and network errors after 30 s … 12 h (±20 %, `Retry-After` up to 1 h);
  410 turns the hook off, other 4xx and 3xx give up after 3 attempts; 10 failures with no success
  in 24 h turn it off with a Web Push notice. Targets go through the calendar fetcher's SSRF policy
  (resolved and pinned per connection, no redirects, `WEBHOOK_ALLOWED_PRIVATE_HOSTS`). Creating,
  a new URL, wider events or options, turning on and a new secret need a recent re-authentication;
  changes are audited with the MCP activity (`webhook_changed`). A password change pauses the
  user's hooks, `shutdown_user` too; a hook can be tied to an agent token and is turned off when it
  is revoked. `WEBHOOKS_ENABLED=false` and `DEMO_MODE` turn it off.
- **Sharing** (Settings → Sharing): one vocabulary over each kind's stored roles
  (`crate::sharing::Level`, `lib/sharing.ts`: calendar `freebusy`/`read`/`write` → busy/view/edit,
  board `viewer`/`member`/`manager`/`owner` → view/edit/manage/owner, Files `read` → view,
  shared mailbox `read`/`send` → view/edit; nothing stored changes, no migration). One share
  dialog (`components/sharing/ShareDialog.tsx`: `MemberList`, `AddPerson`, `PersonPicker`) for
  calendars, Files, boards and the admin's shared-mailbox members. `GET /api/sharing/people?q=`
  suggests people by login prefix only from the user's own `calendar_shares` (both directions),
  `file_shares` (both directions), never co-members of a shared mailbox (only administrators
  see those) nor the `users` table, so it cannot enumerate the server; `GET /api/sharing` is
  the overview (`with_me`, `by_me`, `links`, built from the existing tables, board lists and Files share views in
  `crate::files::share_views`). Both refuse agent sessions (`SHARING_NOT_FOR_AGENTS`) and are
  hidden in `DEMO_MODE`. `DELETE /api/calendar/calendars/{id}/members` removes every member at
  once, one log entry each. `#/calendar?calendar=share:<id>|rave:<id>` opens the calendar with
  that calendar marked in the quick list.
- **Apps & access** (Settings → Apps & access): every row of `app_tokens` (agent tokens, OAuth
  connections, CalDAV and WebDAV app passwords, badge tokens) in one list with its `kind`, made
  from one *Give access* chooser. Any of them may have an absolute end date (`expires_at`, V023,
  server database): `POST /api/tokens…` take `expires_at` (Unix seconds or null; past or more
  than ten years ahead is `TOKEN_EXPIRY`), `PATCH /api/tokens/{id}` changes `name`, `scopes`
  (agent tokens) and `expires_at`, in one compare-and-set, needing a recent sign-in when it adds
  a scope or moves the date later (`expiry_changed` in the MCP activity for agent tokens).
  `verify_token` refuses a token past its date before idle expiry (MCP answers with the date).
  An OAuth connection takes its end date from the consent (`oauth_codes.grant_expires_at`), and
  its access and refresh tokens are capped at it; a later date carries over to its unused refresh
  token (at most 90 days after that was issued), so the app can renew even after the old date
  passed, and one that has ended with no refresh token left to revive is `CONNECTION_ENDED`
  (revoke it and connect again). An hourly sweep sends a Web Push three days
  before the date (`expiry_warned_at`, reset when the date changes) and deletes tokens 30 days
  after it. Every new token, app password or connection is announced with a Web Push and an
  Activity entry (source `access`, kind `new_access`).
- **App tokens and the badge API** (now in Settings → Apps & access): tokens for the user's own
  programs, `rave_<id>_<secret>` with 32 random bytes of secret, scope `unread:read` only, at most
  10 per user. They live in the server database (`app_tokens`, V010) with the SHA-256 of the secret,
  never the secret; the token is shown once on creation (`Cache-Control: no-store`).
  `GET`/`POST /api/tokens`, `DELETE /api/tokens/{id}` (session). With
  `Authorization: Bearer <token>`: `GET /api/badge` → `{"unread": N}`, and `GET /api/badge/stream`,
  Server-Sent Events (`event: unread`, `data: {"unread": N}`) on connect and whenever the count
  changes, a keep-alive comment every 30 s, ending when the token is revoked or the user is shut
  down. N is counted like the tab title (`lib/unreadBadge.ts` and `unread_badge.rs` share test
  cases). `last_used_at` is noted at most every 5 minutes; more than 20 failed bearer attempts in
  10 minutes from one address are answered 429. Tokens are revoked by their owner and by
  `shutdown_user` (an administrator disabling the user, resetting their password, deleting their
  data); not by the user's own password change, since a token reads only the count and is managed
  on the same page. A badge client counts as a client for the background watch: it keeps the stored
  login and has the mailbox watched while it asked in the last 10 minutes, so the count stays fresh
  without a window; with no stored login (signed out everywhere) the last cached count is served.
- **Installable app**: web app manifest, icons and a service worker, so Chrome and Android install
  Rav as an app with its own window. The unread count is shown in the tab title, on the favicon and,
  where the platform supports it, on the app icon; the window title names the open folder and the
  owner (the default identity's name).
- **Share to Rave on Android** (Web Share Target): the installed app is in the share sheet. A link
  or text starts a new message (the title as subject, the text and link as body); files (pictures,
  video, audio, PDF, Office/OpenDocument, text, archives, `.eml`; at most 10, 25 MB each, 50 MB in
  all) become its attachments. The service worker receives the share (`/share-target`) and keeps
  the files in Cache Storage on the phone, so nothing reaches the server before the person is
  signed in; the share waits through a login and the files are deleted once attached, or after 30
  minutes if never picked up. Without the service worker the server answers `/share-target` itself:
  a link or text still arrives, files are asked for again.
- **Phone layout**: rows with letter avatars and three lines (sender, subject, preview), in either
  density (`messageRowHeight` and the compact row are desktop only); pull down to
  check the folder on the server; the folder tree as a drawer over the list; search behind a button
  in the top bar; a one-line reading header; 44 px touch targets; a tapped message is marked read at
  once. The bottom tab bar only appears when it has more than one tab. The reading header has a
  trash button (with *Undo*); the floating button writes mail in the mail view, creates an event in
  the calendar and is hidden in contacts and settings. The logo goes to the inbox.
- **Mail list rows** (`MessageListItem`, `ConversationSubRow`): compact rows read
  `Subject [tags] — snippet` after the sender, the sender column takes a share of the row
  (`clamp(6rem,22%,12rem)`); in compact and comfortable rows the snippet hides below a 24rem
  subject area (container query), so on a narrow list the subject gets the whole line.
  Unread rows have sender, subject and date in bold in the full text colour; read rows sit on
  `bg-muted` with softer text, in compact and comfortable rows alike. The date column uses
  `formatCompactListDate` (time today, day and month this year, the short date before; it follows
  the date format setting; the full date and time are its tooltip), right-aligned with tabular figures, so it no longer jumps between
  "11:52 PM" and "Dec 16 3:25 AM"; reminder and snooze notes keep their own text. Comfortable rows
  put the star and the unread dot in the left column with the checkbox. Tags sit inline everywhere
  (on phones after the preview, truncated), so `messageRowHeight` no longer takes the tags and a
  tagged row is no taller.
- **Swipe actions** (phones): swipe a message row right or left to act on it. The row follows the
  finger over a coloured strip with the action; past about 40% of the width letting go performs it
  (with a short vibration where the phone supports it), less springs back. Settings → Mobile →
  *Swipe actions* picks each side: nothing, archive, delete, mark as read/unread, star/unstar, move
  to spam or snooze (opens the snooze picker as a sheet). Defaults: right marks read/unread, left
  archives (deletes when the account has no archive folder). Archive, delete and spam take the
  whole conversation of the row in that folder, slide the row out and offer *Undo*. Vertical
  scrolling is not affected (the first 10 px decide the direction), touches at the screen edge are
  left to the back gesture, and with reduced motion the row does not slide. Saved with the account.
  The same works in an open message: *Swipe right (open message)* and *Swipe left (open message)*
  choose between back to the list, previous message, next message and nothing (defaults: right =
  back to the list, left = next message). Previous and next follow the order of the list the message
  was opened from (the folder, with or without conversations, a tag, or the search results), like
  `k`/`j`. The message follows the finger a little with the action named at the side, then slides
  out while the other one comes in; at the end of the list it says so and springs back. Swipes on
  the mail body are caught in its sandboxed frame too; a wide mail that scrolls sideways keeps
  scrolling until it reaches its edge, and two-finger zoom is left alone.
  List swipes and press and hold follow the input, not the width
  ([#174](https://github.com/henrikekblad/rave/issues/174)): every layout's rows are wrapped in
  `SwipeableRow` (`useRowSwipe` is always on), whose gesture listens to touch events only, so a
  mouse or pen never swipes; `useRowMenuTrigger` already skipped mouse presses. A pointerdown in
  the capture phase (`armRowForPointer`, `lib/touchInput.ts`) turns a wide row's `draggable` off
  for a finger and on for a mouse or pen, and sets `data-touch` (`select-none`, no touch callout)
  only for a finger, so a press and hold opens the menu rather than the browser's touch drag or a
  text selection; `dragstart` on a row marked `data-touch` is also refused for browsers that read
  `draggable` early. A Menu swipe on a wide row opens `MessageRowMenu` as a popover at the row
  (`rowMenuPoint`); phones keep the sheet. The open message's swipes (`ReaderSwipe`) stay on
  phones.
- **Snooze** (*Snooze* in the reading pane, the phone's *More* menu and the selection bar, or `B`):
  *Later today*, *Tomorrow*, *This weekend*, *Next week* or a chosen date and time. The
  conversation moves to a *Snoozed* folder on the server (created on first use, listed after Inbox
  and Drafts, each row showing *until Mon 08:00*); at that time the server moves it back to the
  folder it came from, unread, and sends a push notification, also with no Rave window open and
  after a restart. *Unsnooze* brings it back at once; moving a message out of *Snoozed* by hand
  cancels its snooze. Mail back from snooze does not run filter rules or the vacation responder.
- **Faster triage**: *Trash* and *Archive* move the message at once and *Undo* moves it back; read
  state and flags change in the list immediately. On the desktop, opening a folder shows its newest
  message, marked read after the same short dwell as one you pick.
- **Windows instead of dialogs** on the desktop: compose and the event view/form are movable,
  resizable windows that leave the rest of Rav usable (read another message while writing). Place
  and size are remembered; double-clicking the title bar maximizes. Recipient suggestions can reach
  past the bottom of the compose window.
- **Date format** (Settings → Appearance): the browser's format or ISO (`2026-12-03 14:00`), an account
  setting that all devices follow; every date and time in Rav uses it, including the event form.
  Number formatting follows the selected language and the browser’s region for that language.
- **Reading layout** (Settings → Reading), account settings that all devices follow:
  the reading pane right of the list, below it (a draggable divider, its height remembered per
  device) or off (an opened message takes the list's place, with a back arrow and Escape); the list
  pane button turns it off and back on. *Conversation view* can be turned off to list every message
  on its own row (`threads=false` on the list endpoint). *Mark as read* when opened, after 2/5/10
  seconds, or never; moving on before then leaves the message unread. *When opened* is at once for
  a message picked (click, Enter, search hit, link) and 1.5 s for one stepped to with `j`/`k` or the
  arrows (or the next one after a delete or archive) on computers. Phones keep their own
  layout.
- **Translations** (use-intl, ICU MessageFormat): one messages file per language
  (`frontend/src/messages/en.json` and `sv.json`), with typed keys and a test that every language has
  exactly English's keys, valid messages and the same placeholders. Swedish so far covers the app
  shell, the message list, the reader, the folder tree, Settings, compose, search (search operators stay English:
  they are syntax), contacts and the login page.
  Server errors carry a stable `code` (`backend/src/error.rs`, `error::codes`) and optionally a
  `detail` beside the English `message`; the frontend shows known codes from `errors.server` and
  the server's message for others. Login failures now answer `INVALID_CREDENTIALS` and
  `CREDENTIALS_REQUIRED`, and connection failures `SERVER_UNREACHABLE`, `SERVER_TIMEOUT`,
  `SERVER_CONNECTION_REFUSED`, `SERVER_TLS_FAILED` or `SERVER_BAD_RESPONSE`, where they answered
  `UNAUTHORIZED`, `BAD_REQUEST` and `SERVER_UNREACHABLE` before. The language is a setting of the
  account (`display_preferences.language`: `auto`, `en`, `sv`; V062 moves the old `en` default to
  `auto`), remembered on the device so a reload starts in it; *Automatic* follows the browser. Only the
  shown language's messages are loaded. Dates and numbers follow the language and the date format
  setting. How to translate more, or add a language: [translating.md](translating.md).
- **Settings layout**: a sidebar with grouped tabs and a search field (on phones a list of tabs, each
  opening as a page with a back arrow; `#/settings` is that list, `#/settings/<tab>` a tab):
  - *General*: **Appearance** (theme, colours, density, animations, date format), **Reading**
    (reading pane, conversation view, mark as read), **Composing** (compose format, inserted images,
    undo send), **Mobile** (swipe actions in the list and in an open message, bottom navigation tabs
    and the compose button), **Search** (search indexing), **Notifications**.
  - *Mail*: **Identities** (sender identities and their signatures), **Templates**, **Filters**,
    **Vacation**.
  - *Calendar*: **Calendars**.
  - *Account*: **Account** (accounts, sign-out, keyboard shortcuts), **Security** (password,
    authenticator app, passkeys, sessions, push devices and app tokens), **PGP keys** (when enabled), **Status**.

  The old *Display* tab was split over the General tabs; `#/settings/display` opens Appearance.
  *Reset to defaults* resets the settings of the open tab. The search matches labels, descriptions
  and other words for a setting (`lib/settingsRegistry.ts` lists them with the row each one scrolls
  to); `/` or Ctrl+K focuses it while Settings are open.
- **Sessions and devices** (Settings → Security): every session of the mailbox with its browser,
  address, sign-in time and last activity, the current one marked. Another session, or all others,
  can be signed out: it is removed from the session store and its persisted file, so its cookie stops
  working at once and cannot be restored after a restart; an open WebSocket of it closes within 30 s.
  The per-user `sessions` table (V061) describes sessions under an opaque id (a hash of the token;
  tokens never leave the server), so sessions persisted on disk whose browser has not come back since
  a restart are listed and can be signed out too. Push subscriptions are listed (by push service) and
  can be removed. `GET /api/auth/sessions`, `DELETE /api/auth/sessions/{id}`,
  `POST /api/auth/sessions/sign-out-others`, `GET`/`DELETE /api/push/devices`.
- **Status** (Settings → Security & status): the IDLE connection's state (or its last error), the last
  successful sync, the background watch, push devices and when a push was last sent (since the server
  started); mailbox usage, the size of the user's database and search index on the server; *Rebuild
  search index* (clears the user's index and indexes the cached headers and bodies again,
  `POST /api/search/rebuild`); *Clear local cache* (the IndexedDB query cache and the service worker's
  caches, then a reload; push keeps working); the server and web app versions and a link to the
  GitHub releases. `GET /api/status`.
- **The view is in the URL**: a reload keeps the open folder, message, search or settings tab, and the
  browser's Back/Forward move between views.
- **Templates** (canned replies): the Templates button in the compose toolbar lists them and inserts
  the picked one at the cursor, filling the subject if it is still empty; *Save as template…* keeps
  the current text (without the signature) and subject under a name. Settings → Templates lists,
  renames, edits (same editor) and deletes them. `{name}`/`{first_name}` are replaced with the first
  To recipient's display name when there is one. Stored per user on the server (`/api/templates`).
- **Saved searches**: the bookmark in the search field saves the search; saved searches are listed
  under the folders (click runs it, double-click renames, × removes) and kept on the server.
- **Search by tag and negated operators**: `tag:name` (`tag:"to do"`, by name or keyword) and
  `-tag:name`; `-from:`, `-to:`, `-subject:`, `-in:`, `-has:attachment`, `-has:invite`,
  `-is:read`/`unread`/`starred` exclude (`-after:`/`-before:` swap). They filter Rave's cache in the
  query and the full-text index and server hits afterwards, so every stage agrees.
- **Emoji button** in the editor: search in English or Swedish, recently used ones, a tab per group;
  the emoji data loads only when the picker is opened.
- **Recipient suggestions by recency**: people you last wrote to first (then those you last heard
  from), or A–Z; the choice is remembered per device.
- **Recent searches**: the last ten searches (run with Enter or used to open a result) are kept on
  the server, so every device lists them under the search field. Arrow keys and Enter pick one; ×
  or Delete forgets one, and *Clear recent searches* forgets them all. Search results show a star
  that can be toggled, like the message list.
- **Saved images keep their names**: "Save image as" on an embedded (`cid:`) image offers the
  attachment's filename, and on a remote image the name from its original URL, instead of
  "download". Embedded images are served from the cached body for display; replies and forwards
  still carry them inline.
- **Images in messages**: large images (from the image button, paste or drag and drop) ask for a
  size (Small / Medium / Large / Original, with the real file sizes) and are shrunk in the browser,
  which also drops location and camera data; the choice can be remembered. A selected image gets
  25 / 50 / 100 % width buttons. Pasted images are sent as inline attachments, not data URIs.
- **Conversations as a tree**: the thread shows replies under what they answer, including your own
  replies from Sent (marked *You*); it stays open while you move between its messages.
- **Unsubscribe**: mail with a `List-Unsubscribe` header gets an *Unsubscribe* button next to the
  sender (desktop and phone). After a confirmation the server sends the RFC 8058 one-click POST
  (re-read from the stored message, LAN and loopback targets refused, no redirects followed), or else
  the unsubscribe mail to the list's `mailto:` address from the default identity; a list with only a
  web page opens it in a new tab. Not shown in Junk or Trash.
- **Settings → Sign-in** (once *Account*) holds the signed-in mailboxes, signing in to another and
  *Sign out* (the keyboard shortcuts are under Reading);
  the account switcher only appears with more than one account, and the side rail is reduced to the
  views, theme and Settings.
- **Send later**: the arrow next to *Send* offers Tomorrow 08:00, Monday 08:00, In 1 hour or a
  chosen date and time (the browser's local time). The message is saved as a draft and waits in the
  Outbox, which shows its send time and offers *Send now*, *Cancel* (back to Drafts, to edit there)
  and *Discard*. The server sends it on time with no Rave window open and after a restart (the
  background watch keeps the login while scheduled mail waits; with `BACKGROUND_WATCH=false`, or
  after signing out, it goes at the next sign-in). The Sent copy is made at the actual send time.
- **Attachment reminder**: *Send* and *Send later* ask "You mentioned an attachment but none is
  added. Send anyway?" when the text you wrote (not the quote or the signature) mentions one, in
  English, Swedish or German (attach, enclosed, bifogad, bilaga, Anhang, angehängt, …).
- **Expandable conversation rows** (conversation view, not in tag lists): a row's count badge
  lists the conversation's messages under it (`ConversationSubRow`), newest first like the list,
  across folders with a folder chip; a click opens one as the thread view does (switching folder).
  The open message's conversation expands by itself when its row stands for the message (no row
  of its own); rules in `stores/useConversationRowsStore.ts`. The list publishes its lines there
  for `j`/`k`, which step through an expanded conversation's messages in the folder. Threads
  come from `GET /api/messages/{folder}/{uid}/thread` (cache only: no IMAP, no `\Seen`, no
  body-cache "opened" time), so expanding marks nothing read. Sub-rows are not bulk-selectable,
  draggable or swipeable.
- **Selected conversation rows act on the whole conversation**: `useBulkActions` resolves the
  selected rows with `POST /api/messages/{folder}/conversations` (`uids`, the list's `list` query
  string) before delete, archive, move, junk, read/unread and snooze. The server
  groups as the list does (`db::messages::conversation_uids_in`, `thread_id` within the folder and
  the list's filters) and returns the rows' UIDs gone from the cache as `missing`, which the web
  app counts as skipped and answers by loading the list again. Star, tags and mute keep the row's
  message. `POST /api/messages/move/bulk` also reports as `failed_uids` the UIDs the cache still
  had but the server's `COPYUID` left out (gone on the server), dropping their rows.
  The mbox export of selected conversation rows sends them as `{"kind":"threads","messages":[…]}`:
  the server takes each row's conversation across folders (`thread_members`, as the reading
  pane's `thread` export), each message once, so a conversation's replies in Sent come along.
- **mbox export links in the Android app**: the download link (`GET /api/export/mbox/{token}`)
  can be followed up to three times within its minute: the app's WebView requests it, drops the
  response on seeing a download, and the app fetches the link again to save it in Downloads.
- **Conversations in search results**: when the open message is not a hit (a jump in the thread
  view), `SearchResults` lists its conversation under the hit last open (`cameFrom`; else the
  conversation's newest hit, by thread membership: the open message's `thread` matched against
  the hits' folder and uid), with `ConversationSubRow` lines; the non-hits are subdued (muted,
  titled "not a search hit"). The thread is the reading pane's `useMessage` (no extra request,
  nothing marked read); the last one is kept while the next message of it loads. Opening a hit
  folds it away, as in the folder list. `setActiveFolder` leaves the search alone, so the
  results and `?q=` stay. The lines are published as `searchOrder` in
  `useConversationRowsStore` for `j`/`k`. No hand expansion: search hits have no `thread_count`.

- **Files' saved views can be renamed and updated** ([files.md](files.md#working-with-files)):
  `SavedViewsList` has a ⋯ menu per view (also the context menu and Shift+F10) with *Rename*
  (the Files `NameDialog`), *Update to the current search* and *Delete*, through the existing
  `PUT`/`DELETE /api/search/saved/{id}?kind=files`; the × is folded into the menu.

*Calendars*

- **Booking pages and share links** ([calendar.md](calendar.md#booking-pages-and-share-links),
  board #263, `crate::booking`): `booking_pages`, `bookings` and `calendar_links` in the owner's
  database (V168, cascading with `calendars`), `booking_links` (public slug or token → owner) and
  `booking_index` (signed-in booker → owner, for My bookings) in the server database (V028). A
  booking is checked (busy times from `calendar::freebusy` and the remote calendars' events, places
  held, per-booker limits, page limits) and written in one `BEGIN IMMEDIATE` transaction of the
  owner's database with its event (`source = 'booking'`), so concurrent bookers of the last place
  get one booking. Anonymous bookings are `unverified` with a hold until the mailed confirmation
  link (`#v=<id>.<token>` in the fragment; only SHA-256 hashes of the tokens are stored); mails go
  through the owner's outbox from the calendar's organizer identity, the booking itself as an iTIP
  REQUEST (`scheduling::current_request`), cancellations and moves as `scheduling::plan`'s CANCEL
  and updated REQUEST, held for the next sign-in without a session or kept login. Public routes
  `/api/public/booking/{slug}` and `/api/public/calendar/{token}` (no session, `public_layer`,
  per-address governor, per-page in-memory windows, CSRF header on POSTs), pages `/b/{slug}` and
  `/c/{token}` (`book.html`, `cal.html`); `CALENDAR_PUBLIC_PAGES`; never in `DEMO_MODE`.
  `booking::limits` keeps per-(page, client) and per-page minute windows (the client is
  `client_ip::rate_limit_key`, or the signed-in user's hash; the mailed-link routes have no
  page-wide window) and per-client holds (unconfirmed bookings per page, confirmation mails per
  hour), in memory; the owner's database counts unconfirmed bookings per page, per mailbox
  (`booking::address_key`) and per domain, and the hourly count leaves out `unverified` and
  `expired` rows. A late confirmation re-runs the slot check. Accounts on a custom mail server
  (`files::sharing::on_custom_server`) are `Booker::signed_in` = `None`. Statuses are re-checked
  inside the approve, decline, cancel and move transactions; a booker's move on an approval page
  goes back to `pending` (event tentative, attendees cleared, CANCEL with the request's words).
  Events whose local times are ambiguous or out of order at a DST change are stored in UTC.
- **Meeting polls** ([calendar.md](calendar.md#meeting-polls), board #328, `crate::polls`):
  `polls`, `poll_options`, `poll_participants`, `poll_votes` and `poll_comments` in the organiser's
  database (V183), `poll_links` (slug → organiser, `due_at` for the sweep) in the server database
  (V031). Participants are reached by `<id>.<token>` (a mailed personal link `#k=` or the edit
  token a link voter's browser keeps; only SHA-256 hashes stored, checked against that row only)
  or by the signed-in user's hash; an address typed with the link counts once its mailed
  confirmation (`#c=`) is opened. Picking makes the event (`source = 'poll'`) with every
  participant address as a guest and sends the iTIP REQUEST through `booking::mail::send_itip`;
  reopening sends the CANCEL and keeps the votes; `polls::auto_choice` picks the earliest option
  every required participant said Yes to once all answered (at the deadline, everyone who
  answered when nobody is required). Signed-in voters' busy options come from their own database
  (`booking::busy::for_host`, ids only); their tentative holds are events `poll-hold:<slug>:<option>`
  in their default calendar. Public routes `/api/public/poll/{slug}` (booking's pattern:
  `public_layer`, governor, `booking::limits` per client and poll, CSRF header on POSTs), the
  signed-in voter's `/api/my-polls/{slug}`, the organiser's `/api/calendar/polls`; page `/p/{slug}`
  (`poll.html`). `polls::sweep` (every five minutes over `poll_links.due_at`) sends the reminders a
  day before the deadline, closes at the deadline and deletes polls 90 days after their last time.
- **Meeting invitations**: an invitation (`text/calendar`, iMIP) shows as a card above the message with
  *Accept / Maybe / Decline*; the answer goes to the organizer as a `METHOD:REPLY` from the invited
  identity, so Google Calendar, Outlook and Apple Calendar record it.
  Google Calendar's own Yes/No/Maybe buttons inside such a mail (which only lead to Google) are hidden.
- **Google calendars** (`GOOGLE_*`): connect one or more Google accounts under Settings → Accounts → Connected accounts and
  pick which calendars to show. Events are synced incrementally (sync tokens, recurring events
  expanded) and shown next to Rav's own; a meeting seen through two accounts is shown once. New
  events can be created in any writable Google calendar, and Google events edited or deleted (guests
  get Google's invitations). The event detail shows how to join (Meet, phone numbers with PIN), the
  guests and their answers, attachments, links to Google Calendar and to the invitation mail, and
  *Yes / Maybe / No* for your own answer. Refresh tokens are stored encrypted. Rav only calls
  Google, so it needs no public address.
- **Reminders as push notifications**: Google events' popup reminders (or the calendar's default)
  arrive as notifications with a calendar icon, also while Rav is open; declined meetings and all-day
  events are skipped. Google calendars are kept in sync every ten minutes for this.
- **Calendar view**: the week can start on Monday, ISO week numbers can be shown, and event colours
  are tinted for readable titles. The chosen view (month/week/day) is remembered per device;
  double-clicking an event opens it for editing; on phones the month fits the screen (two events per
  day plus "+N more").
- **Swiping the calendar** (phones and tablets): the previous and next month, three days or day are
  rendered beside the current one and follow the finger, events included, so you see where you are
  going. Letting go past 28% of the width or after a quick flick pages; otherwise it springs back.
  Same rules as the mail swipes: the first 10 px decide between paging and scrolling the time grid,
  touches at the screen edges, two fingers and a zoomed page are left alone, and the phone buzzes
  when the threshold is crossed. The arrows and Today slide the same track; animations off or
  reduced motion switch without sliding. The neighbours' events are fetched once (not polled), and
  the time grids beside each other scroll together, so 08:00 stays 08:00 after paging. Desktops
  with a mouse keep the old slide.
- **CardDAV server** ([contacts.md](contacts.md#contacts-on-your-phone-carddav)): module
  `carddav_server` beside `caldav_server`, behind the same `/dav` dispatch and the same
  per-token rate limits. App passwords take a third DAV scope, `contacts:dav` (alone or with
  `calendar:dav` and `files:webdav`; refused when `CARDDAV_SERVER_ENABLED=false` or in the demo;
  capability `contacts_dav`). The principal (`/dav/principals/<login>/`, shared with CalDAV)
  carries `addressbook-home-set` `/dav/addressbooks/<login>/`; `/.well-known/carddav` redirects to
  `/dav/`. Collections: `contacts` (Rave's own contacts, `book_id` NULL, rendered as vCard 3.0 by
  `contacts::vcard`, plus `contact_groups` as Apple group cards with
  `X-ADDRESSBOOKSERVER-MEMBER`) and `book-<id>` per enabled CardDAV or Google book, served from
  `card_objects.raw`, writable when the book can be written and its service answers. PROPFIND,
  PROPPATCH (dead properties accepted, not kept), REPORT `addressbook-multiget`,
  `addressbook-query` (prop-filter/text-match, no param-filter) and `sync-collection`, GET/PUT/
  DELETE with `If-Match`/`If-None-Match`; MKCOL and collection DELETE refused. Writes go through
  `contacts::write::save_contact` (`Replacing::Never`) and `delete_contact`, so the same
  conflict rules (409 duplicate address, 412 remote change) and the write-back to the book's server
  apply; lines of a book card Rave does not model are carried with `Books::apply_carry`. For
  Rave's own contacts the card a client wrote is kept in `own_cards` (V164: contact id → the card
  without an inline photo, a `PHOTO` by URL kept, and its `UID` when not the id; cascades with
  the contact) and served as `vcard::edit_without_rev(kept, fields)`: only a property whose value
  Rave has differently is written anew (without `REV`), so a round trip keeps the phone's lines
  (structured `N`, `ORG` units, `X-ABShowAs`, `LABEL`, unmodelled ones) and an edit in Rave wins
  for what Rave models; a contact no phone wrote is rendered from its fields. Group cards name
  members by that `UID`. A book contact's `local_extra` (entries merges keep in Rave only) is
  added to its served card (`store::book_card`), so a PUT sends them back and `save_contact`
  keeps those still there (`LocalExtra::kept_in`) and drops those the phone took out, never
  writing them to the book's server; serving the card raw made every phone edit drop them. ETags are
  hashes of the served card. Sync tokens (`<coll>/<epoch>-<seq>`) are numbers in a change log
  per collection (V164 `carddav_sync`, `carddav_changes`: one row per card with its last ETag or
  a removal, and its change number), brought up to the served state whenever a client asks for
  it (a write only when something differs), so a token outlives a restart; removals are pruned
  after 90 days or beyond 1,000 per book, and a token before the newest one pruned (or of
  another epoch, or ahead of the log) gets `valid-sync-token`, which makes clients resync in
  full.

*Speed*

- The thread list reads one page, not the whole folder (30-110 ms → under 1 ms per page on a
  127k-message cache); reading a message no longer reloads the list, folders and message.
- Search shows Rave's own hits at once and adds the mail server's afterwards; old searches are
  cancelled while typing; the search index stays open.
- Responses are compressed (gzip/Brotli); calendar, contacts, settings and the composer load on
  first use; the next message is fetched ahead; image-proxy URLs stay the same all day so the
  browser caches the images.
- **Instant start**: folders, the open list and recently read mail are kept in IndexedDB per
  account and shown at once on the next start (then refreshed); the app no longer waits for the
  account check before asking for folders; the service worker keeps the app shell (build files
  from its cache, pages network-first), so the installed app opens without the network. Messages
  are fetched when the pointer rests on a row. The saved mail is removed on sign-out.
- SQLite tuned (WAL with synchronous=NORMAL, larger cache, mmap) and synced headers written in
  one transaction; a folder with cached mail opens from the cache and is checked in the
  background.
- For developers: debug builds and tests build SQLite and the picture and HEIC decoders optimised
  (`[profile.dev.package.…] opt-level = 2` in `backend/Cargo.toml`); the backend tests start each
  user database as a copy of one migrated once per process; the slowest tests (the route table,
  the external listener's routes, the MCP audit row cap) no longer build a router per request or
  record 50,000 rows one by one. CI runs actionlint when a workflow changes.
- For developers: `backend/` is a Cargo workspace (issue #241, [development.md](development.md#backend-layout)).
  The readers of untrusted files (`rave-decode`: OCR decoders, the `ocr-worker` process, the
  attachment text readers, picture edits), the Sieve rules (`rave-sieve`) and the document field
  readers (`rave-doc-fields`: dates, payment details) are crates of their own under
  `backend/crates/`, re-exported at their old `crate::` paths; the binary is still
  `rav-email-server`. Their tests run alone in seconds (`cargo test -p rave-doc-fields`); the
  server crate itself is about 4 % smaller, so its own build changes little so far (peak `rustc`
  memory 10.3 → 10.1 GB for a clean all-features build, 14.9 → 14.8 GB for its tests).
  The databases followed (`rave-db`: the pool, the queries of `crate::db`, the migrations, now in
  `backend/crates/db/migrations/` and `migrations_server/`, and the small rules the queries share
  with the server), with the plain text of mail bodies (`rave-text`) as a leaf both it and
  `rave-decode` use. The tag and bulk jobs' tables stay in the server. The server crate is about 9 %
  smaller (355k → 325k lines): with 6 build jobs, a test build after a change to a route takes
  43 s instead of 49 s, an incremental release build 15.8 s instead of 16.6 s, clippy 23 s as before,
  and a clean release build is unchanged (6 min 20 s).
  The calendar followed (`rave-calendar`): iCalendar read and edited, time zones, `.ics` files
  and subscribed feeds, the CalDAV server's iCalendar objects (`ical_map`), and the calendar's
  tables with recurrence and RDATE expansion (`crate::db::calendar`, `calendar_series`,
  `calendars`), re-exported at their old paths; fetching calendars, the routes, the CalDAV
  handlers, sharing, scheduling, reminders and free/busy stay in the server. `cargo test -p
  rave-calendar` runs its 73 tests in a second without building the server. The server crate is
  about 2 % smaller again (328k → 321k lines); with 6 build jobs the build after a change to a
  route is as before within what a shared build host measures (a test build about 47 s, an
  incremental release build 25–31 s, clippy 25–29 s).
  The chat followed (`rave-chat`, its SDK code behind its own `matrix` feature): the rooms and
  what the chat list shows of them, bridge special messages, contact names for numbers,
  notification levels and snoozes, personal history removal, media and the media cache, large
  uploads and files sent not kept, the bridges' provisioning API and internal mode, device
  verification, sync supervision and slow-request timing, re-exported at their old
  `crate::matrix::` paths. The clients themselves (`MatrixManager` with its sync handlers, push
  and webhooks), external accounts, the chat search index, the cached pages and removed rooms,
  shared boards, the routes and the agents' tools stay in the server, which hands the crate what
  it needs at start (the user databases and the index removal for `history`, the event bus as
  `RoomUpdates`). `cargo test -p rave-chat --features matrix` runs its 101 tests in under a second
  without building the server, and after a change to a chat file its test build takes 2 s
  instead of the server's minute. The server crate is about 3 % smaller (326k → 317k lines), but
  it still uses matrix-sdk itself (the clients, the routes), so its build is as before within
  what a shared build host measures (medians of three with 6 build jobs, before → after: a test
  build after a change to a route 61 → 56 s, an incremental release build 30 → 33 s, clippy
  33 → 39 s, a test build after a change to a chat file 62 → 59 s).
  Files followed (`rave-files`): the rows and the content-addressed blob store, names and kinds,
  retention and the retention lock's rules, maintenance and the export manifest, ingest, scan
  folders, people outside the server, the rows of *Make scans searchable*, the document fields'
  rows and rules with the payment details kept per file, the import jobs' tables, and WebDAV's
  paths, XML, locks and ownCloud properties, re-exported at their old paths (`Store::of` takes the
  configuration through `store::Dirs`). The placement checks and sweep, sharing, thumbnails, the
  text for search, the OCR jobs, the document rules' run, the importers' runs, the WebDAV handlers
  and the routes stay in the server. `cargo test -p rave-files` runs its 82 tests in a second; the
  server crate is 3 % smaller (332k → 322k lines), and with 6 build jobs a test build after a
  change to a route takes about 55 s instead of 60 s, the other builds as before within what a
  shared build host measures (an incremental release build 32–34 s, clippy 30–33 s).
  Then the rest of the chat followed, so that the server no longer depends on matrix-sdk or
  matrix-sdk-ui (`cargo tree -p rav-email-server -e normal --depth 1` lists neither): the client
  manager with its sync handlers, push and webhooks, external accounts, removed rooms, the kept
  pages, filling the chat search index, the chat helpers of the routes and agents, the chat routes'
  handlers (the server still registers them, with the session check, CSRF and the demo's rules)
  and sending files. What chat needs of the server goes through `rave_chat::host::ChatHost`, a
  trait object the server installs at start (events as the `MailEvent`s of the same names, Web
  Push, webhooks, the Tantivy chat index and its file readers, the boards' worker, task
  removal), and `rave_chat::web::WebHost`, installed with the router (the session, the
  configuration, errors answered as `AppError`); secrets are sealed with the server's `SecretBox`
  and external homeservers checked against `MATRIX_ALLOWED_PRIVATE_HOSTS` through small traits
  handed to `rave_chat::init`. Shared boards stay with the tasks and reach their rooms through
  `rave_chat::handle` (IDs as strings, events as JSON); chat search and serving media stay in the
  server. The server crate is about 3.5 % smaller again (324k → 313k lines; rave-chat 9k → 22k)
  and its builds are faster (medians of three with 6 build jobs on a shared build host, 1-minute
  load about 4–14 after against 4–28 before; before → after: a test build after a change to a
  route 50 → 40 s, an incremental release build 26 → 25 s, clippy 26 → 24 s, a test build after a
  change to a chat file 49 → 44 s; the first full builds: tests 411 → 335 s, release 834 → 689 s,
  clippy 225 → 147 s, one run each).
  Contacts followed (`rave-contacts`): what Rave reads of a vCard and its surgical edits,
  contacts as CSV, what is kept of the address books' cards and the contacts made from them,
  likely duplicates, merges with the merge log and undo, contacts of different books linked as
  one person, links that fill in both books or move into one, chat people who look like a
  contact, and the dispatch of writes to a contact's book, re-exported at their old
  `crate::contacts::` paths. A write to a book goes through `rave_contacts::books::{GoogleBooks,
  DavBooks}`, which the server implements for its People API and CardDAV clients; why a fetch
  or a change failed (`FetchFail`, `EditError`) moved to `rave_calendar::fail` for that. CardDAV
  (discovery, the sync, the writes), Google's People API, the contact form's and agents' writes
  and lookups, the routes, the MCP tools and the CardDAV server stay in the server, and so do the
  tests of a link's writes against its CardDAV and Google fakes. `cargo test -p rave-contacts`
  runs its 84 tests in under a second, and its test build after a change to a contacts file
  takes about a second. The server crate is about 3 % smaller (303k → 293k lines); its own
  builds are as before within what a shared build host measures (medians of three with 6 build
  jobs, 1-minute load about 4–13 before and 7–14 after; before → after: a test build after a
  change to a route 43 → 45 s, an incremental release build 24 → 26 s, clippy 23 → 28 s, and a
  test build of everything after a change to a contacts file 43 → 55 s, which now builds the
  crate and its tests before the server).
  The mail protocols followed (`rave-mail`): the IMAP client for the user's mailbox with its
  sessions, connection (TLS, SSO login) and FETCH parsing, the SMTP client and message types,
  the ManageSieve client, `MailTransport`, `net_guard`, `extra_ca`, the split inbox's header
  facts, `ConnectError`, and the protocol side of fetching other accounts (`fetch::remote`,
  `guard`, `gmail`, `lmtp`, `import_plan`, `autoconfig`, `FetchError` and its codes), re-exported
  at their old paths. The server hands an SSO mailbox's XOAUTH2 token to the clients through
  `rave_mail::oauth::MailOAuth` (installed by `auth::oidc::init`), builds the transport from
  `TransportSettings` (`MailTransportExt::from_config`, which keeps `smtp_login` and its
  custom-server checks) and the fetch policy with `fetch::net_policy`; the fetch runs, workers,
  ledger, delivery, cleanup, mirror, flags, imports and OAuth, the activity log, the usage
  counters, the identities' outgoing servers, IDLE and the routes stay in the server. The mocks,
  the LMTP fake server and the TLS test certificate are behind rave-mail's `test-support`.
  `cargo test -p rave-mail` runs its 161 tests in about 5 s without building the server. The
  server crate is about 4 % smaller (303k → 290k lines; rave-mail 13.6k), and its builds change
  little (medians of three with 6 build jobs, before and after alternating on a shared build host,
  1-minute load 3.5–9; before → after: a test build after a change to a route 42 → 39 s, after a
  change to an IMAP file 40 → 40 s, an incremental release build 23 → 21 s, clippy 22 → 22 s).
  The tasks followed (`rave-tasks`): reading and writing VTODOs, the task lists and tasks with
  the three-way merge, boards with their columns and card order, labels and milestones, links
  between cards, the shared boards' projection of their rooms and their outbox, comments, what
  others changed on a board since the user looked, the bundled pushes of a board's changes, the
  activity log's entries, the notes for task webhooks, and creating, changing, moving and
  deleting a task in whichever kind of list it is, re-exported at their old `crate::tasks::`
  paths; `DueReminder` moved to `rave_calendar::reminder` for it. The crate writes synced lists
  through `rave_tasks::{CalDavTasks, GoogleTasksApi}`, which the server implements for its
  CalDAV accounts and Google Tasks and installs with `tasks::install_backends` once either is
  set up, tells the webhooks of a change through `hooks::set_toucher` and words a board's
  digest in the push's language through `digest::Words` (`push_text::Texts`). The CalDAV and
  Google sync, the web's and agents' operations (`tasks::ops`), the board rooms' side
  (`matrix::boards`, `board_*`), the routes and the MCP tools stay in the server, and so do the
  tests against the CalDAV and Google fakes. `cargo test -p rave-tasks` runs its 110 tests in
  about 2 s. The server crate is about 4.6 % smaller (280k → 267k lines; rave-tasks 13.1k), and
  its builds change little (medians of three with 6 build jobs, before and after alternating on
  a shared build host, 1-minute load 6–28; before → after: a test build after a change to a
  route 41 → 40 s, after a change to a tasks file 39 → 36 s, an incremental release build
  20 → 19 s, clippy 22 → 21 s).
  Then what the routes have in common (`rave-core`): the API's error (`AppError`, its codes and
  JSON envelope, the answers of `DbError` and `FetchError`; `ChatError` now converts to and from
  it in rave-chat), the session types a route takes (`AccountSession` as `SessionState`,
  `AuthMethod`, `ServerEndpoint`, an agent's `AgentAccess`), the CSRF check, and route
  registration with the demo's declarations (`Routes`, `Demo`, `RouteRule`), re-exported at their
  old paths. `Routes::authed` runs the server's session check, which `app_routes` installs with
  `rave_core::routes::install_auth_guard`; the sessions' store, the sign-in, the rate limits,
  `AppServices` and `AppConfig` stay in the server. The first routes left with it: those of a
  user's settings and saved things (`rave-prefs`: the vacation reply, notification preferences,
  recent and saved searches, templates, PDF signatures, relay senders, the calendar's stickers),
  unchanged and re-exported at their old `crate::routes::` paths; the route table and its test
  are as before.
  Next in rave-core: `AppConfig` with the settings it checks against (the demo's own settings,
  `PGP_KEYSERVERS` and how those servers are asked) and the folder ids' cipher, parsed and
  checked as before. More routes moved, each area's crate with a small host trait for what only
  the server has: PGP's routes (`rave-pgp`), the sender identities' (`rave-identities`, through
  `IdentitiesHost`), the contact groups' (`rave-contacts`), and the tasks' and boards'
  operations and routes with the board rooms' side that needs no worker (`rave-boards`, through
  `BoardsHost`: who may read a mail folder, the Google Tasks switch, a board marked seen on the
  request's event bus, the chat routes' slow-request log). The CalDAV and Google sync of task
  lists, the board worker, the MCP tools and the GitHub sync stay in the server; status codes,
  texts, the route table and the demo's rules are as before.
  Then fetching from other accounts (`rave-fetch`): the service with its stored secrets and
  OAuth states, the fetch runs and their workers, the ledger, delivery, the Rspamd scan,
  cleanup and deletions at the source, flags sent back, spam reported back, "Import the whole
  account" with the removal of its originals, the mail import from files with its uploads,
  OAuth sign-in and the Activity log (which the calendar, Files and sign-ins write with too), re-exported at their old `crate::fetch` and
  `crate::activity_log` paths. What it needs of the server goes through `host::FetchHost`, which
  `main` installs before `fetch::init` (the background watch's login, waking the user's sync
  after a delivery). Below it, the stored secrets' sealing, the key files and free disk space
  moved to rave-core, what a Google grant holds, Trash or Junk with dropping what went from
  the cache and the tag jobs' table to rave-db (the reads of whole rows take what a bulk plan
  offers to undo, which the server's `db::tag_jobs` passes; the mail import's jobs have none),
  and the zip archives' limits to rave-files. The fetch tests run in the crate
  (`cargo test -p rave-fetch`), but the one that a delivery wakes the user's sync, which stays
  in the server with the crate's `fake` (`test-support`). Worker startup order, status codes,
  texts and timings are as before. The server crate is about 8 % smaller (261k → 241k lines;
  rave-fetch 19.6k).
- For developers: one way to write a route test (issue #154,
  [development.md](development.md#writing-a-backend-test)): `TestEnv::builder(login)` with
  options for Files, OCR, an SMTP server, the mail server mocks and a second user, on the config
  `AppConfig::test_defaults()`. The server database in tests is a copy of a template migrated
  once per process like the user databases, and each copy draws its own random values (the
  sender-trust cache key, the default calendar's uid), which made the `sender_trust` tests flaky
  when they ran at once. Each test has its own data directories, removed once the pools using
  them are gone, and `argon2`/`blake2` are built optimised in dev builds. With 6 build jobs,
  `cargo test --all-features` takes 82 s instead of 94 s; a test build after a change to a
  route is unchanged (39 s).

*Fixes*

- Accounts on a server with sparse UIDs (a few hundred messages numbered up to 1.7 billion) were
  never checked to the end, and their import did not get past the first folder: searches went over
  fixed UID windows (50 000, the import 5 000), tens of thousands of them, nearly all empty.
  A folder with at most 50 000 messages (EXISTS) is now covered with one search, as the answer
  cannot be longer than one window's. A bigger one whose UIDs spread much wider than its messages
  (#187) goes by windows that end at the UIDs of every 50 000th (the import: 5000th) message, asked
  for with one `FETCH n,2n,… (UID)` (at most 1000 numbers; `fetch::remote::Windows`,
  `RemoteSession::windows`), so each window holds at most that many messages; a server that does
  not answer each number (a message expunged since SELECT) gets the fixed windows.
- Mail fetched from a connected account while no Rave window was open reached the mailbox but not
  the cache: AI agents' `search_mail` and `list_folders` (and the folder counts, push and webhooks)
  missed it until a window opened (#172). The cache is written only by the per-user sync worker,
  which runs for a WebSocket client or the background watch, and the watch held the mailbox only
  for a badge client, push, mail webhooks, the vacation responder, snoozes and follow-ups.
  `BackgroundWatch::wanted` now also holds it while `fetch::user_fetches` (the feature on and an
  enabled account), and `check` keeps the stored login past the session timeout in that case with
  LMTP delivery too (`user_has_accounts` only did for APPEND). `cycle::fetch_folder` wakes the
  user's worker after a run that delivered anything (`fetch::delivered`, a drop guard so a run cut
  short counts too): `BackgroundWatch::wake_sync` starts it with the stored login and rings it as
  urgent. The MCP read tools catch up first (`realtime::catch_up`): `search_mail` (the `in:` folder,
  else INBOX and enabled accounts' `deliver_folder`s), `list_folders`, `get_thread` (those and the
  message's folder) and `get_message` (its folder) compare IMAP `STATUS` with the cache as a sync
  cycle does (UIDVALIDITY; with CONDSTORE HIGHESTMODSEQ and the message count; else UIDNEXT past
  the newest cached UID). When behind they ring the worker and wait, at most 5 s, for a cycle
  begun after the ring to reconcile every folder (`SyncWorkerManager::sync_now`; `run_sync_then`
  reports the point after the folder pass, before gap fill, backfills and the body index). Checks
  are debounced per user and folder (5 s, marked before asking, kept in the manager) and skipped
  while a cycle reconciled within 5 s; without a kept login nothing is asked. `wake_pending` no
  longer takes the urgent flag, so the cycle after the deep indexer hands over to news begins at
  once instead of waiting out the 20-second keepalive gap.
  Review fixes: the cache is behind when `STATUS` differs from what the last cycle that brought the
  folder up to date saw (`Seen`, kept per folder in the user's `Passes` and reported by
  `run_sync_then`), not when it differs from the cache itself: UIDNEXT stays past the newest cached
  UID after the newest message is deleted or a folder emptied, and with CONDSTORE the count differs
  while older mail is still loading, which made every read a forced cycle. The cache comparison
  remains only before a folder's first cycle since startup. Forced cycles are limited to one per
  20 s per user (`FORCE_EVERY`, the keepalive gap); within it the worker is rung without the
  urgent flag and the read takes the cache.
  A rejected login (`ImapError::AuthenticationFailed` on a check) went on failing one `LOGIN` per
  folder every 5 s; now it calls `BackgroundWatch::login_rejected` (the stored login dropped, agents
  suspended) and catch-up keeps the password's SHA-256 per user and asks nothing with it again
  (`CatchUp::LoginRejected`) until another password is used or a sign-in calls
  `SyncWorkerManager::login_accepted` (from `record_sign_in`).
  `sync_now` could not see its worker stop: it held the old `Passes`, whose sender `stop` never
  dropped, and a ring to a worker ending on its idle timeout went unheard. Each worker now holds a
  `watch` sender for its life (`lives`); `sync_now` returns false once its worker is gone and its
  passes were forgotten or the user shut down, and replaces a worker that ended on its idle timeout
  once (`ensure_worker` no longer hands out the bell of a worker whose life has ended).
  The debounce map took any folder name an agent gave (`get_message`) and was pruned only above
  10,000 entries: only names up to 1,024 bytes that are in the user's cache are claimed now, entries
  older than 5 s go at most every 5 s, and `stop` forgets the user's.
- Old chats a bridge backfilled and marked read through the user's double puppet (mautrix
  `mark_read`, or history past `unread_hours_threshold`) showed as unread with all their old
  messages. Continuwuity's sliding sync (list `timeline_limit` 1) does not send the user's own join
  when the double puppet joins the new portal, so the SDK keeps the room as an invite and drops its
  timeline until Rave joins or settles it; the receipt is stored but its event never reaches the
  SDK's event cache, and the SDK (`compute_unread_counts`) then counts every message it later loads
  as unread (its back-pagination for the receipt does not recover from an empty cache).
  `RoomMeta::unread_counts` now looks up the user's own receipts (`latest_active`, `pending`, the
  stored `m.read` and `m.read.private`, unthreaded and main) that are not on a loaded event, takes
  the newest one's `origin_server_ts` (event cache store, else `GET /rooms/{id}/event/{id}`,
  remembered per event; not found: asked again after 10 minutes) and takes off the SDK's counts the
  messages it counted that were sent no later than that (`QuietCalls::read_by_receipt`,
  `sdk_counts_unread` mirrors the SDK's `marks_as_unread`). In every room, not only bridged ones;
  only rooms the SDK counts something in are looked at. The chat list, the Chat badge and the
  unread filter use these counts.
- After a Google password change (issue #173), signing in again on the mail account brought the
  mail back but Calendar, Tasks, Contacts and Drive stayed stopped: one grant's refresh token is
  kept twice (`fetch_accounts.password_enc` for mail, `google_accounts.refresh_token_enc` for the
  rest) and the mail's *Sign in again* replaced only its own copy, asking Google for the mail scope
  alone. Now both copies follow every sign-in of an address: `connect_oauth` (mail) stores the
  grant on the address's `google_accounts` row too (`GoogleCalendar::signed_in_again`, update only,
  nothing turned on) and starts a Google sync; the calendar callback hands a grant that holds
  `https://mail.google.com/` to `FetchService::google_signed_in`, which replaces the mail copy and
  its cached access token. Both sign-ins ask again for what the address holds (`oauth_start` adds
  the `google_accounts` scopes of the `login_hint`; `/api/calendar/google/connect` adds them and,
  for an address whose mail signs in with Google, the mail scope), without `ask:` flags, so nothing
  is switched on. A sign-in stores the scopes Google lists for the new token, never ones it lacks
  (`store_grant`; only a grant Google lists no scopes for keeps what was held, with what was asked
  added). The mail's sign-in replaces the `google_accounts` copy only when the new grant holds every
  part that row holds, or when the row is refused (`access_expires = -1`): a narrower grant (the
  user unticked Calendar on Google's page) leaves a working token alone, and one that replaces a
  refused token is stored as listed, so the parts it lacks show `needs_scope` with their button.
  The calendar's own connect and `adopt` (a mail sign-in with parts picked) always replace it. A refresh Google refuses with `invalid_grant` marks
  the account (`access_expires = -1`, `google::REFUSED`, no migration; written, like a renewed
  access token, only while the row still holds the refresh token that was used, so a late answer
  for the old grant leaves a new sign-in alone): `GET /api/calendar/google`
  says `needs_sign_in`, the sync problems list the calendar (`calendar`/`google`/`sign_in`), and
  the Tasks and Contacts views give `error_code: "sign_in"`. Calendar, Tasks, Contacts and a Drive
  import stopped with `FILES_IMPORT_SIGN_IN` offer *Sign in again* (`useConnectGoogle` with the
  parts that are on); the account card's chips turn red. A 5xx from Google's token endpoint is no
  longer reported as a refusal, and neither are other refusals than `invalid_grant` (`invalid_client`
  after the client secret changed, 429): they are plain errors (`Google token refresh failed:`
  with the status and Google's error code), and *Sign in again* is offered only for `invalid_grant`
  or an account marked refused (`is_sign_in_error`).
- Indexing fetched bodies with `BODY[]` and so marked every indexed message read on the server; it
  uses `BODY.PEEK[]` now.
- The deep indexer cached raw attachment data (gigabytes on a large archive) and left `cid:` images
  unresolved, so inline images and the attachment list were missing; it now caches what opening a
  message does, and such cache rows are refetched.
- Images shown in the body are not listed again as attachments, and embedded images no longer count
  towards the length at which a message is clipped.
- Opening a message in a long thread took seconds on a large cache: the thread lookup scanned
  `references_header` with `LIKE '%id%'` once per message id; it now uses the indexed `thread_id`.
- The folder list recounted unread mail and built thread previews for every folder on each request
  (about 2 s on a 127k-message cache); previews are only sent on the first load and the counts use an
  index.
- Adaptive dark-mode emails took the first background in their dark CSS for the whole message (a
  Google Calendar invitation turned light blue); only page or wrapper rules count now.
- **Security** (from a code review): mail HTML shown in the app itself (the reply quote, the
  signature preview) is sanitized with DOMPurify, and recipient suggestions are escaped; both let a
  crafted mail or sender name run script in Rav. The WebSocket requires the account's HttpOnly
  session cookie. ManageSieve refuses to log in without STARTTLS when `TLS_ENABLED`. Connecting a
  Google account is bound to the browser that started it. With the image proxy on, the mail view
  loads no remote image directly.
- Saving a draft wrote the new copy only after deleting the old one, so a failed save lost the
  draft while showing "saved".
- Signing out removes that browser's push subscription; signing out on one device no longer stops
  the background watch for the others; a stored login the server rejects is dropped instead of
  retried every minute (fail2ban).
- Search index writes no longer get lost when two happen at once; bodies that cannot be fetched
  are skipped after three tries; the indexer only yields to real new mail. Server search keeps
  partial hits and pauses itself on servers without full-text indexes.
- Junk and trash folders are recognised by their special-use flags and by name in several
  languages (`INBOX.Junk`, `Junk E-mail`, `Papperskorg`), in one place.
- `LINK_PROXY_ENABLED` works (links pointed at a route that did not exist), and Rav works under a
  `BASE_PATH` (service worker, manifest and icons assumed `/`).
- A reply or forward started with `<p><br></p>`, which the editor kept as a hard break: two empty
  lines above the signature, and the reply was sent as `<p>text<br></p>`. It starts with one empty
  paragraph now.
- Drafts: reopening a draft right after closing shows the latest edit, the Drafts list updates at
  once and opens the new copy, and images removed from the text are not sent as attachments.
  *Discard* removes every copy of the draft on the server (found by its Message-ID), also when the
  stored UID was lost, and saving clears old copies left behind.
- Full-text indexing no longer stalls behind trash/spam and runs on a time budget (hours instead of
  days for a large archive).
- New mail in folders other than the open one shows up in its list; a reload no longer flashes
  "No messages" or a load error.
- vCard import of grouped properties (`ITEM1.EMAIL`, as written by Thunderbird and Apple Contacts);
  non-ASCII folder names (IMAP modified UTF-7) shown decoded; Message-ID in the sender's domain;
  dark native controls and thin scrollbars; collapsed folders are remembered.

Rave keeps Rav's internal names (cookies, storage keys, the `rav-email-server` binary) so an
existing Rav installation upgrades without signing anyone out.
