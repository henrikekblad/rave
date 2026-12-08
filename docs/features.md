# Features

<p align="center">
  <img src="screenshots/desktop-inbox.webp" alt="Rave on the desktop in the dark theme: the Inbox expanded into its accounts, quick filters (Unread, Starred, Attachments) above the message list, and an open message" width="100%">
</p>

<sub>Screenshots are from the [public demo](https://demo.rave.sensnology.se): a made-up mailbox
with made-up people, reset every hour.</sub>

## Why Rave

Many people use Gmail as the one place for all their mail: it fetches the work address and the old
ISP account, and *Send mail as* answers from the right address. According to
[Gmail Help](https://support.google.com/mail/answer/17101213) (as of December 2026), Gmail on the
web removes POP fetching from other accounts, Gmailify and *Send mail as* through other providers
in January 2027. Google suggests the Gmail mobile app, each provider's own app, or a mail client
that connects to every account over IMAP and SMTP. Rave is the third, in the browser and on your
own server:

- **One inbox for every address.** Rave fetches your Gmail, Outlook.com and work accounts into a
  mailbox you own and replies through the account each message belongs to.
- **Search as you type** over the whole archive, including words inside attachments.
- **An app on phone and desktop** with push notifications for new mail.

Already run a mail server (Dovecot, mailcow, Mailu)? Rave also works on its own in front of it,
in place of Roundcube or SnappyMail. It is not a mail platform: it connects to the server you have.

## What it does

### Connected accounts

More in [other accounts](other-accounts.md).

- Fetch from any IMAP account: *Sign in with Google* or *Microsoft* (your own OAuth app), or a password.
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
  without dots and `+suffix`).
- Each address sends through its own account's SMTP server, or one you choose.
- Import a whole Gmail account once: All Mail with labels as tags, in the background within
  Gmail's daily limit, with an estimate first, progress on the card, Stop and Resume.
- Optional cleanup at the source after N days, off by default and with a preview first.

<p align="center">
  <img src="screenshots/desktop-accounts.webp" alt="Settings, Accounts: the addresses, the mailbox card, and two connected accounts, Gmail and Lumen &amp; Pine" width="100%">
</p>

### Search

More in [attachment search](attachment-search.md).

- Results as you type, ranked, across all folders, from Rave's own index (Tantivy).
- Words inside PDF, Office and OpenDocument attachments (with Tika), and in scanned PDFs and
  images with `TIKA_OCR`; a result says which attachment matched.
- The search terms are marked in the results (subject, sender, the text around a body match,
  the attachment's text) and in the message opened from them.
- `from:`, `to:`, `subject:`, `has:attachment`, `filename:`, `has:invite`, `is:starred`,
  `is:unread`, `is:read`, `after:`/`before:`, `-word` to exclude, `"a phrase"`, `word*`. Saved
  searches sit in the folder list.

<p align="center">
  <img src="screenshots/desktop-search.webp" alt="Search results for invoice across all folders, with the folder of each hit and the attachment that matched" width="100%">
</p>

### Reading and writing

- Conversations as a tree: the replies of a thread in order, with the open message marked.
- Compose in a window you can move and enlarge; recipients complete from your contacts and the
  people you write to most recently (or A–Z). Templates, *Send later*, undo send, a
  reminder when the text mentions an attachment that is not there, and in-browser PGP.
- Attachment previews: images, and PDFs drawn with pdf.js (page counter, zoom, pinch on phones).
  Word, Excel, PowerPoint and OpenDocument files open as PDF too when the server has
  [Gotenberg](../deploy/stack/README.md#office-previews) (optional, `OFFICE_CONVERTER_URL`).
- Print a message from the toolbar, also on phones and in the Android app (Android's print
  service, or *Save as PDF*).
- Quick filters above the message list: *Unread*, *Starred* and *Attachments*, alone or together,
  in any folder, year of the archive or account's inbox. Over search results the same chips add
  or take out their search operator (`is:unread`, `is:starred`, `has:attachment`) in the search
  field; each chip's tooltip names its operator. Settings → Reading → *Quick filters* hides the
  row or chooses which chips it has (saved with your account); a filter that is on, say from a
  link, still shows its chip so it can be cleared.
- Stars, snooze, undo, and several accounts side by side.
- [Keyboard shortcuts](keyboard-shortcuts.md) in three sets, like Outlook on the web offers:
  Gmail's (the default), Outlook's or Thunderbird's, or none. `?` shows the keys of the set in use.
- Light and dark themes in seven colour palettes (Rave, Nordic, Forest, Ocean, Rosé, Graphite and
  High contrast), or a custom one from your own accent colour and a warm, neutral or cool tone.

<p align="center">
  <img src="screenshots/desktop-thread.webp" alt="A conversation of five messages shown as a tree above the open message" width="49%">
  <img src="screenshots/desktop-compose.webp" alt="A new message with the recipient field completing an address" width="49%">
</p>

<p align="center">
  <img src="screenshots/desktop-pdf-preview.webp" alt="A PDF invoice opened in the attachment preview" width="70%">
</p>

### Tags and the archive

- Tags are IMAP keywords, so other mail programs see them. They sit as a tree in the folder list
  ("/" in a name makes a branch), with a colour and a count each.
- Settings → Tags renames, recolours, merges and hides them in the sidebar.
- A folder tree can be archived as tags: the messages are tagged with the folder's path, moved
  to the archive folder and the empty folders deleted; each tag can be restored as a folder.
- A big archive folder by year: the years sit under it in the folder list with their counts, and
  each opens the archive's list for that year.

<p align="center">
  <img src="screenshots/desktop-tags-settings.webp" alt="Settings, Tags: a Clients branch with three tags, two more tags, message counts and sidebar switches" width="80%">
</p>

### Calendar

More in [calendar](calendar.md).

- Rave's own calendar and the Google calendars of your connected accounts in one month, week or
  day view, editable both ways.
- Invitations in mail with *Accept*, *Maybe* and *Decline*.
- Reminders as notifications in the browser, the installed app and the Android app.
- Calendar & contacts accounts (CalDAV and CardDAV: iCloud, Fastmail, Nextcloud, Radicale, Baïkal
  ...): their calendars, their address books or both, with one app password; each calendar and
  each address book can be switched on or off. Contacts from an address book are synced both
  ways, with phone numbers, email addresses and postal addresses by kind, birthdays and photos.

<p align="center">
  <img src="screenshots/desktop-calendar-week.webp" alt="The calendar's week view with the week's events" width="100%">
</p>

### Phone and desktop

More in [browser, PWA and app](apps.md).

- Installable as an app (Chrome and Edge on desktop, Chrome on Android; Safari's home-screen and
  Dock web apps should work but are not yet tested), plus a native Android app.
- Push notifications, also with no window open; new mail within a second through IMAP IDLE and
  NOTIFY. Notifications can be turned off on one device only (Settings → Notifications → *On
  this device*), so the phone keeps them while the desktop is quiet.
- A phone layout with a folder drawer, swipe actions (each side chosen in Settings → Mobile) and
  pull to refresh; a three-pane desktop.
- Share to Rave from other apps on Android: links, text and files open a new message (files as
  attachments).
- `mailto:` links open Rave; the unread count on the app icon (on Linux with
  [contrib/linux-badge](../contrib/linux-badge), through a read-only app token and the
  [badge API](badge-api.md)).
- AI agents: Claude Desktop, Claude Code and other MCP clients can search your mail, read
  threads, write drafts for you to review, organise mail and use the calendar, with a token whose
  permissions you choose and an activity log ([MCP](mcp.md)).
- English and Swedish, following the browser ([translations welcome](translating.md)).

<p align="center">
  <img src="screenshots/phone-list.webp" alt="The message list on a phone, with the quick filters on top" width="25%">
  <img src="screenshots/phone-swipe.webp" alt="Swiping a message to archive it on a phone" width="25%">
</p>

<p align="center">
  <img src="screenshots/phone-drawer.webp" alt="The folder drawer on a phone, with the Inbox expanded into its accounts" width="25%">
  <img src="screenshots/phone-message.webp" alt="Reading a message on a phone" width="25%">
</p>

### Filters and vacation

- Filters are your server-side Sieve script, so they run when Rave is closed
  (`SIEVE_HOST` and `SIEVE_SCRIPT`, set in the stack): conditions on sender, recipients, subject,
  body, size or attachments; actions move, tag, star, mark read, forward or delete.
- A vacation reply with a subject, a message, optional dates and how often one sender gets it.

<p align="center">
  <img src="screenshots/desktop-filters.webp" alt="Settings, Filters: a new filter rule with a condition and a move-to-folder action" width="55%">
</p>

### Privacy and security

- Remote images through Rave's proxy, so senders never see your IP; tracking pixels dropped (on
  in the provided configurations).
- In-browser PGP, passkeys and TOTP. Passwords and tokens of connected accounts are stored
  encrypted (AES-256-GCM) under keys in the data volume and never sent to the browser.
- Several users: an administrator page to add users, reset passwords, disable, export a
  mailbox (Maildir) and delete with a 30-day grace period (in the stack).

#### Two-step verification and passkeys

Settings → My account → Security offers three ways to protect the Rave sign-in. They protect
Rave only: mail apps that connect over IMAP and SMTP are not affected.

- **Authenticator app (TOTP)**: after the password, a six-digit code from an app such as
  Google Authenticator or Aegis.
- **Passkeys for two-step verification**: after the password, confirm with a passkey instead of
  (or besides) the code. Any passkey provider works: password managers such as Bitwarden and
  1Password, the device's own passkeys (Touch ID, Face ID, Windows Hello, Android) and security
  keys. User verification (PIN or biometric) is *preferred*, not required: the password is the
  other factor. Each passkey has a name and is listed and removed one by one.
- **Passwordless passkeys**: sign in with the passkey alone, without the password. Rave signs in
  to your mailbox over IMAP with your mail password, which it does not keep in usable form: at
  enrolment it encrypts the password with a key only the passkey can produce, through the
  WebAuthn **PRF extension**, and a passwordless sign-in decrypts it with the same output. So a
  passwordless passkey needs a provider and browser that support PRF (most built-in
  authenticators and FIDO2 security keys do; some password managers do not, and some save the
  passkey anyway, leaving an unusable entry you can delete there). Where the browser reports
  through `PublicKeyCredential.getClientCapabilities()` that it has no PRF, Rave says so before
  starting and suggests a passkey for two-step verification instead. A password change removes
  passwordless passkeys (they wrap the old password); passkeys for two-step verification stay.
  *Passkey-only sign-in* turns password sign-in off for the account.

With both TOTP and passkeys for two-step verification, sign-in asks for the passkey first and
offers the code instead. A second factor is asked for before the password is checked, so the
question does not tell whether the password was right. What that question does tell, to anyone
who types the address: whether the account has two-step verification, which kinds
(`mfa_methods`), and, with a passkey for two-step verification, the passkeys' credential ids in
the challenge (the browser needs them to find the passkey). A login without two-step
verification, or one Rave does not know, gets no challenge: its answer is the one a wrong
password gets. Two more answers come before the password is checked and are kept on purpose:
`409 ACCOUNT_NEEDS_ADMIN` when two data directories could be the login's (an administrator must
look; see `LOGIN_CASE` in [configuration.md](configuration.md)), and `503` when the two-step
settings or the user directory cannot be read (sign-in fails closed). Both tell that the login is
known to Rave, nothing about the password.

Two-step verification belongs to the person, not to a spelling of their login: sign-in finds
the same data directory whatever case is typed (see `LOGIN_CASE` in
[configuration.md](configuration.md)), with a user directory only the logins it lists sign in,
and a login on another mail server (`ALLOW_CUSTOM_MAIL_SERVERS`; another host, port or TLS
setting than the configured one) never reaches the configured server's data. That guarantee
needs a user directory, or a mail server that accepts one spelling of each user apart from case:
one that also takes `erik` for `erik@example.com` makes `erik` another person to Rave, with its
own data and without the second factor. Set `LOGIN_REQUIRE_ADDRESS=true` for such a server
([configuration.md](configuration.md#one-data-directory-per-person)). If the two-step settings cannot be read, sign-in is refused (503) rather than let
through with the password alone.

Wrong answers are counted per source (an IPv4 address, or an IPv6 /64; behind a reverse proxy
the address the proxy saw, see [reverse-proxy.md](reverse-proxy.md#the-clients-address)): five
wrong passwords, codes or passkey answers in a row from one source lock that source out of the
account for 15 minutes, so a stranger sending wrong passwords cannot lock the owner out. Five
wrong codes after the *right* password lock the account itself for 15 minutes, from anywhere:
whoever does that knows the password. Codes sent side by side are checked one after the other,
each seeing the failures before it, so no more than five are ever compared before the lock. Each
lock of the account in a row lasts twice as long as the one before (15 minutes, 30, 60 ... up to
a day) until a sign-in succeeds; a source's lock is always 15 minutes, as a source may be shared
(a NAT, an office) and a growing lock would let anyone there keep the owner out. A lock that runs
out starts the count over; an answer to a challenge that was
never made for the account, and a mail server that cannot be reached, are not counted.
Sign-in, re-authentication and starting a passkey ceremony are rate-limited per source too. Each
passkey challenge works once, for the account and purpose (sign-in or re-authentication) it was
made for, within five minutes; at most five wait per account, purpose and source, a new one
replacing that source's oldest, so nobody can throw out the challenge someone else is answering.
One source keeps at most 20 waiting across all accounts (its oldest replaced), and a made-up
challenge for an unknown address is not kept at all. When too many wait altogether (20 000),
new ones are refused for a while (503) rather than others' evicted.

Adding or removing a factor (the authenticator app, either kind of passkey) and turning
passkey-only on or off ask for the password again, and the second factor when one is enrolled,
unless that was done in the last ten minutes. A taken-over session alone cannot change how the
account signs in. A new authenticator app replaces the old one only after the old one was
removed.

Rave has no recovery codes: a user who lost every second factor asks an administrator to reset
their two-step verification (Administration → Users → *Reset two-step*), which removes the
authenticator app and all their passkeys and signs them out everywhere (their app tokens too).
Passkeys need `WEBAUTHN_RP_ID` and `WEBAUTHN_RP_ORIGIN` ([configuration.md](configuration.md)).
The public demo turns the Security settings off.

## How fast is search?

A search request takes **about 40 ms** on the server, measured on a mailbox of 82,000 messages
(median of 7 runs per query, warm cache, from the request to the JSON with the matching headers).
The search engine alone, on a 124,634-message archive with bodies and attachment text indexed
(169 MB index):

| Query | Median (30 runs, warm) |
|---|---|
| One word | 0.04–0.1 ms |
| Two words | 0.1 ms |
| A phrase | 1.2 ms |
| A very common word (49,036 hits, 39 % of all mail) | 0.3 ms |

Both return the top 50 results and the total count. Measured December 2026 on an AMD Ryzen AI 9
HX PRO 370 with mail and index on ZFS (spinning disks, data in RAM cache). The first indexing of
a large mailbox fetches every message over IMAP and takes a while; progress is shown under
Settings → Server → Status.

## Compared with Roundcube

As of Roundcube 1.6 (December 2026); plugins can add more.

| | Rave | Roundcube |
|---|---|---|
| Search | as you type, Rave's own index | on Enter, the IMAP server's search |
| Words inside attachments | yes, with Tika | if the mail server's full-text search indexes them |
| Fetch mail from other accounts | yes | not in core |
| Send through other providers' SMTP | yes, per address | not in core (third-party plugins) |
| Push notifications with no window open | yes | not in core |
| Installable app | yes | not in core |

More: [what Rave adds to Rav](changes.md) · [roadmap](../ROADMAP.md) · [changelog](../CHANGELOG.md)
