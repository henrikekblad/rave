# Accounts: other accounts and sending through other servers

One Rave mailbox can stand in for several accounts, like Gmail's *Check mail from other accounts*
and *Send mail as*. Settings → **Accounts** shows them the way Apple's Internet Accounts or
Thunderbird do: one account, several services.

<p align="center">
  <img src="screenshots/desktop-accounts.webp" alt="Settings, Accounts in the dark theme: one compact row per account (the mailbox, Gmail switched off, Lumen &amp; Pine checked a minute ago, and an outgoing server with two addresses), a calendar subscription, the Import &amp; export shortcuts and the + Add button" width="80%">
</p>

## What it does

- Fetch from any IMAP account: *Sign in with Google* or *Microsoft* (your own OAuth app; for
  Microsoft also [with a code](#microsoft-without-your-own-app-sign-in-with-a-code) and no app of
  your own), or a password.
- Fetch from a JMAP server (Fastmail, Stalwart, Cyrus) with an API token or a password: see
  [JMAP accounts](#jmap-accounts-fastmail-stalwart-cyrus).
- Spam both ways: the source's spam folder is fetched into Junk, and marking junk (or not junk)
  is reported back to the account the message came from.
- Fetched mail goes through your Sieve filters (in the stack, or with `LMTP_HOST`), or into a
  folder per account.
- The inbox per account: under Inbox in the folder list, your mailbox's own address and each
  account that delivers into the inbox, with their unread counts; each opens the inbox showing
  only that account's mail. A message belongs to the account it was sent to: its address or one of
  its identities' in To or Cc (the first that matches, in header order), else in `Delivered-To` /
  `X-Original-To` (Bcc, lists); when the account that fetched it is among them, that one. So mail a
  work address forwards to Gmail counts as the work account's. Without a matching address it is the
  fetching account's, and the rest is your own address's (case-insensitive; Gmail addresses also
  without dots and `+suffix`). *Settings → Reading → Show the inbox by account* switches the
  entries off.
- With those entries switched off, each message in the inbox shows the account it belongs to
  instead (by the same rule): its icon beside the date in the message list, with the account's
  name in the tooltip, and *via* and the account at the right end of the From line in the reading
  pane. So does mail in a folder an account delivers into ("Deliver to folder"), which counts as
  that account's even when no address matches. Mail of your own address, and mail in other
  folders, shows none; only a connected account is ever named (an `X-Rave-Fetched-From` header in
  mail delivered directly is ignored unless it names one).
- A colour per account: where a list mixes mail of several accounts (the inbox showing more than
  one account's mail, or a folder accounts deliver into), each row has a small coloured dot in
  its left margin, so you see at a glance which account the mail came to; the account is named in
  the dot's tooltip and to screen readers. The dot takes no width of its own and is the same in
  the compact, comfortable and phone layouts. A list of one account's mail (its entry under
  Inbox, or a mailbox without connected accounts) shows none. Each account's card has *Colour in
  the inbox* (under *Receive*): *Automatic* (the default: a colour no other account has, the
  same each time), one of eight colours, or no dot; the *Mailbox* card has the same for mail to
  the mailbox's own addresses. *Settings → Reading → Account colours* switches all dots off and
  keeps the colours. The colour is `colour` in `GET /api/fetch-accounts` (`auto`, `none`, or
  `blue`, `green`, `purple`, `teal`, `pink`, `yellow`, `red`, `orange`) and is set with
  `PUT /api/fetch-accounts/{id}/colour` (`{"colour": "teal"}`); the mailbox's is the display
  setting `mailbox_colour`, the switch `account_dots` (`PUT /api/settings/display`).
- Each address sends through its own account's SMTP server, or one you choose.
- Import a whole account once: Gmail's All Mail with labels as tags, or every folder of any
  other IMAP account (you pick the folders; Trash and Junk only when ticked), in the background
  within a daily download limit, with an estimate first, progress on the card, Stop and Resume.
- Optional cleanup at the source after N days, off by default and with a preview first.

## The Accounts page

Settings → My account → **Accounts** is one page, with one **+ Add** button on top for every kind
of account. It opens a chooser grouped by what an account brings:

- **Mail**: Gmail, Microsoft (Outlook.com, Hotmail, Microsoft 365), other mail (IMAP) and other
  mail on a JMAP server (Fastmail, Stalwart, Cyrus); and,
  not accounts but sent from here too, an **Address to send from** (an alias, or another address
  you send as through this mailbox: the address form below) and **Send through another server
  (SMTP)** (an address that goes out through Mailgun, your provider or another SMTP server: first
  which address, one of yours or a new one, then its *Send through* form at another server; an
  outgoing server always belongs to an address).
- **Calendar & contacts**: a Google account for its calendars, contacts, tasks or Drive without its
  mail, a calendar & contacts account (CalDAV/CardDAV: Nextcloud, iCloud, Fastmail, Radicale) and
  a calendar subscription (an ICS/webcal link).
- **Chat**: each network this server has a bridge for (WhatsApp, Signal, Slack…), opening that
  network's sign-in (QR code, pairing code…); networks the server has not set up are listed with
  what the administrator does to add them.
- **Photos**: Immich.
- **Another Rave mailbox**: signing in to a second mailbox on this or another Rave server.

<p align="center">
  <img src="screenshots/desktop-add-account.webp" alt="The + Add chooser on Settings, Accounts: Mail (Gmail, Outlook, other IMAP, an address to send from, sending through another SMTP server), Calendar &amp; contacts (Google without mail greyed as not set up on this server, CalDAV/CardDAV, a calendar subscription), Chat, Photos (Immich) and another Rave mailbox" width="80%">
</p>

What this server cannot add (CalDAV not set up, no Google sign-in, addresses that cannot have a
server of their own) is shown greyed, with why; in the public demo only *Address to send from* and
*Another Rave mailbox* can be picked. The search in Settings finds each kind by name ("gmail",
"outlook", "whatsapp", "immich", "caldav", "ics", "alias", "send as", "smtp", "outgoing
server"…) and opens the chooser at that choice. Settings → Calendar, Contacts and Chat each have an **Accounts** section too: the accounts
that feature gets its data from, and a *+ Add* that opens the chooser at that feature's group. The
page below it:

- **Your accounts**: one list, one compact row per account, folded until opened. Each row has a
  round 40 px picture (the provider, the network, the kind), then two lines:
  - line 1: the service or the account's name in bold, then who it is, muted (the address, the
    login, the phone number formatted as `+46 70 123 45 67`; for Slack the workspace is the name
    and the person signed in the identity);
  - line 2: chips for what the account brings — *Mail*, *Calendar*, *Contacts*, *Tasks*, *Chat*,
    *Photos* — green when on, red for a problem, grey when the account could have it but it is off
    (a Google account's Contacts or Tasks before they are turned on), then a dot (green fine,
    yellow passing or partly failing, red only you can fix it) and a few words (*Checked 5 min
    ago*, *Can't fetch mail*, *Needs signing in again*, *Connected*). A chip's title says more
    (*Receiving and sending*, *Receiving failed*), and a click opens the row at that part's switch.

  On the right one main action — *Edit* (opens the row), *Sign in again* when only that fixes it,
  *Open chats* for a chat account (Chat filtered to that network), *Open in Files* for Immich (or
  *Change key* when Immich refuses it) — and a ⋯ menu with the rest (*Rename*, *Sign-in settings*,
  *Remove*; *Sync now* for a calendar & contacts account; the bridge chat and Chat settings for a
  chat account). Rows that need you (red first, then yellow) come first, then the mailbox, then
  the rest as added: the mail accounts, the outgoing servers, then the other kinds.

  With more than eight accounts a filter sits above the list: *Needs attention (n)* (when any),
  *All*, then *Mail*, *Sending* (the outgoing servers), *Calendar*, *Contacts*, *Chat* and *Photos* for the kinds you have. An
  account shows under every kind it brings (a Google account under Mail, Calendar and Contacts;
  tasks count as Calendar). The filter is part of the page's address (`#/settings/accounts?show=chat`),
  and *Manage in Accounts* on Settings → Calendar, Contacts and Chat opens the list filtered to
  that kind (with the filter shown, however short the list, to turn it off).
  - **Mailbox** (the first card): the mailbox on this Rave server you sign in with. Mail from all
    your accounts is kept in it, and it is what other mail apps (Thunderbird, a phone's mail app)
    connect to over IMAPS. Links to Security (signing in and out), Filters, Vacation and Server → Status
    (storage); its summary counts its addresses and aliases (those that belong to no connected
    account) and how many leave by another route (`3 addresses · 3 via Mailgun`); the count is a
    link to the address table.
  - **Mail accounts** (Gmail, a Google Workspace account, Outlook.com, a work account, ...) with
    their parts:
    - **Mail, receive**: Rave fetches new mail from the account into this mailbox, also while no
      Rave window is open, optionally into a folder of its own (*Deliver to folder*). It can clean
      up old mail at the source and teaches the source's spam filter what you mark as spam here.
    - **Mail, send**: the account's login may be used for sending; its own addresses go out
      through the account's SMTP server with the same sign-in.
    - **Addresses**: counted in the card's summary (a link to the address table, where they are
      edited); the account's own address is made from it when the account is added. Another one
      (an alias at the provider) is added in the table with *Receives in* set to the account, or
      an existing address is moved there; while *Send* is on it goes out through the account like
      the account's own address (unless it has a route of its own), otherwise it gets no route
      until one is chosen.
    - **Calendar**, **Tasks** and **Contacts**: for Google accounts, the account's calendars,
      Google Tasks (*Sync tasks*) and My Contacts (*Sync contacts*), with the same Google sign-in
      (see [Google calendars](calendar.md#google-calendars), [Google Contacts](contacts.md#google-contacts) and [tasks.md](tasks.md)), and, with Files on,
      *Google Drive* to import the account's Drive into Files (see
      [Files](files.md#working-with-files)); for Microsoft
      accounts the calendars. Calendars, task lists and address books of other providers come
      through a calendar & contacts account (CalDAV/CardDAV), a card of its own (see
      [calendar.md](calendar.md#calendar--contacts-accounts-caldavcarddav-nextcloud-icloud-fastmail-radicale)).
  - **Outgoing servers**: the SMTP servers addresses send through (Mailgun, SendGrid, Amazon SES
    or any other host), after the mail accounts, one row per server (per host; per host and port
    when one host is used on two ports), made from the addresses' *Send through* settings. Nothing
    is stored for them: each address keeps its own login, so three addresses on one Mailgun
    account with a login each are one row, *Mailgun · 3 addresses*, with a *Sending* chip and the
    host. Its details give the server and each address with its login; an address (or its item in
    the ⋯ menu) opens that address's *Send through* form in the address table, where a server is
    added, changed or left. The settings search finds them ("outgoing server", "smtp", "mailgun"):
    the first server's row, or + Add at *Send through another server (SMTP)* when there is none.
  - **Chat accounts**: one row per account on a bridged network (a WhatsApp number, a Signal
    account), with its state as the bridge reports it, *Sign in again* when it lost its login, the
    bridge's own chat and *Remove* (see [chat.md](chat.md#signing-in-to-a-network)). Its details
    give the bridge's own words, a short line about the network's risks (WhatsApp), and a link to
    Settings → Chat, where how chat behaves (status updates, history, search) is set; it also
    lists an account that needs signing in again, with the same sign-in.
  - **Immich**: the photo server's card, when connected.
- **Calendar subscriptions**, when there are any.
- **Addresses**: the one place addresses are managed. Every address you send from, with
  ★ for the default and its sender name, where its mail arrives (*Receives in*: the mailbox, a
  connected account, or — when that account's receiving is off), how it goes out (*Sends via*:
  `via Gmail`, `via smtp.mailgun.org (user)`, `via this server`, or a red `cannot send yet`), the
  first words of its signature and its Reply-To. The address opens its form (name, signature,
  Reply-To, *Receives in*, default, and **Delete**, which asks first) and the route its *Send
  through* form, in place. On phones each row takes two lines. **Add address** opens + Add at
*Address to send from* (as the feature tabs' *+ Add* open it at their group); its form
  (and an address's) asks where the mail arrives (*Receives in*: the mailbox or a connected
  account), which decides the card that counts it. The default address cannot be deleted (make
  another one the default first), and a connected account's own address stays with the account:
  it has no *Delete*, cannot be changed to another address, and goes when the account is removed.
  The API refuses both too (`DELETE /api/identities/{id}` answers 400 `IDENTITY_DEFAULT` or
  `IDENTITY_ACCOUNT_ADDRESS`).

An address always lives under the account where its mail arrives (`identities.account_id`; the
mailbox when none), whatever it sends through: a Gmail alias that goes out through Mailgun stays on
the Gmail card, with a `via Mailgun` chip, and the card's summary says "1 via Mailgun".

Each row starts folded, however many there are, and each device remembers which were opened.
Opened, it shows the details: a failing fetch in words, the last fetch, the addresses with ★ and
those leaving by another route, then the settings. A row opens by itself once for a new problem
(not again for the same one), for a just-added account, when a provider's sign-in comes back, and
for a search result that points into it.

Old links (`#/settings/mailbox`, `#/settings/connected`, `#/settings/identities`,
`#/settings/otherAccounts`) lead to Accounts, `#/settings/account` and `#/settings/signin` to
*Signed in here* at the top of Security. Each user manages
their own accounts. Rave does no account administration on the mail server.

### How it is stored

A connected account is a row in `fetch_accounts` (server, login, fetching options; *Receive* is
its `enabled`). Its identities point to it (`identities.account_id`) and so does its Google calendar
connection (`google_accounts.fetch_account_id`); *Send* is the identities' `identity_smtp` row in
`account` mode. V069 linked what existed before: identities that sent through an account or have
its address, and Google calendar connections with an account's address. A Google calendar
connection without a mail account is a card of its own; turning *Receive* on there signs in to
Google for the mail too.

The dot colours are in `user_meta`, no column of their own: `display.account_colours` is a JSON
map from account id to its colour or `none` (an account left out is automatic, worked out in the
browser so it stays clear of the colours picked for the others; removing an account drops its
entry), `display.mailbox_colour` the mailbox's own, and `display.account_dots` the *Account
colours* switch.

## Other accounts

### Adding an account

**+ Add** → *Gmail*, *Microsoft* or *Other mail (IMAP)*, type the address and press *Continue*.
Rave looks the server up in this order, each with a 5-second limit:

1. Thunderbird's database of providers (`https://autoconfig.thunderbird.net/v1.1/<domain>`). It
   covers the big providers and many smaller ones (One.com, Binero, ...).
2. The domain's own autoconfig file (`https://autoconfig.<domain>/mail/config-v1.1.xml`, then
   `https://<domain>/.well-known/autoconfig/mail/config-v1.1.xml`).
3. DNS SRV records `_imaps._tcp` / `_imap._tcp` (RFC 6186).

If nothing turns up (e.g. Loopia), enter the IMAP server by hand. The domain lookups run on the
server, so they are guarded: https only, no redirects, only public addresses, at most 256 KB.

Then pick the services (receive, send, and for Google the calendars, contacts, tasks and Drive
import: see [Google: tasks, contacts and Drive](#google-tasks-contacts-and-drive)), the account's
name and your sender name, and sign in once: *Sign in with Google / Microsoft* where the server offers it, else
the **password or app password** (tried before the account is saved; a sending login that fails
leaves the account added with *Send* off, and says why). The identity for the address is made (or
an existing one with that address is taken over). Most big providers no longer accept the normal
password for IMAP:

| Provider | Login |
|---|---|
| Gmail / Google Workspace | An [app password](https://myaccount.google.com/apppasswords) (needs [2-Step Verification](https://myaccount.google.com/signinoptions/twosv) on; the normal password is refused), or *Sign in with Google* |
| Outlook.com / Hotmail / Microsoft 365 | Only *Sign in with Microsoft* (OAuth); passwords are refused |
| iCloud | An app-specific password (appleid.apple.com → Sign-In and Security) |
| Yahoo | An app password (Account security → Generate app password) |
| Most hosting companies (One.com, Loopia, Binero, ...) | The mailbox password |

When signing in fails, the form says which part failed: the **username or password** (with the
username that was tried), the **server** (it could not be reached: the server name or the port is
wrong, or the server is down), or the **secure connection** (the encryption does not match the
port, or the server's certificate is not trusted). Servers differ in the username they want: the
full address, only the part before @, or an alias address. When a server refuses the full address
(`alice@example.com`), Rave tries once more with only the part before @ (`alice`) and keeps that
username when it works; the account's address stays `alice@example.com`. Never more than that one
extra attempt, as some servers lock an account after a few failed logins, and never at providers
that always take the full address (Gmail, Outlook, iCloud, Yahoo, AOL). *Test* on an account's card
does the same for a new password.

Options:

- **Also fetch its spam folder**: the source's spam folder (`\Junk`, or one with a common spam
  name: Spam, Junk, "Junk Email", Skräppost, Спам, ...) is fetched into Junk here.
- **Apply my filters**: with LMTP set up (below), fetched mail runs through your Sieve script like
  any incoming mail. Without LMTP, mail goes straight into Inbox (spam into Junk), and server-side
  filters do not run on it.
- **Existing mail**: *Only new mail* (the default: only mail that arrives from now on is fetched),
  *The last N days* (the inbox's mail of the last N days is fetched once, skipping what this
  mailbox already has, matched by Message-ID; what you want when moving from another fetching
  setup), or *The whole account* (every folder, see [Importing a whole Gmail
  account](#importing-a-whole-gmail-account) and [Importing a whole account from another
  server](#importing-a-whole-account-from-another-server); it is never preselected, and starts only
  after its estimate on the account's card).
- **Clean up at the source, keep N days**: see below. Off by default; 7 days is suggested.
- **Deliver to folder**: fetched mail goes into this folder here (e.g. "Work") instead of the
  Inbox, by IMAP APPEND; the folder is made if it is missing. Spam from the source still goes to
  Junk. With LMTP and *Apply my filters* on, your Sieve script decides where mail goes, like for
  any incoming mail, and the folder is not used; the card says which applies.

These can be changed later on the account's row; *Sign-in settings* in its ⋯ menu changes the name, server
and password (or signs in to Google / Microsoft again).

### JMAP accounts (Fastmail, Stalwart, Cyrus)

Some providers and servers speak JMAP (RFC 8620 and 8621) besides or instead of IMAP. **+ Add** →
*Other mail account (JMAP)*, type the address and press *Continue*; there is no lookup. Then:

- **Server**: the server's name (`mail.example.com`, filled in with the address's domain to start
  with) or its JMAP session URL. A name alone is asked at `https://<name>/.well-known/jmap`, which
  leads to the session resource (RFC 8620 2.2); a URL with a path is taken as the session
  resource itself. Fastmail: `api.fastmail.com`. When `/.well-known/jmap` sends Rave on to
  another host (`mail.example.com` to `api.example.com`), the login does not go along, so that a
  redirect cannot hand it to another server, and Rave says so (`FETCH_JMAP_OTHER_HOST`): enter
  that host, or its session URL, instead.
- **Sign in with**: an **API token** (at Fastmail, a new API token made under Settings → Privacy &
  Security → Manage API tokens, with access to *Email*, and to *Email submission* to send through
  it), sent as `Authorization: Bearer`; or the **password**, sent with the username (HTTP Basic).
  The sign-in is tried before the account is saved.
- **Why no "Sign in with Fastmail"**: Fastmail lets an app with a public https redirect address
  (as every Rave install has) use OAuth only after it registers with Fastmail by email, which
  gives one client id to one app; there is no way for an administrator to register a client of
  their own for their install, as with Google and Microsoft. Fastmail's own advice for an app
  just for yourself is an API token ([Fastmail for developers](https://www.fastmail.com/dev/),
  [API tokens](https://www.fastmail.com/help/articles/5254602856719)).

The session URL found is saved with the account; its server's name is the account's host. Like a
saved password, the token is only sent to that server, the way it was entered: pointing the account
at another server, or switching between token and password, asks for it again.

Everything else is as for an IMAP account: the ongoing fetch with its ledger, *Also fetch its spam
folder* (the mailbox with the role `junk`), *Existing mail*, *Deliver to folder*, filters, the
[Activity log](#activity-log), the per-account inbox and the dot colours, cleanup at the source,
*Delete at the source too*, sending read, starred and answered back and bringing them here,
reporting spam, and [importing the whole account](#importing-a-whole-account-from-another-server).
Moving a message at the source is one `Email/set` on its mailboxes (JMAP has no expunge), so a
JMAP account never needs MOVE or UIDPLUS; flags are its keywords (`$seen`, `$flagged`,
`$answered`).

- **Folders**: each mailbox is a folder named by its path (`Work/Projects`); the mailbox with the
  role `inbox` is the INBOX, and the roles `trash`, `junk`, `sent`, `archive`, `drafts` and `all`
  mark the folders as IMAP's special-use flags do.
- **How new mail is found**: the fetch code numbers messages as IMAP does, per folder. The first
  time Rave opens a mailbox it numbers every email there by arrival (Email/query, in pages); after
  that it asks only what changed since (Email/changes) and numbers new mail on. When the server can
  no longer say what changed (`cannotCalculateChanges`), Rave lists the mailbox again and compares.
  The numbers are kept per account (`jmap_mailboxes`, `jmap_uids`, V178) and forgotten when the
  account points at another server or username.
- **Push instead of IDLE**: while it waits, Rave keeps the server's EventSource open (RFC 8620
  7.3, with a ping every 30 seconds) and checks as soon as the server pushes a new Email state, as
  IDLE does for IMAP; it also checks every 5 minutes (`FETCH_POLL_MINUTES`; with `0`, the stream is
  opened anew every 25 minutes). A server without EventSource, or one whose stream fails, is
  checked on the timer only.
- **Bringing flags here** asks only for what changed: every change Rave sees to a mailbox's emails
  raises a number kept with its numbering, which stands in for IMAP's CONDSTORE.
- **Looking a message up by its Message-ID** (*Delete at the source too*, spam reports, sending
  flags back after the message moved at the source) uses Email/query's `header` filter and the
  Message-IDs Rave noted when it read the messages; the latter also finds them on a server that
  searches no headers (Stalwart's default search index has none) and after a move at the source,
  as JMAP keeps an email's id in every mailbox.
- **Sending**: through the JMAP server itself when it offers sending (`urn:ietf:params:jmap:submission`
  in its session), with *Send* on the card or *Send through* → *A connected account* → *The
  account's own server (JMAP)*. See [Sending through a JMAP account](#sending-through-a-jmap-account).
- **Limits**: as for IMAP, messages over `FETCH_MAX_MESSAGE_MB` are not downloaded, and a JSON
  answer of the server may be at most 16 MiB. Every URL the server names (its API, downloads) is
  checked like the one typed: https only (plain http only with `FETCH_ALLOW_PLAIN_IMAP`, for test
  servers), port 443 or one in `FETCH_ALLOWED_PORTS`, no address on a private network unless
  `FETCH_ALLOW_PRIVATE_HOSTS=true` (names are checked as they resolve), never a cloud metadata
  address, at most 5 redirects. `TLS_CA_CERT_PATH` is trusted as for IMAP.

### Removing an account

*Remove* in the row's ⋯ menu asks what to do with the account's addresses (keep them as addresses of your
mailbox, or delete them; the default identity is always kept) and with its Google calendar (keep
showing it, or disconnect it). It lists the addresses that send through the account and stay, with
*Choose another route* for each: unless one is chosen they lose their route, which means this
server's SMTP, or *cannot send yet* on a server without one (no `SMTP_HOST`). The answer of
`DELETE /api/fetch-accounts/{id}` names them (`unrouted`). Mail already fetched stays in the
mailbox; only the account, its fetch state, its ledger and its [Activity log](#activity-log) entries are removed.

The password, or the OAuth refresh token, is stored AES-256-GCM encrypted with a key derived (HKDF)
from `DATA_DIR/fetch_account.key` for this purpose alone, bound to the user and the account, and is
never sent back to the browser. A saved password is only used for the server and login it was
entered for: change the server, port, security or username and it must be typed again.

### How fetching works

- For each fetched folder (INBOX, and the spam folder if chosen), a server task keeps an IMAP IDLE
  connection to the source. It also checks every 5 minutes, in case IDLE misses something or the
  server has no IDLE; `FETCH_POLL_MINUTES` changes that (for example `30` for a server that limits
  how often a client may connect, or `0` for no such check while IDLE works; servers without IDLE
  are then still checked every 5 minutes). IDLE is renewed every 25 minutes at the latest whatever
  the setting, so the source does not drop the connection for idling. Dropped connections are
  retried with backoff (5 s up to 10 min). A rejected login waits 30 minutes, so the provider does
  not lock the account.
- What has been fetched is kept in a ledger: account, remote folder and UID, Message-ID, size and
  time. The row is written as `pending` before the message is delivered and gets its result after;
  after a crash in between, the next run looks for the message here (Rave's cache, then the mail
  server) and records it as already here instead of delivering it again. The database commits
  durably (`synchronous=FULL`), so a recorded delivery survives a power cut. A message whose Message-ID is already in the ledger is never fetched again. Mail without a
  Message-ID is matched on a hash of Date, From, Subject and size. This also covers a source that
  renumbers its folder (a changed UIDVALIDITY) and the copy that comes back into the source's spam
  folder after you report a message.
- The other server is not trusted. The IMAP library (async-imap, vendored with a small patch, see
  `backend/vendor/async-imap/RAVE-PATCH.md`) refuses an answer that would need more buffer than
  the command allows (4 MiB, or the message limit for a message body) before reserving it, every
  byte is also counted against the command's budget before the library reads it, metadata commands time out after 30 seconds, searches in folders with more than 50 000 messages run over windows of at most 50 000 messages (by UID, or between the UIDs of every 50 000th message where the UIDs are far apart; a server answers a search on one line, which for a folder with hundreds of thousands of matches would be over the limit), and a command that fails or
  is cut short drops the connection (fetching reconnects). At most `FETCH_MAX_PARALLEL_DOWNLOADS`
  message bodies are in memory at once on the whole server.
- Messages over `FETCH_MAX_MESSAGE_MB` (50) are not downloaded. They stay at the source, are
  recorded as too large (not tried again, never cleaned up) and counted under the account as
  not delivered.
- With [spam scanning](#spam-scanning-with-rspamd) on, inbox mail is scanned just before it is
  delivered and gets Rspamd's verdict in `X-Rave-Spam` and `X-Rave-Spam-Score` at the very top.
- Each message gets a header added at the top, `X-Rave-Fetched-From: <account name>`, which
  filters can use, and right below it `X-Rave-Fetch-Token: <random value>`, kept with the
  account's fetch record. Headers added above the others do not break DKIM. Together they tell
  the [sender check](privacy-security.md#sender-check) that the authentication results below them were
  written by the account's own server (Gmail, Outlook.com, ...) when the mail reached it there; a
  sender who writes the first line into their own mail cannot know the token.
- Settings → Server → Status shows each account's last check, its last error and today's count.
  *Fetch now* runs a fetch at once. What each run did is in the [Activity log](#activity-log).
- Lasting problems also show above the mail list, each with *Details* (the account's card, or
  Status) and gone by itself when fixed:
  - an account whose sign-in failed (an expired or revoked Google/Microsoft sign-in, a changed
    password);
  - an account that has not been fetched for over 6 hours for another reason (the server
    unreachable, a certificate, timeouts);
  - mail fetched from an account that could not be delivered here in the last two weeks (a full
    mailbox, a message too large), until you dismiss it on that device (it comes back with the next
    one);
  - your own mailbox's connection failing for over 5 minutes, when no new mail arrives at all.
- While you have an enabled account, the server keeps your own IMAP login (with
  `BACKGROUND_WATCH`, the default; encrypted under `DATA_DIR`, as for push notifications) and
  watches your mailbox, also when no Rave window is open and after the session timeout. Without
  LMTP, fetched mail is stored with that login, so fetching goes on. With LMTP or without, each
  delivery wakes Rave's sync, so fetched mail shows in the folder counts, search, push
  notifications, webhooks and AI agents' results within seconds, not only once you open Rave.
  Signing out of your last session deletes the login; turning off or removing your last account
  lets it go after the session timeout without a Rave window, as without accounts.

### Activity log

Settings → Server → **Activity** is one log of what Rave did with your connected accounts: each
fetch (automatic, *Fetch now*, a backfill after changing *Fetch mail from the last …*, an import
of the whole account), cleanup at the source, deletions passed on with *Delete at the source too*,
read, starred and answered sent back to the source or brought here from it, imported mail removed at the source, and messages moved by reporting spam or not spam. Every user
sees only their own activity.

- Each entry shows what started it (automatically, by you, on schedule, a retry, a resumed job, a
  message you moved, a changed setting) apart from the job itself, the counts (delivered, already
  here, not delivered, too large; moved, kept), the settings in effect at the time, and how it
  ended. A job cut short (a dropped connection, a restart, the account's settings changed while it
  ran) keeps the batches it finished and says *Interrupted*; a failed deletion at the source is an
  entry of its own with the time it is tried again. *Clean up now* goes on if you close the page
  while it moves mail.
- Changes made at the source can be opened to list the messages: folder, subject, sender, date and
  Message-ID, never the text. A move is *Moved* only when the other server confirmed it; a batch
  cut off on the way by a dropped connection is *Not confirmed*, one the server refused is *Not
  moved* (and not counted as a change at the source), and a message already gone there is listed
  as such, not as moved. A preview of a cleanup is never logged.
- Automatic checks that find nothing are folded into one entry per account, folder and hour, with
  the number of checks and the first and last time. They are hidden unless *Show quiet checks* is
  on. A repeated error is one entry with the number of attempts and the next try, also when a
  retry got in between (a server that lets Rave in and fails right after is one failure and one
  retry entry, each counting the rounds); after a day of the same error a new entry starts, so a
  long outage shows again near its end. An error of a job you started is not counted into the
  automatic ones. A spam report the other server keeps refusing is one entry, not one a minute.
- A dropped connection (reset, lost, the server not answering in time) that the next try picks up
  again within five minutes is one neutral *Reconnected* entry, the retry, with the error it
  recovered from in its details: servers such as Gmail reset idle connections now and then; when it
  keeps happening the entry counts the reconnects. Only
  when the retry fails too, or comes later, is it shown as *Failed*. A rejected login or another
  error is shown as *Failed* at once.
- Filter by account, kind of job, result, dates, *Changes at source* only, or search the summaries
  and the listed messages by subject or sender. The filters are part of the page's address, so a
  filtered log can be bookmarked or linked; *Activity* next to an account under Settings → Server →
  Status and on its card under Settings → Accounts opens it filtered to that account.
- Entries are kept for 14 days; *Keep activity for* on the same page sets 7 to 365 days. Removing
  old entries never changes what is fetched, cleaned up or mirrored, and removing an account
  removes its entries.

### Delivery: LMTP (recommended) or IMAP APPEND

With `LMTP_HOST` set, Rave hands fetched mail to the mail server over LMTP. A full mailbox (also
Dovecot's `552 5.2.2` with `quota_full_tempfail = no`) is temporary: fetching waits and tries
again. A sender the server will not take (from the message's own Return-Path) is tried once more
as the null sender `<>`. A refused recipient (e.g. `550 5.1.1` for a wrong `LMTP_RECIPIENT`) stops fetching
with an error on the account, and nothing is recorded, so no mail is lost once it is fixed. A
message refused for itself after DATA stays at the source and is listed as not delivered, with the
server's reply. Dovecot then delivers
it exactly like mail that arrived by SMTP: your active Sieve script, quota, `duplicate` checks and
push notifications all apply. Remote spam is still put straight into Junk (with APPEND) whenever
Rave has your login, so your filters do not pull it back into the Inbox. The arrival time here,
which the message list sorts by, is when Rave delivered it (LMTP carries no other): new mail is
fetched within minutes, but older mail fetched later is listed at the time it was fetched, or by
its *Date* header when that is more than five days earlier (see
[Mail](mail.md#reading-and-writing)).

Without LMTP, Rave uses IMAP APPEND into INBOX (or Junk). It keeps the original arrival time
(INTERNALDATE) and the `\Seen`, `\Flagged` and `\Answered` flags. Server-side Sieve scripts do
not run on it. Rave's own filter rules do, when they are kept in Rave (no `SIEVE_SCRIPT`): also
the ones Rave pushes to the server's Sieve (such as *Marked as spam*), which Rave then runs itself
for fetched mail stored this way, unless the account has *Apply my filters* off.

#### Read, starred and answered over LMTP

LMTP has no way to pass flags, so Rave puts them in a header at the top of the message,
`X-Rave-Flags: seen flagged answered` (only those the message has at the source), and a Sieve
script the mail server runs **before** the user's own (`sieve_before`) turns them into flags. The
user's `fileinto` and keep store them, so mail you had already read arrives read, in whatever
folder your filters put it. Rave removes any `X-Rave-Flags` the message already carried before it
adds its own, so a sender cannot have their mail arrive read. The Docker stack and the LXC install
set this up. On your own Dovecot, add:

```
# dovecot.conf (Dovecot 2.4)
sieve_script rave_flags {
  type = before
  driver = file
  path = /etc/dovecot/sieve/rave-flags.sieve
}
```

```
# /etc/dovecot/sieve/rave-flags.sieve
require "imap4flags";
if header :contains "X-Rave-Flags" "seen" { addflag "\\Seen"; }
if header :contains "X-Rave-Flags" "flagged" { addflag "\\Flagged"; }
if header :contains "X-Rave-Flags" "answered" { addflag "\\Answered"; }
```

Compile it once with `sievec /etc/dovecot/sieve/rave-flags.sieve` (Dovecot cannot write the
compiled file next to it while delivering) and reload Dovecot. Notes:

- Without the script, fetched mail delivered over LMTP arrives unread and unstarred (the header
  stays in the message and does nothing else).
- Only Rave should deliver to this LMTP listener, or the server that does must remove
  `X-Rave-Flags` from incoming mail: otherwise a sender could add the header to their own mail.
- A user script that uses `setflag` replaces the flags it was handed; Rave's filter editor writes
  `addflag`, which keeps them.
- Checked with Dovecot 2.4.5: flags added by the before script are kept by the user script's
  `fileinto` (also with its own `addflag`), explicit `keep` and implicit keep, and with no user
  script at all.
- The Proxmox/LXC install and the Docker stack get the script with their updates:
  `rave-admin update` adds it to an existing install's Dovecot configuration (leaving the rest of
  it alone) and `./rave-stack update` brings the stack's new `dovecot/` files and restarts Dovecot.
  Updated another way, the LXC install gets it by running `install.sh` again (it rewrites the
  Dovecot configuration) and the stack with the release's `dovecot/` files and a restart of the
  dovecot container.

#### Dovecot 2.4: an LMTP listener for Rave

```
# conf.d/20-lmtp.conf (or wherever service lmtp is set)
service lmtp {
  unix_listener lmtp {
  }
  # Reachable from Rave only: listen on the address Rave connects to, and
  # allow port 24 from the Rave host alone in the firewall (LMTP has no login).
  inet_listener lmtp {
    listen = 192.0.2.10
    port = 24
  }
}

protocol lmtp {
  mail_plugins {
    sieve = yes
  }
  # LMTP looks the recipient up in the userdb (no password). If people sign in
  # to Rave with user@domain but the userdb knows "user", drop the domain:
  auth_username_format = %{user | username | lower}
}
```

LMTP needs a **userdb** that can look up the recipient. `userdb passwd` (system users), SQL and
LDAP all work. `passdb`-only setups such as PAM alone need a userdb next to them:

```
userdb passwd {
}
```

Firewall example (nftables, Rave on 192.0.2.20):

```
tcp dport 24 ip saddr 192.0.2.20 accept
tcp dport 24 drop
```

In Rave's `.env`:

```
LMTP_HOST=mail.example.com
LMTP_PORT=24
# The recipient Rave gives LMTP; {login} is the user's Rave/IMAP login,
# {local} the part before the @ (e.g. {local}@example.com).
LMTP_RECIPIENT={login}
```

Only the **active** Sieve script runs on delivery (`~/.dovecot.sieve`, set with
`doveadm sieve activate -u USER NAME` or any ManageSieve client). With `SIEVE_SCRIPT=active`, Rave's
filter editor edits that script. If no script is active, Rave creates and activates `rav-filters`
on the first save. With `SIEVE_SCRIPT=<name>`, Rave edits that script and never activates it. So
activate it yourself if delivered mail should be filtered by it.

### Cleanup at the source

With **Clean up at the source** on, mail older than N days is moved to the other account's trash
once a day. To mirror your deletions here on the next run instead, whatever the age, see [Delete
at the source too](#delete-at-the-source-too). The first run is a day after the setting is saved, which leaves time to press
*Preview cleanup*. *Clean up now* runs it at once.

- Rave looks at the source's All Mail folder when it has one (`\All`, Gmail), else INBOX and the
  `\Sent` folder.
- A message is moved only when Rave knows it reached this server and its copy here is accounted
  for:
  - the ledger says Rave delivered it (and its size matches), **and** either the copy is still
    here (same Message-ID, sender, Date and about the same size, in any folder, Trash included)
    or you deleted it here on purpose: deleted for good in Rave (*Delete forever*, emptying the
    Trash, deleting a folder), or it went from the Trash here (emptied or expired by the server or
    another mail program, or by [Empty Trash and Junk automatically](mail.md#reading-and-writing)).
    Rave records those deletions for fetched mail (V071). Mail that went from Junk here (expired
    by that setting, or deleted by another mail program) is not a deliberate deletion: a message
    wrongly taken for spam never takes its original at the source with it. Or, when the
    ledger does not have it,
  - the mailbox here has a copy with the same Message-ID, **and** the same sender, the same Date
    and about the same size. Mail you sent yourself counts only with its copy in Sent here. A
    Message-ID alone proves nothing: anyone who has received your mail can send you a message with
    the same ID, and that must not get your real mail at the source thrown away. Your own mail
    includes every address you send as at the source: anything in its Sent folder needs a copy in
    Sent here, and in Gmail's All Mail the senders of the latest 2,000 messages in its Sent folder
    count as yours.
  Rave checks its own cache of all folders first, then searches the mail server (and reads the
  headers) for folders whose cache is still incomplete.
- Mail that Rave fetched but that was never delivered here (refused by the server here, or too
  large) stays at the source and is listed as "kept: not delivered", with the reason.
- Mail that Rave delivered but whose copy here is gone without a deliberate deletion stays at the
  source and is listed as "kept: missing here": a bug, a restored backup or a wiped cache must not
  cost the copy at the source. Mail without a Message-ID cannot be looked up here, so it always
  stays. Mail deleted outside the Trash by another mail program (Rave's sync sees it vanish) is
  listed as "kept: deleted elsewhere": Rave cannot tell that from a mistake. Delete it in Rave,
  or from the Trash, to let cleanup take the source copy.
- Everything else stays, and the preview lists it as "kept: not on this server". Examples are mail
  you wrote in the provider's web mail, or mail from before you fetched it here.
- Messages go to the folder marked `\Trash`, or to the one you picked as the trash when the
  server marks none (see [the trash folder](#the-trash-folder-at-the-source) below). Mail at the
  source is never expunged outright: an account without a trash folder gets nothing cleaned up,
  and the preview says so. Every run moves at most 2,000 messages; the rest wait for the next run.
  A folder whose UIDVALIDITY changed between the preview and the move is left for the next run.
- **How a message is moved** (also for the deletions mirrored, removing imported mail and spam
  reports below): with `UID MOVE` when the server offers MOVE; else, when it offers UIDPLUS, with
  `UID COPY` to the trash, `\Deleted` on the original and `UID EXPUNGE` of exactly those UIDs. A
  server with neither gets nothing moved: that would need a plain `EXPUNGE`, which also removes
  every other message marked `\Deleted` in the folder (Thunderbird and Outlook leave such
  messages behind when set to mark rather than move). The preview says so. The copy-then-expunge
  way is not atomic: cut off after the copy, the original stays and the next run copies it again
  (a duplicate in the trash, never a loss); cut off after `\Deleted`, the original stays marked
  until the next run expunges it by UID.
- **Gmail**: deleting a message from INBOX over IMAP only removes the Inbox label; the message
  stays in All Mail. So Rave moves it from `[Gmail]/All Mail` to the `\Trash` folder
  (`[Gmail]/Trash`, translated in localised Gmail). That removes all labels, and Gmail deletes the
  message for good after 30 days. Spam and Trash are not part of All Mail and are left alone.
- **Sent copies**: Gmail and Outlook keep a copy of everything sent through them, also when you
  send through them from Rave (below). Rave saves its own copy in Sent here with the same
  Message-ID, so cleanup recognises those copies as present here.

- **Imported mail is never cleaned up.** Mail that *Import the whole account*
  ([Gmail](#importing-a-whole-gmail-account), [other servers](#importing-a-whole-account-from-another-server)) brought (or looked at and found here) is listed as
  "kept: brought by an import": its ledger result `import` is not a delivered one, and the
  copy-here rule leaves out every Message-ID an import has. Removing the archive at Gmail after an
  import is a separate, confirmed action: [Remove imported mail at the
  source](#remove-imported-mail-at-the-source). Mail the ongoing fetch delivered is cleaned up as
  before.

#### The trash folder at the source

Rave only ever moves mail at the source to the folder the server marks as its trash (the IMAP
special use `\Trash`, RFC 6154). Some servers mark none (older Dovecot or Courier setups, many
small hosts): then cleanup, *Delete at the source too* and removing imported mail move nothing,
and the account's card says so. For such an account the card offers *Choose trash folder*:

- Rave lists the account's folders, the likely trash folders first: names such as *Trash*,
  *INBOX.Trash*, *Deleted Items*, *Deleted Messages*, *Bin*, *Papierkorb*, *Corbeille*,
  *Papelera*, *Cestino*, *Prullenbak*, *Papperskorgen*, *Roskakori*, *Papirkurv* and *Lixeira*.
  INBOX and folders the server marks for something else (Sent, Drafts, Junk, Archive, All Mail)
  are never offered.
- You pick one and confirm in Rave's dialog, which says that mail removed at the source will be
  moved to that folder. It is never deleted outright there: it stays in that folder until it is
  emptied at the source (by you, or by the provider's own rules).
- The choice is stored with the account. Every run checks that the folder is still listed at the
  source; when it is gone, nothing is moved and the card says *the folder picked as the trash is
  gone* until you pick another one (or *Forget* the choice). Nothing waiting is lost: mirrored
  deletions wait as they do without a trash.
- When the server marks a folder `\Trash` (also one it starts marking later), that folder is
  used and the choice is not offered.
- Pointing the account at another server or user name forgets the choice, as the folder belongs to
  the old account.

#### Delete at the source too

Cleanup goes by age. To have what you delete here go at the source right away, turn on **Delete
at the source what I delete here** next to *Clean up at the source* (on its own or with cleanup).
It is off for every account until you turn it on, also for accounts added after this version:
deleting at the source is not something to find out about afterwards.

- **What counts**: a fetched message you delete for good here: *Delete forever*, emptying the
  Trash, deleting a folder, or gone from the Trash here (emptied or expired by the server or
  another mail program, or by *Empty Trash and Junk automatically*), with no copy of it left here.
  Mail that went from Junk here, also by that setting, never counts. Only deletions from when you turned it on
  count; mail deleted before stays at the source, as it did. Mail that was already in the Trash
  here when you turned it on stays at the source too, also when the Trash is emptied later: it
  was put there before you chose this (Rave notes those messages when the setting is saved, from
  its cache; when the Trash is not fully loaded yet, every fetched message without a copy outside
  the Trash is noted).
- **Also when I move it to the Trash here** (an extra choice, off by default): a fetched message
  whose every copy here is in the Trash goes too, if it was moved there after you turned this
  choice on; what was in the Trash before stays. Moved back out of the Trash before the next run,
  it stays at the source.
- **Which copies count**: a copy is looked for by its Message-ID, but a copy that is another
  connected account's does not keep a message at the source. That is a copy in Sent whose sender
  is one of another connected account's addresses (its login or an address of its own under
  Addresses), as when you send from one connected account to another through Rave, and the copy
  another account fetched into its own inbox when the mail went to both. A Sent copy is only
  taken for the other account's when this account fetched the message as new mail from its inbox
  (or spam folder): one it found here already, or fetched from its Sent folder or All Mail, may be
  mail this account sent as that address (a "send mail as" alias Rave does not know). Every other
  copy keeps it: one you moved to another folder, mail the account sent to itself (at Gmail the
  sent and the received message are one), a copy in Sent from an address Rave cannot tie to
  another account, or one in the inbox whose account is not known yet. Each message kept this way is
  logged at debug level with the folder of the copy that keeps it
  (`RUST_LOG=info,rave_db::fetch_accounts=debug,rave_fetch::mirror=debug`).
- **When**: on the account's next fetch run, which is at most about 5 minutes away
  (`FETCH_POLL_MINUTES`; with `0`, at the next new mail at the source), also *Fetch now*, whatever
  the message's age. At most 200 messages per run; the rest follow in the next runs. When the other
  server fails, Rave tries again after 5 minutes, then waits longer each time up to 6 hours;
  fetching goes on meanwhile.
- **Where it goes**: as with cleanup, to the folder marked `\Trash`, or the one picked as the
  trash (Gmail: moved from All Mail, so every label goes and Gmail deletes it for good after 30
  days), moved as described above. It is never expunged outright: an account without a trash
  folder (none marked, none picked, or the picked one gone), or a server with neither MOVE nor
  UIDPLUS, gets nothing deleted at the source. The account's card says why, and the deletions
  wait (they go once the account has a trash folder).
- **Another server or login**: changing the account's server or user name ends deleting at the
  source for everything fetched before. Those messages belong to the old account; Rave does not
  look for them by Message-ID on the new one.
- **Which message**: only mail this account's ongoing fetch delivered here (the ledger), looked up
  at the source by its Message-ID in All Mail when the account has one, else in the folder it was
  fetched from. The message found must be the same one: the same sender, Date and about the same
  size as the deleted copy (or the copy in the Trash), and the size noted when it was fetched.
  Another message with that Message-ID stays where it is. One message is moved, never more: the
  very one fetched (same folder, UID and UIDVALIDITY as noted then) when it is still there, else
  the only match; when several messages at the source match and none of them is that one (a
  copied Message-ID with the same sender, Date and size), all of them stay and the preview says
  so. Mail without a Message-ID cannot be found again and stays. A message already gone at the
  source needs nothing, which is also how a run after a dropped connection skips a move the
  server made but could not confirm.
- **Imported mail is never deleted this way**, as with cleanup: its ledger rows are left out.
- **Done once**: each message is handled once (moved, already gone, or another message at the
  source). **Restoring it here afterwards does not restore it at the source**: it is in the source's
  trash, where you can restore it yourself (in Gmail within 30 days).
- *Preview deletions at the source* (or *Preview cleanup* with cleanup on) lists what goes on the
  next run and why: deleted for good, or in the Trash; and how many are already gone at the source.

#### Send read, starred and answered back

Rave fetches into its own mailbox; it does not mirror the other account. To keep the account
itself up to date with what you do here (for its phone app, or webmail you still open now and
then), turn on **Send read, starred and answered back to …** below *Delete at the source what I
delete here*. It is off for every account until you turn it on. On its own it works one way:
what you change at the source (read on the phone, starred in Gmail) comes here only with the
option below it, [Bring read, starred and answered here](#bring-read-starred-and-answered-here).
To have the same state on every device without either, point your other mail apps at Rave instead
(see [Other mail apps (IMAPS)](docker.md#other-mail-apps-imaps)): then there is one mailbox.

- **What goes**: read and unread, starred and unstarred (`\Flagged`, which Gmail shows as starred),
  and answered (`\Answered`, only ever set at the source, never taken away), for mail this
  account's ongoing fetch delivered here (or found here already). Every way of changing them here
  counts: Rave on the web or the Android app, a bulk change, a filter, an AI agent, or another mail
  app connected to Rave's mailbox. Only the net change goes: marked read and then unread again
  before the next run sends nothing. A message already in that state at the source is left as it is.
- **From when**: only changes from when you turned it on. Rave takes the state of every fetched
  message here at that moment as the starting point, so old mail you read here long ago stays as
  it is at the source; turning it off and on again starts over. Mail fetched afterwards arrives
  with its state at the source, and what you add here (read, starred, answered, also by a filter
  before the next run) goes back. A flag it came with that the mail server here did not keep (over
  LMTP without the [Sieve script above](#read-starred-and-answered-over-lmtp)) is never taken away
  at the source: that is no change of yours.
- **Which copies**: the state here is that of the message's copies outside Sent and the shared
  mailboxes you are a member of (a flag counts when any copy has it; a team mailbox's copy of the
  same mail is the team's). A message with no copy here (deleted, or in a folder Rave has not loaded yet)
  is left until it has one.
- **Which message**: the one fetched, in the folder it was fetched from (same UID and UIDVALIDITY,
  and the same Message-ID). If it is no longer there (archived or moved at the source), it is
  looked up by its Message-ID and size in All Mail when the account has one (Gmail: a message has
  the same read and starred state under every label), else in the folder it was fetched from.
  None found, or more than one, and nothing is sent for it until it changes here again; the
  Activity log lists it as *Already gone* or *Several matches*. Mail without a Message-ID cannot
  be found again and is left out.
- **Imported mail is never changed this way**: its ledger rows are left out, as with cleanup.
  Changing the account's server or user name ends it for everything fetched before.
- **When**: after each fetch run (at most about 5 minutes away, also *Fetch now*), at most 500
  messages a run, the rest in the next runs, with `UID STORE` per folder and flag. A run looks only
  at mail whose copy here was added, changed, moved or removed since it was last looked at. Sending again is
  harmless, so a run cut off is simply done again. When the other server fails, Rave tries again
  after 5 minutes, then waits longer each time up to 6 hours; fetching goes on meanwhile.
- **Refused changes**: when the other server refuses the change in a folder (a read-only or shared
  folder, missing permission, a full mailbox), the change stays unsent and is tried again after
  the same wait, while the other folders still go. A server that only limits Rave for now
  (throttling, Gmail's limits) is waited out the same way and never counts as a refusal. After
  three refusals in a row Rave stops sending changes to that folder: the account's card names it
  (*The account's server refused these changes in …*), and changes to mail there are listed as
  refused without asking the server again. Turn the option off and on again to try that folder
  once more; changing the account's server or user name starts over too.
- **Activity log**: each run that had something to send is an entry (*Read and starred at source*)
  with each change listed per message: *Marked read*, *Marked unread*, *Starred*, *Unstarred*,
  *Marked answered*, or *Refused by the server*, and the folders given up in that run.

#### Bring read, starred and answered here

The other way: **Bring read, starred and answered changed at … here**, right below *Send read,
starred and answered back to …*, is a setting of its own per account, off until you turn it on.
With it, what is marked read or unread, starred or unstarred, or answered at the source (the
account's phone app, its webmail) is set on the message here too after each fetch run, so you can
keep using the source and Rave side by side. Turn both on to keep them in step; either alone is
fine too.

- **What comes**: read and unread, starred and unstarred, and answered (only ever set here, never
  taken away), for mail this account's ongoing fetch delivered here (or found here already), on
  every copy of the message here outside Sent and the shared mailboxes, wherever you moved it.
  Rave sets it through the mail server here, so other mail apps connected to Rave's mailbox see it
  too. Imported mail is never changed this way, and mail deleted at the source stays here.
- **Mail not here yet**: a change to mail fetched within the last hour that Rave has not cached
  yet (it was just delivered, or filed into a folder Rave has not loaded) comes once it is here;
  on a server with CONDSTORE Rave asks for it again until then. Mail fetched earlier with no copy
  here is left.
- **Refused here**: a folder here whose mail server refuses the change (a read-only folder, missing
  permission, a full mailbox) is left as it is and listed as *Refused by the server*; the other
  folders still go, and the run does not wait.
- **From when**: only changes made at the source from when you turn it on (turning it off and on
  again starts over). What changed there since a message was fetched comes along with its next
  change there.
- **Changed on both sides**: per flag, what changed at the source since Rave last saw it there is
  set here. If you changed the same flag here too and that change has not been sent back yet (with
  *Send read, starred and answered back* on), your change here wins and goes to the source right
  after: the other server does not say when a flag was changed, so Rave cannot tell which came
  last. A change brought here is never sent back, and Rave's own change at the source is never
  brought here again.
- **How Rave finds the changes**: on a server with CONDSTORE (Gmail, Fastmail, iCloud, most
  Dovecot servers) Rave asks only for what changed since the last run, which costs next to nothing
  when nothing did; on Gmail it looks in All Mail, so mail you archived there counts too. On a
  server without it (Outlook.com and Exchange) Rave reads the state of the 200 newest messages
  fetched in the last 30 days, at most every 15 minutes (and on *Fetch now*); the first time it
  only takes that state as the starting point.
- **When**: after each fetch run, at most 500 messages a run, the rest in the next runs. Rave needs
  your login here to set them (the background watch's, or that of an open session); without one
  it waits, and nothing is missed. When a server fails, Rave tries again after 5 minutes, then
  waits longer each time up to 6 hours; fetching goes on meanwhile. More than 10 000 changes at
  once (a mass change at the source, an account offline for months) are not walked: Rave starts
  over from then and the Activity log says so.
- **Activity log**: each run that changed something here is an entry (*Read and starred from
  source*) with each change listed per message, and how many were kept as they are here, have
  no copy here or were refused here. These entries are not part of *Changes at source*.

### Importing a whole Gmail account

*The whole account* (when adding a Gmail account, or *Import the whole account…* on a Gmail
account's card) copies everything in the account here once, in the background, next to the
ongoing fetch of new mail.

**What happens**

- Before it starts, the card shows what it would take: the number of messages in All Mail, their
  size (each message's size added up, asked for alone so nothing is downloaded; over 200,000
  messages, estimated from a sample spread over all of them; never more than what Gmail says the
  account uses), the days it needs at the daily limit, what Gmail says the
  account uses (that figure includes Drive and Photos), and the free room in your mailbox here
  when it has a quota. Mail and its search index take about twice the mail's size here at first
  (the body cache drops old bodies once they are indexed); the card warns when that is more than
  the free room. Nothing starts until you press *Start import*.
- Rave reads Gmail's **All Mail** (found by its `\All` mark, so the localised name, e.g.
  `[Gmail]/Alla mail`, works), where every message is once whatever its labels. Spam and Trash are
  not in All Mail and are not imported.
- Where it goes: mail with the Inbox label to the **Inbox** (or the account's *Deliver to folder*,
  see below), sent mail to **Sent** (mail that is both, to the Inbox), everything else to **Archive** (made if missing). Mail Gmail filed under an
  inbox category (Promotions, Social, Updates, Forums) goes to Archive with the category as a tag,
  so the Inbox here does not get years of newsletters. **Drafts** are skipped and counted.
- **Labels become tags** (stored as IMAP keywords, so other mail programs see them too; nested
  labels keep their full name, `Work/Clients`). Tags are made as labels turn up. When the folders
  here take no new keywords (no `\*` in PERMANENTFLAGS) the card says so. Read, starred and
  answered carry over, and so does the original arrival time.
- Every imported message gets three headers at the top: `X-Gmail-Labels:` (its labels, as in
  Google Takeout), `X-GM-MSGID:` and `X-GM-THRID:` (Gmail's message and conversation ids). They
  keep the labels with the message (Dovecot's Maildir keeps only 26 keywords per folder in file
  names) and let tags, folders or threads be rebuilt later without downloading again.
- Written with IMAP APPEND and your own login, not LMTP: your Sieve filters, vacation reply and
  Rave's rules do not run on old mail. Nothing changes in Gmail: All Mail is opened read-only and
  messages are read without marking them read.
- **Quiet**: imported mail is not new mail. There are no notifications or push messages for it,
  no rules, no vacation replies, and old invitations are not taken up as invitations; the mail
  list refreshes at most every 30 seconds while it fills. While the search indexer has a large
  backlog (over 5,000 messages) the import waits for it.
- **Nothing twice**: a message is skipped when Rave already has it: imported before (by Gmail's
  message id, which survives label changes), delivered by the ongoing fetch of any of your
  accounts (Gmail often holds POP copies of a work account), imported from another account, or
  with a matching copy here (same Message-ID, sender, Date and about the same size; your own mail
  must have its copy in Sent). Mail you deleted here on purpose earlier is not imported again.
- Newest first, then once more for mail filed in Gmail while it ran. **Stop** keeps what was
  imported; **Resume** goes on where it stood, also after a restart of the server. *Import again*
  after it is done looks through All Mail once more and imports only what is new.
- A message that cannot be read or stored (one Gmail sends in a form Rave cannot parse, one the
  server here refuses) is tried a few times, then listed as failed with the reason, and the import
  goes on. A message whose labels cannot be read is imported with only Inbox, Sent, Draft and
  Starred known.
- One import at a time per user. It needs your login here, so the server keeps it while the
  import runs (as for fetching without LMTP); signed out everywhere, it waits.

**Time and limits**

- Gmail allows about **2.5 GB of IMAP downloads a day per account**, for all mail programs
  together; more locks the account's IMAP for up to a day (your phone too). Rave counts what it
  downloads from the account (import and ongoing fetch) over the last 24 hours and pauses at
  `FETCH_IMPORT_DAILY_MB` (default 2048 MB), going on when the oldest downloads leave the window.
  A 10 GB account takes about five days. The card shows the progress, why it waits and until when,
  and what was downloaded in the last 24 hours.
- When Gmail limits the account anyway (`[ALERT]`, `[THROTTLED]`, `OVERQUOTA`), the import waits
  an hour, then two, up to twelve. With *Sign in with Google* the session is renewed every 50
  minutes (the access token lasts an hour); a sign-in Google no longer accepts shows *Sign in to
  the account again* on the card.
- Messages over `FETCH_MAX_MESSAGE_MB` are listed as too large and stay in Gmail.
- A mailbox here that runs full stops the import with that reason; *Resume* after making room.

**What is not imported**: chats, drafts, snoozes, the Important marker, label colours (not
available over IMAP), Gmail's filters, inbox categories as such (they become tags on mail in
Archive), and anything changed in Gmail after a message was imported. Other providers are
imported folder by folder: see the next section.

**Summary**: when it is done the card lists what was imported, what was here already, drafts
skipped, mail too large, and failures with the latest reasons.

### Importing a whole account from another server

For every other IMAP server (Outlook / Microsoft 365, Yahoo, iCloud, Fastmail, Proton Mail
Bridge, Dovecot, your hosting provider) *The whole account* imports the account **folder by
folder** ([#97](https://github.com/henrikekblad/rave/issues/97)). It works like the
Gmail import above (background job, Stop and Resume, the daily download budget, quiet import, the
progress and summary on the card, nothing twice); what differs:

- **The folders.** Before it starts, the card lists the account's folders with their number of
  messages and the folder each goes to here, each with a tick box:
  - the inbox goes to the **Inbox**, or to the account's *Deliver to folder* when it has one (made
    when missing; with LMTP and *Apply my filters* on, the Inbox as before)
    ([#158](https://github.com/henrikekblad/rave/issues/158)); **Sent**, **Archive**, **Junk** and **Trash** go to the folders
    here with the same use, found by their SPECIAL-USE mark (`\Sent`, `\Archive`, ...) or, on servers
    without it, by a well-known name (`Sent Items`, `Deleted Messages`, `INBOX.Junk`, `Skickat`, ...);
  - every other folder goes to a folder of the **same name** here, made when it is missing, with
    its hierarchy (`Work/Clients`) and its name as it is (`Räkningar`). Servers that keep every
    folder under the inbox (`INBOX.Work`, cPanel and Courier) get their folders at the top here
    (unless the account also has a `Work` at the top: then `INBOX/Work` stays a folder of its own); a
    folder under a special one goes under that one's folder here (`Sent Items/2019` → `Sent/2019`);
  - **Trash and Junk are not ticked** (tick them to bring them in), nor a second folder with such a
    name (`Deleted Messages` beside `Trash`), folders under them (deleted folders live under the
    trash), or a folder that would land in the Trash or Junk here; **Drafts are never imported**
    (they are counted); virtual folders that show mail of the others (`\All`, `\Flagged`) are left
    out.
  - *Put the account's own folders under* (optional, e.g. `Old mail`) puts the folders without a
    special use under one folder here, so they do not mix with folders of the same name that are
    here already. Without it, a folder that is here already gets the imported mail too.

  The estimate (messages, size, days at the daily limit, room here) follows the ticks. The choice
  is kept with the import; a folder made at the source later is imported when it is not Trash or
  Junk.
- **Order**: the inbox first, then Sent, Archive, the other folders, Junk and Trash; each folder
  newest first, then once more for mail filed there while it ran. The inbox's new mail is left to
  the ongoing fetch.
- **Nothing twice**: Rave keeps, per source folder, which messages it looked at (by the folder's
  UIDVALIDITY and the message's UID), with the Message-ID, size and Date as a cross-check. A folder
  the server renumbers (a new UIDVALIDITY) is gone through again, and what was imported before is
  recognised by that cross-check. As for Gmail, a message is also skipped when the ongoing fetch
  or *The last N days* already brought it (mail without a Message-ID too, by its place in the
  inbox), when a matching copy is here, or when you deleted it here on purpose.
- **Labels**: on servers where one message can be in several folders (Fastmail, Proton Mail
  Bridge) it comes into each of its folders here, unless the server says they are one message
  (OBJECTID, RFC 8474): then once, into the first folder.
- **Flags and keywords**: read, starred and answered carry over, and so do the keywords other mail
  programs use as tags (Thunderbird's `$label1`–`$label5`, Apple Mail's and others' own), in
  folders here that take new keywords; the card says when some do not. The original arrival time
  is kept. Each imported message gets `X-Rave-Fetched-From:` and `X-Rave-Import-Id:` headers at the
  top (the second, keyed with a secret of this server per user and account, finds a message here
  again after a crash between storing it and recording it).
- **Read-only at the source**: folders are opened with EXAMINE and messages read with BODY.PEEK;
  nothing is marked read, moved or deleted there. Messages marked deleted there (by a mail program
  that removes them later) are not imported; the summary counts them, and one undeleted there is
  imported by a later run.
- **Limits**: the same `FETCH_IMPORT_DAILY_MB` budget. When the server throttles (Outlook's and
  Yahoo's limits) or has too many connections open for the account (`[LIMIT]`, `[INUSE]`,
  "Too many connections", Dovecot's `mail_max_userip_connections`), the import waits 5 minutes,
  then 10, up to 2 hours. A single message the server answers that way every time (Exchange's
  "Server Unavailable. 15" for a damaged item) is recorded as failed after four such answers in a
  row, and the import goes on.
- **Folders left out**: a folder the server will not open for now (`[UNAVAILABLE]`, `[INUSE]`,
  `[SERVERBUG]`, a connection limit) is waited for and tried again. A folder it refuses for good
  (`[NOPERM]`, `[CANNOT]`, or the same refusal without a reason on three runs in a row), and a
  folder that cannot be made here, is left out; the card then says *Not everything was imported*
  and lists those folders with the reason, also once the import is done. *Import again* tries them
  again. A folder deleted at the source while the import runs is simply passed.

`imapsync` (see the stack's README) remains an alternative for a one-off copy into Rave's mail
server, e.g. for servers Rave cannot log in to with IMAP.

#### Remove imported mail at the source

Once something has been imported, the import section of the card offers **Remove imported mail at
the source…**, to empty the old account step by step. Nothing happens at the source until you
confirm a batch.

- **Preview**: the imported messages, by the folder their copy is in here now (Inbox, Sent,
  Archive, or wherever you filed them since), with how many can go (*verified*) and how many stay.
  Opening and cancelling the preview changes nothing; it reads Rave's own records and does not
  even connect to the account.
- **Verified** means: the import brought the message here (or found it here already), its copy is
  in Rave's cache outside the Trash at about the same size, and it has a Message-ID no other
  imported message of the account has. Everything else **stays** and is counted: not imported
  (failed, too large, drafts, mail you had deleted here before), no copy here any more (deleted,
  in the Trash, or in a folder Rave has not fully loaded yet), no Message-ID (its copy cannot be
  checked), or a Message-ID shared with another imported message.
- **Confirm**: tick the folders, press *Move … to the trash at the source* and confirm in the
  dialog. Only the verified messages of those folders are part of the batch: other folders, mail
  imported later and failed imports are never touched. The confirmation carries the preview's
  token, which stands for the very messages it showed as verified; when they are no longer the
  same (the import went on, mail was filed elsewhere, a copy here went), nothing starts and the
  preview is shown again.
- **Checked again**: right before a message is moved, Rave looks at it at the source once more:
  the folder must not have been renumbered (UIDVALIDITY as at the import), the message at that UID
  must have the same Gmail id (X-GM-MSGID), Message-ID and size, and the copy here must still be
  the same message (sender, Date, about the size; for mail found here rather than imported, your
  own mail must have its copy in Sent). The copy here is looked up on the mail server here right
  then (by Message-ID in the folder Rave's cache has it in), not only in Rave's cache, which can
  be behind. A message that fails a check stays at the source and is
  listed as left there; it can be chosen again in a later batch. A second message at the source
  with a copied Message-ID is never moved: only the very message imported is.
- **Where it goes**: to the account's trash folder (`\Trash`, or the one picked as the trash); in
  Gmail from All Mail, so every label goes, and Gmail empties its trash after 30 days, until then
  you can restore them there. Without a trash folder (none marked, none picked, or the picked one
  gone), or on a server with neither MOVE nor UIDPLUS, nothing is moved and the
  batch stops with the reason (imported mail is never expunged outright, and no other message is
  touched). The copies here always stay.
- **In the background**, 100 messages at a time, with the progress on the card. Each message's
  result is saved right after its move, so a batch cut off by a dropped connection or a restart
  goes on where it stood (after a minute, then waiting longer up to 30 minutes; an hour when Gmail
  limits the account); a move the server made but could not confirm is found gone and not made
  twice. **Stop** ends the batch: what was not moved yet stays at the source. Stop is checked
  again right before each chunk is moved (after waiting for the account's fetch), and a chunk the
  server moved anyway is still recorded. Changing the account's server or user name ends the batch
  too, and its messages are no longer offered.
- One batch per account at a time; it can run while the import goes on.

### Importing mail from a file (Takeout, mbox, Outlook)

Settings → **Import & export** → *Google Takeout*, *mbox file*, *Messages (.eml)* or *Outlook data
file (.pst)*: choose the file, check where each folder goes and the room it needs, then start; the
import shows its progress there with Stop, Resume and Remove. See [Mail from a file](moving-to-rave.md#mail-from-a-file).
It imports into the mailbox here, in the background, with the same rules as the imports above
(quiet, nothing twice, Stop and Resume, one at a time per user, waiting for your login when the
server has none).

- **Google Takeout**: the Takeout zip as it
  is, or the `.mbox` from it. Each message goes where the [Gmail import](#importing-a-whole-gmail-account)
  puts it, by its `X-Gmail-Labels:` header: Inbox, Sent or Archive, labels and the inbox categories
  as tags, read and starred from the labels, the original arrival time. Spam, Trash, drafts and
  chats are skipped. A message here already (fetched, imported over IMAP, or the same file twice)
  is skipped by its Message-ID, so it can run next to or after an IMAP import of the same account.
- **Any mbox** (Thunderbird, Apple Mail, mutt; also an `.eml`, or a zip of such files): each file is
  a folder (`Work.sbd/Clients` → `Work/Clients`, `Inbox.mbox/mbox` → `Inbox`), placed like a folder
  of [another server](#importing-a-whole-account-from-another-server) (Inbox, Sent, ... by name,
  the others under their own name). Read, flagged, answered and forwarded carry over from
  Thunderbird's `X-Mozilla-Status` and mutt's `Status`/`X-Status`, keywords from `X-Mozilla-Keys`
  and `X-Keywords`; messages marked deleted but not yet compacted away are skipped. A message
  starts at a `From ` line with a time on it; `>From ` lines lose one `>`.
- **Outlook .pst**: the mail folders
  under *Top of Personal Folders* with their hierarchy; Deleted Items is not ticked, the Outbox
  (unsent mail) never imported. Read state, follow-up flags, replied and forwarded, the delivery
  time and Outlook's categories (as tags) are kept. Each message is written as RFC 5322 again:
  the internet headers Outlook kept when there are some, else headers from its properties; the
  HTML body (or the HTML of the rich text) with the plain text; attachments as files, attached
  messages as messages. Contacts, calendars, tasks and notes are not imported yet. A file with a
  password is refused (remove it in Outlook first).

The file comes from an **upload** (resumable: large files are sent in chunks, and a broken
connection goes on where it stood), from **Files** (read in place, not copied), or from the
**server**: files the administrator puts into `DATA_DIR/<user>/mail-import/server/`, for files
too large for a browser. An upload is removed when its import is done or removed, an unfinished
one after a day without data, an unused finished one after a week. Zip archives are read as they
are, never unpacked to disk, with the same safety checks as the [Drive import of
Files](files.md) (paths outside the archive, links, encrypted entries and zip bombs are refused or
left out). Messages over `FETCH_MAX_MESSAGE_MB` are counted, not imported. A *dry run* only counts
(without the duplicate check). Before an import starts the room in the mailbox is checked against
the size of the chosen folders (mbox) or the file (pst).

The API (signed in, needs `FETCH_ACCOUNTS_ENABLED`; error codes `MAIL_IMPORT_*`):

| Request | What it does |
| --- | --- |
| `GET /api/mail-import` | The imports with their progress, the uploads, the files on the server, the size limits. |
| `POST /api/mail-import/uploads` `{name, size}` | Begins an upload. |
| `PATCH /api/mail-import/uploads/{id}` | The next chunk as the raw body, with `Upload-Offset:` (the bytes received so far; 409 with the upload when it is not). |
| `GET` / `DELETE /api/mail-import/uploads/{id}` | How far an upload is; removes it. |
| `POST /api/mail-import/inspect` `{source, prefix?, folders?}` | The file's format and folders, where each goes here, the room needed and free. |
| `POST /api/mail-import/jobs` `{source, dry_run?, folders?, prefix?, force?}` | Starts an import (507 `MAIL_IMPORT_NO_ROOM` when it may not fit, unless `force`). |
| `GET /api/mail-import/jobs/{id}` | One import. |
| `POST /api/mail-import/jobs/{id}/stop`, `/resume` | Stop after the current message; go on where it stood. |
| `DELETE /api/mail-import/jobs/{id}` | Removes an import that has ended (and its upload). |

`source` is one of `{"upload": id}`, `{"file": id}` (Files) or `{"server": name}`; `folders` is
`[{"name", "chosen"}]` by the names `inspect` gives.

### Spam, both ways

When a message Rave fetched is moved into Junk here, Rave moves it into the spam folder at the
source. When it is moved out of Junk again (not to Trash), Rave moves it back to the source's
INBOX. The provider's spam filter learns both ways. Rave finds these moves in its cache of the
mailbox, which the sync keeps current whichever mail program made the move (Rave, Thunderbird, a
phone). They are checked every minute.

- Only changes are reported. A message is first seen where delivery put it, so mail that the mail
  server's own filter delivered into Junk is not reported as spam.
- The message is found at the source by Message-ID, in the folder it was fetched from (or last
  moved to), else in All Mail. Mail without a Message-ID is not reported, and neither is anything
  on a server with neither MOVE nor UIDPLUS (see [how a message is moved](#cleanup-at-the-source)).
- The message that the report puts in the source's spam folder is not fetched again: the ledger
  already has its Message-ID.
- Only mail fetched in the last 90 days is reported.

### Spam scanning with Rspamd

Each provider filters spam its own way. With `RSPAMD_SCAN=true` (and `RSPAMD_URL`, or
`RSPAMD_SCAN_URL`), Rave has [Rspamd](https://rspamd.com) look at the mail it fetches, so one set
of rules works for every account, and the *Mark as spam* / *Not spam* training Rave already sends
to Rspamd (`RSPAMD_URL`) teaches the same filter. The Docker stack has Rspamd and its Redis in
the `rspamd` profile ([deploy/stack/README.md](../deploy/stack/README.md#spam-scanning)); the
[all-in-one image](../deploy/aio/README.md#spam-scanning) and the
[LXC install](../deploy/lxc/README.md#spam-scanning) use one beside them.

- **What is scanned:** new mail from an account's inbox, after the ledger has ruled out what came
  before, just before it is delivered here (LMTP or IMAP APPEND), also mail of the last N days
  you asked for. Not the source's spam folder (it is spam already), not *Import the whole
  account*, not a file import, and not an account whose card has *Scan for spam with Rspamd*
  turned off (on for every account by default; the switch shows only when the server scans).
- **What it adds:** two headers at the top of the message, above `X-Rave-Fetched-From`:
  `X-Rave-Spam: Yes` (or `No`) and `X-Rave-Spam-Score: 7.42 (rspamd: add header)`. `Yes` when
  Rspamd's action is *add header*, *rewrite subject* or *reject*; *no action* and *soft reject*
  (greylisting, which means nothing for fetched mail) are `No`. Subject and body stay as they
  are. Copies of these two headers that a message brings from its sender are removed from all
  fetched mail, scanned or not, so a sender cannot mark their own mail as not spam.
- **What it does:** nothing by itself. The verdict never moves, rejects or deletes mail and is
  never reported to the source. A filter with the condition *Marked as spam by Rspamd*
  ([Filters](mail.md#filters-and-vacation)) decides, for example: move to Junk and stop. Over
  LMTP with *Apply my filters* the mail server's Sieve script runs it at delivery; otherwise Rave's
  own rules do, as for any new mail. Mail a Sieve rule files into Junk at delivery is seen there
  first, so [Spam, both ways](#spam-both-ways) does not report it to the source.
- **When Rspamd is down or slow:** the message is delivered without the headers, as if scanning
  were off. One scan may take `RSPAMD_SCAN_TIMEOUT_SECS` (5). The log has a warning at the first
  failure (with how many so far) and a line when Rspamd answers again.
- **What Rspamd knows:** the message as it came from the source, its envelope sender (Return-Path)
  and your login here as the recipient. It does not get the address the mail first came from
  (the source received it), so checks by IP address (SPF for the sender's server, IP
  blocklists) do less than at a mail server's front door; content, DKIM, URL lists and the Bayes
  statistics your training builds do the work.
- Another scanner can write `X-Rave-Spam: Yes` too: the filter condition reads the header, not
  Rspamd.

### Sign in with Google / Microsoft (OAuth 2.0)

The buttons appear only for providers the admin has set up (for Microsoft, also when Rave's own
app [signs in with a code](#microsoft-without-your-own-app-sign-in-with-a-code)). The sign-in uses PKCE (S256); the
code verifier and a nonce stay in an HttpOnly cookie of the browser that started, which is cleared
when the provider sends it back. Token renewals run one at a time per account. IMAP (and SMTP, for *Send through*)
then logs in with SASL XOAUTH2. Rave stores the refresh token encrypted and renews access tokens
when they expire. Outlook.com and Hotmail accept nothing else.

**Half set up?** A provider is offered only when all three of its variables are set and its
redirect URI is https with a host (plain http only to `localhost` / `127.0.0.1`). When only some
are, Rave logs one warning at start naming what is wrong, never the values, e.g. *Sign in with
Google (other accounts' mail and Google calendars) is not offered: missing GOOGLE_REDIRECT_URI* or
*... GOOGLE_REDIRECT_URI has no host (is RAVE_DOMAIN empty?)* (`https:///api/...`, an empty
`RAVE_DOMAIN` in the stack). Administrators see the same under Settings → Status, *Sign in with
Google / Microsoft*: *Offered*, *Not set up* (neither client id nor secret set; a redirect URI alone does not count) or *Not offered* with the
reason. For Microsoft it also says when sign-in is *Offered with a code* through a public client
instead (see below), also while your own app is half set up.

**Google** reuses the calendar's OAuth client (see [Google calendars](calendar.md#google-calendars)) and
its redirect URI, `https://<your host>/api/calendar/google/callback`. When an account is added with
both mail and calendar, one sign-in asks for both scopes (`https://mail.google.com/` and
`https://www.googleapis.com/auth/calendar`) and the same refresh token serves both (kept once
under each feature's key). Turning the calendar on later for a mail account (or mail for a
calendar account) signs in again with that address filled in. Disconnecting only the calendar
does not revoke the token at Google while the mail still uses it (a revoke ends the whole grant).

**Signing in again** (after changing the Google password, or removing Rave's access in the Google
account) brings everything back with one sign-in, whichever *Sign in again* you use: the mail
account's, or the one Calendar, Tasks, Contacts or a Drive import shows when Google refuses the
sign-in. Rave asks Google again for every part the account already has, so the new token serves
them all, and both copies (the mail's and the other parts') take it at once; nothing that was off
is turned on. If you untick a part on Google's page, the mail's sign-in does not take it away from
a Calendar, Tasks or Contacts that still works; when theirs was refused, the parts you unticked ask
for access again on the card. Calendar, Tasks and Contacts then sync again and say how it went. Until then the
account's card shows the parts that stopped in red, and the calendar, contacts and task views
show a bar that leads to the account.

1. In Google Cloud Console, enable the **Gmail API** for the project too (IMAP access is granted
   by the `https://mail.google.com/` scope).
2. Add the scope `https://mail.google.com/` to the OAuth consent screen. It is a *restricted*
   scope. Publish the app (*In production*) and accept the "unverified app" warning at sign-in
   (Google may ask for verification above 100 users). Do not leave it in *Testing*: Google lets
   the tokens of a Testing app expire after 7 days, so fetching would stop every week until the
   user signs in again.
3. `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` and `GOOGLE_REDIRECT_URI` as for calendars.
4. To offer importing a Google Drive into Files (with `FILES_ENABLED`): enable the **Google Drive
   API** for the project and add the scope `https://www.googleapis.com/auth/drive.readonly`
   (restricted, read only) to the consent screen. Rave asks for it only when a user starts the
   import (*Approve access at Google*), and the account's card links to the console page that
   enables the API while it is off. See [Google: tasks, contacts and Drive](#google-tasks-contacts-and-drive) and
   [Files](files.md#working-with-files).

#### Google: tasks, contacts and Drive

**Rave asks Google only for the parts picked.** Adding a Google account (*+ Add* → *Gmail*, or
*Google* under Calendar & contacts for an account without its mail) has a box for each part:
*Calendar* (ticked to start), *Contacts*, *Tasks* and, with Files on, *Drive import*. The one
sign-in asks Google for those scopes alone, and the parts ticked are on when the browser comes
back. Drive is read only and copied into Files only when you run an import; Google Photos is not
used. A part left out can be turned on later on the account's card: Rave then asks Google once
more for that scope alone (*Approve access at Google*, an incremental grant), and what was granted
before stays as it is. *Sync tasks* and *Sync contacts* turn off without disconnecting the
account, asking whether to keep what was synced; *Receive* turns the mail off the same way.
The *Calendar* switch turns the account's calendars off the same way: the account stays connected
for its mail, contacts, tasks and Drive, and Rave asks what happens to the events it synced.
*Keep* moves them into a new calendar of your own named after the account (*Google –
alice@example.com*, in the colour of its main calendar), with their times, repeats, reminders and
location; guests and the organizer are kept as text in the description, so Rave never mails them
about a meeting someone else organizes. From then on it is an ordinary Rave calendar you can edit,
share or delete, and it is no longer synced with Google. *Remove* takes the events out of Rave.
Nothing changes at Google either way. Turning the switch on again syncs the account's calendars
afresh (asking Google for the calendar scope if it was never granted) and leaves a kept calendar
alone, so its events show twice until the switch is off again. Turning it off with *Keep* once
more brings the calendar kept before up to date instead of making a second one, even if you
renamed it: each event from Google is replaced by Google's current version, new ones are added,
and events you added to it yourself, or that Google no longer has, stay. An installation set
up for calendars alone therefore needs, before its users pick tasks or contacts: the Tasks API
and/or the People API enabled in the same Cloud project, and the `.../auth/tasks` and/or
`.../auth/contacts` scopes added to the consent screen. Until an API is enabled, the account's
card says so in words and links to the console page that enables it.

**Importing a Google Drive** (Files → Import, or *Google Drive* on the account's card, only with
`FILES_ENABLED`) asks the same way for `https://www.googleapis.com/auth/drive.readonly`, read
only: Rave never changes anything in Drive. It needs the **Google Drive API** enabled in the
project and the scope on the consent screen; until the API is enabled the import stops with a
link to the console page that enables it, and Resume goes on. `drive.readonly` is a *restricted*
scope: like Gmail's, Google shows the "unverified app" warning for your own client, which is fine
for your own server (verification with a security assessment is only needed for apps offered
to the public). Users without a Google sign-in can import a Takeout archive instead.

**Microsoft** (Outlook.com, Hotmail, Microsoft 365):

1. In the [Azure portal](https://portal.azure.com) → Microsoft Entra ID → App registrations → *New
   registration*. Supported account types: *Accounts in any organizational directory and personal
   Microsoft accounts*. Redirect URI (Web):
   `https://<your host>/api/fetch-accounts/oauth/microsoft/callback`.
2. Certificates & secrets → *New client secret*. Note its value, which is shown once.
3. API permissions → *Add a permission* → APIs my organization uses → **Office 365 Exchange Online**
   (or Microsoft Graph's delegated `IMAP.AccessAsUser.All` and `SMTP.Send`) → delegated permissions
   `IMAP.AccessAsUser.All` and `SMTP.Send`, plus `offline_access`, `openid` and `email`.
4. For **Outlook calendars** (the Calendar switch on a Microsoft account's card, see
   [calendar.md](calendar.md#outlookcom-and-microsoft-365-calendars)): API permissions → *Add a
   permission* → **Microsoft Graph** → *Delegated permissions* → `Calendars.ReadWrite`. Nothing
   else changes (same app, secret and redirect URI). Rave asks for it only when a user turns
   Calendar on (incremental consent), so users who only want mail never see the calendar
   permission. Work and school tenants that do not let users consent to apps need an
   administrator to *Grant admin consent* for the app once (Entra admin center → Enterprise
   applications → the app → Permissions); until then those users see *Need admin approval* and
   their calendar says access is missing. Their mail keeps working either way.
5. In `.env`:

   ```
   MICROSOFT_CLIENT_ID=<Application (client) ID>
   MICROSOFT_CLIENT_SECRET=<the secret's value>
   MICROSOFT_REDIRECT_URI=https://<your host>/api/fetch-accounts/oauth/microsoft/callback
   # common (default: personal and work accounts), consumers, organizations or a tenant id
   MICROSOFT_TENANT=common
   ```

Microsoft 365 tenants must allow IMAP (and authenticated SMTP, for sending) for the mailbox. If the
sign-in works but IMAP refuses, Rave says so.

With Calendar on, the same refresh token serves both: mail renews it for Outlook's IMAP/SMTP
resource and the calendar for Microsoft Graph (`Calendars.ReadWrite`), one renewal at a time per
account; when Microsoft hands out a new refresh token it is stored for the account only if the
stored one is still the one that was renewed. A refused calendar renewal stops only the calendar.

#### Microsoft without your own app: sign in with a code

When `MICROSOFT_CLIENT_ID`, `MICROSOFT_CLIENT_SECRET` and `MICROSOFT_REDIRECT_URI` are not all set,
Rave can still offer *Sign in with Microsoft*, through a **public client** (an app with no secret)
and Microsoft's sign-in with a code (the OAuth 2.0 device authorization grant):

1. *Sign in with Microsoft* in the add form (or *Sign in again* on a Microsoft account, or the
   *Calendar* switch) shows a code, a button that copies it, and a link to Microsoft's page
   (`microsoft.com/devicelogin`).
2. Open the page on any device (this one or your phone), enter the code, and sign in with the
   account at Microsoft.
3. Rave waits for Microsoft itself (at the pace Microsoft asks for, and asking again, more slowly,
   while Microsoft cannot be reached or has a server error) and adds the account as soon as you
   have signed in. Declined at Microsoft, or the code expired (after 15 minutes): the form says
   so, with *Start over*. Closing the form (or *Cancel*) while the code is shown ends the sign-in
   at Rave too, so no account is added afterwards; reloading the page does not end it. Once you
   have signed in at Microsoft the account is added whole (*Cancel* then says it is being added).
   A restart of Rave forgets a waiting sign-in: the form asks you to start over.

**Only enter a code you started yourself in Rave**, never one someone sent you (by mail, chat or
phone): whoever started the code gets access to the mailbox you sign in with. A *Sign in again* on
an account's card must be made as that account; signing in as another one is refused.

The browser only shows the code and asks Rave how it stands; the tokens go from Microsoft to Rave
and are stored and renewed exactly as with your own app (the refresh token encrypted, access tokens
in memory), plus the client id and tenant the account signed in with, since Microsoft renews a
refresh token only for the app it was issued to (renewals go to that tenant even if
`MICROSOFT_TENANT` changes later). Renewals send no secret. A waiting sign-in belongs to the session
that started it: another session or another user neither sees it nor ends it, and the account goes
to the user who started it. Starting is limited to a few in a row per user, then one a minute.

**Which app:** the one that ships with Rave (registered as *Rave*; until its publisher is verified at Microsoft, the sign-in page marks it *unverified*, and work or school accounts whose organisation allows only verified apps need their administrator to approve it), unless you set `MICROSOFT_PUBLIC_CLIENT_ID` to a public
client of your own (an app registration with *Allow public client flows* on and no secret); `off`
turns sign-in with a code off. Your own confidential app (the three variables above) always wins:
with it set up, Rave redirects to Microsoft and back, as before. Accounts signed in with a code keep
working when you set up your own app later (they keep their client id); *Sign in again* moves them
to your app. The tenant is `MICROSOFT_TENANT` (`common` by default: personal and work accounts);
a value that is not a tenant (`common`, `organizations`, `consumers`, a tenant id or a domain:
letters, digits, `.` and `-`) turns *Sign in with Microsoft* off both ways, with a warning in the
log.

**Outlook calendars** work the same way: turning *Calendar* on for a Microsoft account signed in
with a code starts another sign-in with a code that asks for Microsoft Graph's
`Calendars.ReadWrite` (Microsoft takes one resource per sign-in with a code; the mail's
permissions stay as they are), and must be made as the same account.

**Things to know:**

- Until Rave's app has completed Microsoft's publisher verification, Microsoft's page says the app
  is from an **unverified publisher**. Signing in still works for personal accounts.
- **Work and school accounts:** many organisations do not let users approve apps their
  administrator has not approved, or block sign-in with a code altogether (Conditional Access). The
  organisation's administrator then has to approve the app (Entra admin center → Enterprise
  applications), or you use your own app. Tenant administrators can block sign-in with a code
  for the whole organisation with a Conditional Access policy (*Authentication flows* → *Device
  code flow*), which Microsoft recommends against device-code phishing; Rave's own app is then
  refused there, and your own app (redirect sign-in) is the way. The mailbox must also allow IMAP (and authenticated SMTP,
  for sending).
- When Microsoft refuses the app itself (the client id disabled or unknown, *Allow public client
  flows* off, a tenant that does not allow it), the form says *Microsoft refused this sign-in*
  with Microsoft's error code (`unauthorized_client`, `invalid_client`, ...) and links here.
- **One app for every server:** Rave's public client is shared by all installations that use it.
  If Microsoft disables it (for abuse anywhere, or a lapsed verification), sign-in with a code
  (and renewing accounts signed in with it) stops for **every** server using it. Your own app (above) does not depend on it, and is the way
  back: set it up and use *Sign in again*.
- Google offers nothing like this for Gmail: its sign-in with a code does not allow Gmail's scopes,
  so Google needs your own app.

## Send through (per identity)

On a connected account, *Send* means "this account's login may be used for sending". Turned on,
the account's own addresses that have no route yet (or already go through it) send through the
account; an address with a route of its own (another SMTP server, another account) is never
overwritten, only named (`skipped` in the answer). The SMTP server comes from the provider (OAuth
and known providers) or the address lookup, is checked on the server (`account_smtp`: the
provider's own, or in the same domain as the account's IMAP server), and the login is tried before
it is saved. Turned off, every route through the account goes (its own addresses and any other
address routed through it); the card lists those addresses and asks first, and the answer names
them (`unrouted`).

For any address, the route chip on its row in the Addresses table opens *Send through*,
which picks how mail goes out:

- **This server's mail server (default)**: `SMTP_HOST` with your own login, as before. Only offered
  when the server has one (`smtp_default` in `/api/health`); without it an address with no route
  shows *cannot send yet*.
- **A connected account**: the account's login (app password or OAuth token) on its SMTP server.
  For OAuth accounts and known providers the server decides it (`smtp.gmail.com:465`,
  `smtp.office365.com:587`, ...); for others it is filled in from the same lookup as above and
  must be in the same registrable domain as the account's IMAP server, by the Public Suffix List
  (so `attacker.duckdns.org` is not "the same domain" as `mail.you.duckdns.org`); for an IMAP server
  given as an IP address, only that very address. The login never goes anywhere else. Google, Microsoft, iCloud and Yahoo take the
  same login for SMTP as for IMAP.
- **Another SMTP server**: host, port, SSL/TLS (465) or STARTTLS (587), username and password. Use
  this for relays such as Mailgun. The password is stored AES-256-GCM encrypted with a key derived
  from `DATA_DIR/identity_smtp.key`, bound to the user and identity, is never shown again, and is
  only used for the server and login it was entered for.

*Test login* does an SMTP AUTH; *Send test message* also sends one to your own address. Saving a
changed login tries it first.

### Sending through a JMAP account

A [JMAP account](#jmap-accounts-fastmail-stalwart-cyrus) sends through its own JMAP server
(EmailSubmission, RFC 8621 section 7) instead of an SMTP server, when the server offers it:

- The message is built as for SMTP, uploaded, imported into the account's Drafts (marked `$draft`
  and `$seen`) and handed to `EmailSubmission/set` with the envelope (the From address, and every
  recipient, Bcc included, which is not in the message's headers). The server's identity for the
  From address (Identity/get: that address, or one for its whole domain such as
  `*@example.com`) sends it; with none, the send is refused.
- Once sent, the server moves it from Drafts to the account's Sent and drops `$draft`
  (`onSuccessUpdateEmail`), so the account's Sent has it once; Rave adds no copy there, and keeps
  its own in Sent here as for any send. A refused message is removed from Drafts again.
- *Send* on the card prefers this. An account signed in with an API token always sends this way
  (no SMTP server takes the token); one signed in with its password sends through its SMTP server
  instead when you give one in *Send through* (*How it sends* → *An SMTP server*), or when its
  server offers no sending.
- A server without submission (or a Fastmail token without *Email submission*), or one that sends
  only from another account than the mail account (a submission sends an Email of its own
  account): *Send* and *Test login* say so (`IDENTITY_SMTP_NO_SUBMISSION`), and the address needs
  an SMTP server.
- Retries, undo send and *Send later* are the same as over SMTP: a refused message or address is
  not retried, a server that cannot be reached or is busy is. One more is not retried: when the
  request that submits the message got no answer (it timed out, the connection dropped, a proxy
  answered with an error), the server may have sent it, and a retry would reach the recipients
  twice. The send fails with *the account's server may have sent the message*
  (`SEND_UNCONFIRMED`); look in the account's Sent before sending it again.

Every way of sending uses it: send now, undo send, *Send later* (the outbox worker sends with the
identity's server too), replies and forwards. The From identity decides, and so does the address
when no identity was chosen. Errors are shown like other send errors (wrong login, refused
message, ...).

Rave still saves the sent message in Sent here. Gmail and Outlook also keep a copy in the account's
own Sent folder; cleanup at the source treats those copies as present here (same Message-ID).
Providers may rewrite a From address they do not know: Gmail sends as another address only when
it is set up under *Send mail as*.

Only the ports in `FETCH_SMTP_ALLOWED_PORTS` are used (465, 587 and 2525 by default),
certificates are checked against the system's trusted roots plus `TLS_CA_CERT_PATH` when set, and
servers on private networks are refused unless `FETCH_ALLOW_PRIVATE_HOSTS=true`. Rave
connects to the very address it checked (TLS is still verified for the host name). Known limit: lettre (the SMTP library) checks the length of a
server's reply line only after reading it, so a hostile SMTP server you enter yourself can make
Rave buffer one long line while a message is sent; there is no hook to guard its connection.

**GreenMail (test server)** answers a partial `BODY.PEEK[]<0.N>` fetch with `BODY[]<0>{N}` (no
space before the literal), which the IMAP parser rejects, so fetching message bodies from a
GreenMail test account fails; real servers (Gmail, Outlook, Dovecot, ...) send the space.

## Settings for the admin

| Variable | Default | |
|---|---|---|
| `FETCH_ACCOUNTS_ENABLED` | `true` | Offer fetching from connected accounts. `false` turns the Mail service off on the cards and stops all fetching (Google calendars still work). |
| `FETCH_ALLOWED_PORTS` | `993,143` | IMAP ports other accounts may use. JMAP accounts may use 443 and these. |
| `FETCH_SMTP_ALLOWED_PORTS` | `465,587,2525` | SMTP ports identities may send through (a connected account's or a custom server). |
| `TLS_CA_CERT_PATH` | none | A PEM certificate trusted in addition to the system roots, also for other accounts and their SMTP servers (host names are still checked). For a self-signed server such as Proton Mail Bridge. |
| `FETCH_ALLOW_PRIVATE_HOSTS` | `false` | Allow other accounts and SMTP servers on private / loopback addresses (a server on the LAN). Off, so the feature cannot be used to probe the server's network. |
| `FETCH_ALLOW_PLAIN_IMAP` | `false` | **Testing only**: allow unencrypted IMAP (e.g. a GreenMail test server), and plain http to a JMAP server. Never in production. |
| `FETCH_MAX_MESSAGE_MB` | `50` | Larger messages are not fetched (they stay at the source). |
| `FETCH_MAX_ACCOUNTS` | `10` | Most other accounts per user. |
| `FETCH_MAX_PARALLEL_DOWNLOADS` | `4` | Message bodies fetched at once, server-wide. |
| `FETCH_POLL_MINUTES` | `5` | How often each fetched folder is checked besides IDLE (the only check on servers without IDLE). `0`: none while IDLE works (servers without IDLE still every 5 minutes); at most `1440`. IDLE is renewed every 25 minutes at the latest whatever the value. |
| `FETCH_IMPORT_DAILY_MB` | `2048` | *Import the whole account* (Gmail and other servers): the most downloaded from one account in 24 hours (import and ongoing fetch together). Gmail allows about 2500 MB a day. |
| `LMTP_HOST` | none | Deliver fetched mail over LMTP to this host (recommended; see above). |
| `LMTP_PORT` | `24` | |
| `LMTP_RECIPIENT` | `{login}` | The LMTP recipient: `{login}` (the user's login), `{local}` (before the @). |
| `IDENTITY_SMTP_ENABLED` | `true` | Offer *Send* on connected accounts and *Send through* on addresses. |
| `MICROSOFT_CLIENT_ID`, `MICROSOFT_CLIENT_SECRET`, `MICROSOFT_REDIRECT_URI`, `MICROSOFT_TENANT` | none, `common` | *Sign in with Microsoft*. |
| `MICROSOFT_PUBLIC_CLIENT_ID` | Rave's own | *Sign in with Microsoft* with a code, without the app above (`off`: not offered). |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_REDIRECT_URI` | none | *Sign in with Google* (shared with calendars). |

### Proton Mail Bridge

[Proton Mail Bridge](https://proton.me/mail/bridge) gives a Proton account local IMAP (port 1143)
and SMTP (port 1025), both STARTTLS with a self-signed certificate. Rave never turns certificate
checks off; trust Bridge's certificate instead:

1. In Bridge: *Settings → Advanced settings → Export TLS certificates*, and put the exported
   certificate (`cert.pem`) where Rave can read it.
2. Set `TLS_CA_CERT_PATH` to that file. It is trusted in addition to the system roots, for the main
   mail server too, and the host name is still checked: connect with a name or address the
   certificate is made out to (`openssl x509 -in cert.pem -noout -ext subjectAltName` shows them;
   Bridge's own certificate is for `127.0.0.1`).
3. `FETCH_ALLOW_PRIVATE_HOSTS=true`, since Bridge is on localhost or the LAN.
4. Add the ports: `FETCH_ALLOWED_PORTS=993,143,1143` and `FETCH_SMTP_ALLOWED_PORTS=465,587,2525,1025`.
5. Add the account with Bridge's address, port 1143, security STARTTLS, and the login and password
   Bridge shows for the account (not the Proton password). For sending, port 1025 with STARTTLS.

Bridge must be reachable from where Rave runs: in a container, `127.0.0.1` is the container
itself, not the host. Since Bridge's certificate is for `127.0.0.1`, the simplest setups are Rave
with host networking on the machine that runs Bridge, or Bridge in a container that shares Rave's
network namespace (Compose `network_mode: "service:rave"`). To reach Bridge by another name or
address, give Bridge a certificate for that name (*Import TLS certificates* in the same Bridge menu)
and point `TLS_CA_CERT_PATH` at it or at the CA that signed it.

Whether Bridge is a connected account or Rave's main mail server (`IMAP_HOST`), two of its habits
are allowed for: it sends sender names as raw UTF-8 rather than encoded, and it has no CONDSTORE,
so Rave finds changed flags by comparing the whole folder instead of asking only for what changed
(a little more work per sync on large folders).

## Reply-To

Every identity can have a Reply-To (set in its form in the Addresses table). It is
added to mail sent as that identity on every send path, and to the copy saved in Sent.

## One identity per address, and replies

An address can be added once (case-insensitive): a second identity with the same address is
refused (`IDENTITY_EMAIL_EXISTS`), also when an address is changed to one that exists. Duplicates
made before that are left alone; a send without a chosen identity uses the one with a route of its
own (then the oldest).

A reply is sent from the same identity everywhere (toolbar Reply and Reply all, the R key, the
phone's reply button; `lib/replyIdentity.ts`): the address the mail was sent to (To or Cc), else
that address compared loosely (without a sub-address, `anna+news@` → `anna@`, and Gmail
addresses without dots), else one of the mailbox's own identities on the domain it was sent to,
else the identity of the connected account the message belongs to (the account the inbox shows
it under, worked out from To, Cc, `Delivered-To`, `X-Original-To` and the account that fetched
it, so also mail forwarded in rather than fetched; then the `X-Rave-Fetched-From` header): its
identity the mail was delivered to, else the one with the account's own address, else its first.
Else an identity in `Delivered-To` / `X-Original-To` (Bcc, lists, aliases), else the account
whose mail you are reading (one account's inbox, or the folder it delivers into; the mailbox's
own mail takes the mailbox's identity), else an identity on the same domain, else the default
identity. The domain guesses leave out public providers (gmail.com, outlook.com and the like),
where another address on the same domain says nothing about which of yours it was for.
