# Privacy and security

- Remote images through Rave's proxy, so senders never see your IP; tracking pixels dropped (on
  in the provided configurations).
- Settings → Reading → Privacy → *Remote images* chooses when a message's images load by
  themselves: *Load through the image proxy* (the default when the server has the proxy),
  *Only from contacts and allowed senders* (any of a contact's addresses, and addresses or whole
  domains such as `@example.com`, which also covers its subdomains, on your own list) or *Never
  automatically*. Without the proxy images would come straight from the sender's server, so they
  wait unless the sender is allowed. *Show images* on a message always loads them (through the
  proxy when it is on); in *Only from contacts and allowed senders* the banner also offers *Always
  show images from this sender*. Mail whose images wait is not prefetched, so no server hears of
  it before you let it.
- **Blocked trackers**: when the image proxy removed tracking images from a message, the From line
  shows how many (on phones, only the icon). A click lists their hosts, with the name of the
  service when Rave knows it (Mailchimp, HubSpot, SendGrid and others). Click a host for its
  addresses, as text to read or copy, never as links, and what each one is: a possible tracker
  (going by its address), a hidden image or a tiny image. *Show* puts one image back in the
  message, for one removed by mistake; it loads through the proxy, but the sender may then be able
  to tell that you opened the message. The others stay blocked. The image stays in Rave's image
  cache, so the next time you open the message (or another with the same image) it is shown
  without asking the sender again. Images not loaded for 60 days are deleted from the cache, and
  then it is blocked again. Rave works the list out each time the message is opened and does not
  store it. Without the proxy Rave does not look for trackers, so nothing is shown.
- **Sender check** ([details](#sender-check)): a small shield on the From line shows whether the
  receiving mail server verified the sender (DKIM, SPF, DMARC), with the details on a click, and a
  warning above the message when the sender looks forged: DMARC failed, the display name borrows a
  contact's name, another address or one of your own domains, or the domain only looks like one
  you know (`paypa1.com`, `exarnple.org`, international letters). Never blocks anything.
- **Risky attachments and links** ([details](#risky-attachments-and-links)): an attachment of a
  kind often used in attacks (a program or script, a disk image, an Office file with macros, a
  disguised name, data that is not what it says, an archive with such a file inside) has a
  warning on it and asks before it is opened, downloaded or saved to Files; hovering or
  long-pressing a link shows where it really goes, and a link whose text shows another domain,
  or whose domain imitates a brand, asks before it opens. Never blocks anything.
- **Translating messages** ([details](#translating-messages)): by default in the browser, with
  Mozilla's language models that Rave's server downloads from Mozilla; the message's text does
  not leave your device. Only with a LibreTranslate server the administrator set up does it go
  to that server.
- Chat search: Rave holds the keys of your chat accounts on the
  server and decrypts messages there, so its chat search index (`DATA_DIR/<user>/tantivy-chat/`,
  next to the mail index) holds the plain text of encrypted chats and of files posted in them,
  as the mail index holds your mail. Whoever can read the data directory can read it. It is
  deleted when you disconnect a chat account (the whole index once none is left) and with the
  user.
- Rave keeps a few local usage counters per user: how many messages were sent, received,
  imported or deleted (and their total size), chat messages per network, tasks created and
  done, and similar, per month, plus sent mail and chat messages by weekday and hour. Only counts
  and sizes from a fixed list: no content, subjects, names or addresses. They stay in your own
  database, are never sent anywhere, are part of a user export and are deleted with the user.
  `INTERNAL_STATS=false` turns counting off for the whole server.
- In-browser [PGP](mail.md#pgp) (PGP/MIME and inline; [key lookups](#pgp-key-lookups)),
  [S/MIME](mail.md#smime) (signatures checked on the server, no private key needed; encrypted
  mail opened in the browser with your own certificate, its key sealed there; a signature
  inside is checked on the server from a digest, so the decrypted message never reaches it;
  revoked certificates told from [revocation lists](#smime-revocation-lists) only when the administrator turns that on),
  passkeys and TOTP. Passwords and tokens of connected accounts are stored
  encrypted (AES-256-GCM) under keys in the data volume and never sent to the browser.
- Files can be shared read-only with other users and by public link, with expiry, password,
  download limit and one place to remove them ([details](#public-links-to-files)).
- Several users: an administrator page to add users, reset passwords, disable, export a
  mailbox (Maildir) and delete with a 30-day grace period (in the stack).

## Data at rest

Rave does not encrypt what it keeps on disk; whoever can read its data directory can read the
mail in it. What lies where:

| What | Where | Encrypted |
|---|---|---|
| Mail, with the bundled Dovecot | its Maildir (the mail volume) | No |
| Mail, with an existing mail server | on that server, as it stores it | As that server does |
| The message cache, settings, contacts, calendars, tasks, notes (each user's SQLite database) | `DATA_DIR/<user>/` | No |
| The search indexes of mail, chat (plain text of encrypted chats too), Files and notes | `DATA_DIR/<user>/` | No |
| Files and their thumbnails | `DATA_DIR/<user>/files/` (or `FILES_DIR`) | No |
| Chat media and messages on the internal homeserver | its media store and database (the `matrix-data` volume) | Only what was end-to-end encrypted in the room |
| Passwords and tokens of connected accounts, the login kept for `BACKGROUND_WATCH`, sessions kept with `SESSION_PERSIST` | `DATA_DIR` | Yes (AES-256-GCM), with keys in the same data volume |

The encrypted rows protect against a database that leaks on its own (a copy, a backup of one
file), not against someone who can read the whole data volume, since the keys are there too.

For encryption at rest, put the data directory and the mail volume (or the whole disk) on an
encrypted volume: LUKS, ZFS native encryption, or a NAS's encrypted shares. That covers all of
the above at once, including the indexes and chat media, which encryption inside Rave would not.
Mail that stays encrypted on the server too is what [PGP](mail.md#pgp) and
[S/MIME](mail.md#smime) are for: the server keeps only the encrypted message.

## Who you can share with

Rave never lists its users to you. When you share a calendar, a file or a folder, the people
suggested are only those you already share something with (calendars and files in either
direction, and the other members of shared mailboxes you are in) and your own contacts; anyone
else has to be typed in full. A login that cannot be shared with is refused without saying why,
and many failed tries in a row are slowed down. Boards invite through chat,
where the chat server's own rules apply. AI agents (MCP) cannot read the sharing overview or the
suggestions.

## Public links to files

Public links ([sharing](files.md#sharing)) are pages on Rave's own address that anyone with the
link may open, so they are built not to give away more than the one item and never to run
what is in it:

- **The link**: 32 random bytes (256 bits), not guessable or listable. The server looks it up by
  its SHA-256, so the secret itself is never compared in the database; it is kept so the owner
  can copy the link again (whoever can read the server's data can read the files anyway). Every
  link that cannot be used (unknown, expired, removed, at its download limit, its item in the
  trash, its owner disabled, links off) gives the same answer.
- **Nothing runs from Rave's address**: downloads are always `attachment`, with `nosniff` and a
  sandboxing CSP (no script, a unique origin), whatever the file's type; an SVG or HTML file is
  saved, never shown. Only PNG, JPEG, GIF and WebP pictures whose first bytes match are shown
  in the page, sandboxed too. File names are shown as text.
- **Passwords** are stored as Argon2id. A correct one sets a cookie for that link only
  (`HttpOnly`, `SameSite=Strict`, its own path, 12 hours, never past the expiry) signed with a key
  derived from the stored hash, so a new password or none ends it. A password has at least 8
  characters. Each try is counted before it is checked, so tries sent together cannot get past
  the lock: every ten wrong ones in a row lock the link, the first time for 15 minutes, then for
  an hour each time until the right one is given (at most about 240 tries a day, and someone
  with the link cannot keep its recipients out for longer than an hour). Argon2id work for link
  passwords and for people outside Rave shares one cap on the server, two at once per core; a
  request that gets no turn within 3 seconds is answered 503 *try again shortly* with
  `Retry-After` and is not counted as a try. Tries are also limited per address (as sign-in).
- **Limits**: page and API requests per address; at most 200 live links per user; a download
  limit is checked and counted in one step, and with one set, partial (`Range`) downloads are
  not served, so they cannot get around it.
- **No traces**: the page and every answer are `no-store`, `no-referrer` and `noindex`; the
  app's service worker does not keep `/s/` pages; links contain no name or user. The server log
  notes links made, removed and locked, never the token; a request log at debug level would show
  paths, so keep it off in production.
- **Who may share**: not users on another mail server (`ALLOW_CUSTOM_MAIL_SERVERS`), so the server
  cannot become free public hosting for anyone with a mailbox elsewhere; never in the demo.
  Public links are off by default; an administrator turns them on with `FILES_PUBLIC_LINKS=true`,
  and setting it back to `false` turns links off for everyone (existing ones stop at once).
- **Audit**: each link's downloads and last access show under *Shared by me*; the server keeps a
  log of links and shares made, removed, opened (once an hour), downloaded and wrong passwords,
  without addresses, for 90 days.

Sharing with other users of the server is read-only: each request checks that the share is
yours and that the file is inside what was shared, in the owner's files, as they are now. An
address that does not exist and one that cannot be shared with get the same answer, and a user
who asks for ten such addresses in ten minutes must wait, so sharing is no way to list the
server's users.

## People outside Rave

People outside Rave ([files](files.md#people-outside-rave)) have accounts with no mailbox, so
they are kept away from everything but the files shared with them:

- **Default deny**: their sessions are marked as such, and the session check lets them reach
  only a short list of routes: their session, sign-out, *Shared with you* (list, folders,
  downloads, marks, new files, seen, the allowed tags, details, a file's text, search, previews, thumbnails and
  zips), their own name and password, their own sessions and their daily mail's switch. Every
  other API route answers 403 before it runs; a test walks the whole route table to keep it so.
  They have no user database, no IMAP or SMTP connection and no live updates, and Files only
  ever reads the owner's files inside what was shared.
- **Within the share**: every item a request names (file, folder, the files of a zip) must lie
  under the shared item with nothing on the way in the trash, checked in the owner's database on
  each request; a share taken back or turned off answers 404 for all of it. Search takes words
  only (never Files' search syntax, folders or saved views) and keeps only hits inside the share;
  tag filters only the tags the share lets them set. Document fields are left out of every
  answer when the owner turns them off for the share, and notes are never in one. Zips are
  capped (5,000 files, 4 GB, 500 picked items) and streamed, not stored.
- **Their sessions**: they list and end only their own sessions; which browser a session is from
  is kept in memory only (unknown after a restart). *Sign out everywhere else* ends their other
  sessions the way a password change does, and gives this browser a new session.
- **Each request is checked against the server database**: an account blocked, removed or turned
  off by everyone who shares with it, one whose inviters' own Rave accounts are all disabled, one whose password changed after the session began, and every outside session when
  `FILES_EXTERNAL_USERS` is `false`, end at the next request, also after a restart.
- **Mailboxes win**: the normal login never looks at outside accounts, and the outside sign-in,
  invitations and the password link refuse any address Rave knows has a mailbox (signed in
  before, listed by the user directory, or a shared mailbox). A browser holds mailbox accounts
  or one outside person, never both.
- **The invitation link**: 32 random bytes, stored only as SHA-256, used once (taken in one
  step), 7 days, replaced by *Send link again* and cleared by turning the person off or blocking
  them. It is sent only by mail and never shown to the user who shares, so one user cannot take
  over an account another user invited. A user who shares with someone another user invited
  first is shown only what happened since: not the other user's name for them, nor a password,
  sign-in or link from before. The page takes it out of the address bar at once and
  is `no-referrer` and `noindex`.
- **Passwords**: 10 to 256 characters, Argon2id. Sign-in answers the same for an unknown
  address, a wrong password and an account without a password, and does the same work (one
  Argon2id check, one count of a wrong password, for an unknown address under a placeholder); five wrong
  passwords from one address lock it out of that account for 15 minutes; wrong passwords for an
  address from anywhere slow its next sign-ins down (after three, half a second more each, at
  most 4 seconds, forgotten after 15 quiet minutes or a sign-in; never a lock); sign-in, the link and
  password changes are rate-limited per address. Their Argon2id checks share the server-wide cap
  of link passwords (a 503 with `Retry-After` when busy, not counted as a wrong password). Password only: passkeys and two-step
  verification are not offered to them yet, and *Only allow SSO* does not cover them (turn the
  feature off with `FILES_EXTERNAL_USERS=false` if only SSO may sign in).
- **Their own listener** (`FILES_EXTERNAL_BIND`): the same application behind a gate that answers
  404 for every route not on their list, before the route's own code or middleware runs, and for
  every page but theirs; it is built from the same list the session check uses, and a test walks
  the route table against it. Cookies there have names of their own (`ext_…`, and
  `__Host-ext_…` when they are Secure, so no other site of the domain can set them), sessions signed in there
  are taken only there (and the main address's only on the main address), and its sign-in
  limits are its own. Health there names only their sign-in and which previews the server can
  make (office files, HEIC pictures, video).
- **The link that turns the daily mail off**: the account id with an HMAC-SHA256 of it under a
  key of the server (`files_external_digest.key` in the data directory, made at first use),
  compared in constant time. It needs no sign-in and can do one thing only: turn off that
  account's daily mail about new files. Opening it shows a page that asks (`no-store`,
  `no-referrer`, `noindex`); only its form, a POST, turns the mail off, so a mail scanner that
  follows links changes nothing. It is rate-limited as sign-in is, and a wrong or another
  account's token gets the same answer.
- **Short sessions**: 30 minutes idle and 12 hours in all by default (`FILES_EXTERNAL_IDLE_MINUTES`,
  `FILES_EXTERNAL_MAX_HOURS`), also across a restart.
- **Limits**: a user can share with at most 100 people outside Rave, and send one of them the
  link again at most 3 times in 15 minutes (429 with `Retry-After` after that).
- **Audit**: invitations, password links sent again, first passwords, sign-ins, downloads, zips,
  views (at most one per file in 10 minutes), password
  changes, tags set or removed, turning off, removing and an administrator blocking or deleting are kept in
  the sharing log for the users who share with them (shown in their activity), and
  administrators' actions also in the administration log.

## Sender check

The shield next to the sender in the reading pane:

| Mark | Meaning |
|---|---|
| Green shield with a tick | A trusted server checked the message and DMARC passed (or, without DMARC, a DKIM signature of the From domain), or the message has a valid [S/MIME signature](mail.md#smime) made out to the From address. |
| Grey shield | A trusted server checked it, but nothing proves the sender (no DMARC, or a signature of another domain). |
| Grey shield with a question mark | Not checked: no results from a server Rave trusts. |
| Amber shield, and a note above the message | A warning (below). |

A click shows DMARC, each DKIM signature and SPF with their results and domains, which server
checked them and why Rave trusts it, and the S/MIME signature when it counts. An S/MIME signature
counts only when it is valid: the message is unchanged, the certificate leads to an authority the
server trusts and names the From address. It is one sign among the others, not more: a warning
still comes first, and any other S/MIME result (self-signed, expired, another address) adds
nothing to the shield (the S/MIME line above the message says what it found). Mail you sent yourself (in Sent or Drafts, or with a copy
there) has no shield; mail that only claims to come from your address (a classic of extortion
spam) is checked like any other, so a failed DMARC or "not checked" shows on it.

**Where the results come from.** Mail servers write what they found into an
`Authentication-Results` header (RFC 8601). Anyone can write such a header into the mail they
send, so Rave reads only the newest one (the topmost: each server adds its headers above the
ones already there), and only when it was written by a server Rave trusts:

- *Mail that arrives in your mailbox directly*: the server your administrator named in
  `TRUSTED_AUTHSERV_IDS` (see [configuration](configuration.md)), or one you trusted yourself. A
  message that is not checked shows which server wrote its newest header, with *Trust
  &lt;server&gt;*: do that only if it is the server that receives your mail. A server that writes
  no header of its own leaves the topmost one to the sender, which is why nothing is trusted
  until you or the administrator say so. A server that writes one header per check (OpenDKIM,
  OpenDMARC and an SPF milter each add one) has them read together: the headers right below the
  newest with the same server name, up to the first other header; a check already found is never
  replaced by one further down. Such a server should remove headers with its own name from
  incoming mail, as RFC 8601 asks (else a sender could add a check it did not write).
- *Mail fetched from another account* ([connected accounts](other-accounts.md)): Rave puts an
  `X-Rave-Fetched-From` line above each message it fetches, and right below it
  `X-Rave-Fetch-Token`, a random value made for that delivery and kept in the account's fetch
  record. The headers below them are the ones the account's own server wrote when the mail
  reached it there; the newest of those is read: Gmail's (`mx.google.com`) and Microsoft's (see
  below) are trusted without asking; for other providers *Trust &lt;server&gt;* applies to that
  account only. The message must be in that account's fetch record by its Message-ID *and* carry
  that delivery's token: a sender can write both lines into mail sent straight to you (and get
  the Message-ID into the record by sending the same message to your Gmail first), but cannot
  know the token. The results are the source's: what Google or Microsoft found when the message
  reached them, not a new check.

**Limits of the providers' results.**

- *Mail fetched by an earlier version of Rave* carries no token and shows as not checked.
- *Microsoft* (Outlook.com, Microsoft 365) writes its header without a server name, so it cannot
  be told from one a sender wrote by its name. Rave believes it only for a verified fetched
  message that also carries `X-MS-Exchange-Organization-AuthAs: Anonymous`: Exchange removes
  `X-MS-Exchange-Organization-*` headers from incoming mail, so only Exchange wrote it, and it
  marks mail from outside the organization, which Exchange always gives a header of its own.
  Mail from inside your organization, or from a server that drops these headers, shows as not
  checked. A header without a server name is never believed for mail that arrives directly.
- *Only the provider's newest header* is read for fetched mail, never several together.

A trusted server matches by name or by domain (`mx1.example.com` and `mx2.example.com`). *Stop
trusting* in the details takes it back. Rave does not verify DKIM itself when no header can be
used: the signing key would be looked up in the sender's DNS when you open the message, which
tells them when it was read, and keys are replaced over time, so older mail would fail. Such
mail shows as not checked.

**Warnings** (an amber note above the message; it still opens as usual):

- *DMARC failed* at a trusted server: the From domain's owner does not vouch for the message.
- *The name shows another address*: the display name holds an email address on another domain
  than the sender's (`"bob@example.org" <x@example.net>`; `"support@example.org"
  <noreply@example.org>` is fine).
- *The name is a contact's*: the display name is a contact's name but the address is none of
  that contact's, and not one you have written to.
- *The name mentions your domain*: one of your own domains (from your identities) appears in the
  name while the address is elsewhere (`"example.com IT support"`).
- *A look-alike domain*: the sender's domain is not one you correspond with but looks like one
  (your own domains, the domains of people you have written to and of your contacts) or like a
  short list of brands that phishing copies (PayPal, Apple, Google, Microsoft, Amazon and a few
  more): the same letters in another alphabet or with digits (`paypa1.com`, Cyrillic `а`,
  `rn` for `m`), one letter added, left out, changed or swapped in a name of five letters or
  more (`exampel.com`), or a brand under another ending (`paypal.co`). A known company's other
  country domain (`example.de` for `example.se`) is not flagged, nor is a sender on a brand or a
  well-known mail provider (`ymail.com` and `email.com` are not `gmail.com`). Letter pairs that
  look like one letter (`rn`, `vv`, `cl`) count only in names of six letters or more. Letters of
  two alphabets mixed in one name are flagged on their own.

The results are worked out each time a message is opened, from its stored headers, so they
follow your contacts and trusted servers as they change (the domains you correspond with are
kept in memory between messages and read again when your contacts or the addresses you write to
change). An `Authentication-Results` header is read up to its first 16 KB.

## Risky attachments and links

**Attachments.** When Rave fetches a message, it looks at each attachment's name, its declared
type and the first bytes of its data, and lists in a zip archive the names of the files inside
(only the archive's directory is read; nothing is unpacked). The reasons are kept with the
message, shown on the attachment (a warning sign, the reasons on hover and to screen readers),
and asked about before the file is opened, downloaded, saved to Files, edited or dragged out:
once per attachment, then it goes ahead. Files → Mail attachments asks the same. Rave does not scan files for viruses; these are the
kinds of file attacks use, not a verdict on the file. The rules (all in
`backend/src/messages/attachment_risk.rs`):

| Reason | When |
|---|---|
| Program | The name ends in `.exe`, `.scr`, `.com`, `.pif`, `.msi`, `.jar`, `.apk`, `.cpl`, `.xll`, `.msix`, `.appx`, `.pkg`, or a shortcut: `.lnk`, `.url`. |
| Script | `.bat`, `.cmd`, `.js`, `.jse`, `.vbs`, `.vbe`, `.wsf`, `.ps1`, `.hta`, `.reg`, `.sh`, and files that open others or run code: OneNote (`.one`), compiled help (`.chm`), library descriptions (`.library-ms`). |
| Disk image | `.iso`, `.img`, `.vhd`, `.vhdx` or `.dmg`: opened, it becomes a drive whose files skip Windows' "downloaded from the internet" mark. |
| Web page | `.html`, `.htm`, `.shtml`, `.xhtml` or `.svg`, or data that is a web page or an SVG picture whatever the name or type says: opened from the disk it runs in the browser, where a copy of a sign-in page asks for a password. |
| Office file with macros | `.docm`, `.dotm`, `.xlsm`, `.xltm`, `.xlam`, `.pptm`, `.potm` or `.ppsm`; and an old binary Word or Excel file (`.doc`, `.xls`, any name) whose directory has a VBA macro storage. Old PowerPoint files are not looked into. |
| Misleading name | A program, script, disk image or web page behind a harmless extension (`invoice.pdf.exe`, `invoice.pdf.html`, also with spaces between them). |
| Hidden characters | The name holds bidirectional controls (U+202A–U+202E, U+2066–U+2069, U+200E, U+200F, U+061C): `invoice[U+202E]fdp.exe` shows as `invoiceexe.pdf`. The name is checked, and shown, without them. Trailing dots and spaces are dropped too, as Windows does. |
| Disguised program | The data is a Windows, Linux or macOS program or a Windows shortcut (its first bytes say so), whatever the name or type says. |
| Not what it says | A picture, PDF or text file (by its extension, else its declared type) whose data is another kind: a PDF, a picture, a zip, RAR, 7z or gzip archive, an Office/OLE file or a disk image (a web page is the *Web page* reason). One picture format for another is fine. |
| Archive with a risky file | A zip archive (by name or type) with a file inside that one of the name rules above flags; the first such file is named. |
| Password-protected archive | A zip archive whose files are encrypted: noted, not asked about (the names inside are still checked). |
| Archive not checked | A 7z, RAR, tar (`.tar.gz` and the like), gzip, cab... archive, a zip that cannot be read or with more than 10,000 files, and a zip cached before this check (its data is not at hand): noted as not checked, never called safe, not asked about. |

A message cached before Rave had these rules is checked by its attachments' names when it is
opened. AI agents get the same reasons in `get_message` (`risks`).

**Links.** In the reading pane, hovering a link (or a long press on a touch screen) shows where
it goes: the real address also behind Rave's link proxy. An international domain is shown
decoded (`bücher.example`) unless it mixes alphabets in one name or is written to look like a
brand of the sender check's list (`pаypal.com` with a Cyrillic `а`, `paypa1.com`): then it is
shown in punycode (`xn--pypal-4ve.com`) with a warning. The server reads the links as the
browser does (the HTML's `href`s through an HTML tokenizer, so entities such as `&#49;` are
decoded, then the WHATWG URL parser, so `https:/\host`, tabs and percent-encoding in the host
come out as the browser has them), and judges the hosts with the
sender check's look-alike rules ([above](#sender-check)), counting only the same letters in
another alphabet or digits (one letter off is too often a real short-link domain such as
`apple.co`); an international name the server did not judge (a message decrypted in the
browser, or a link the browser reads otherwise) stays in punycode and asks before it opens. A
link whose text is itself an address or a domain on another site than the link goes to ("shows
example.com, goes to example.net"; `www.` and subdomains of the same site are fine; invisible
format characters in the text are ignored), and a link to a look-alike host, asks before it opens,
with both domains. Sites are told apart by the public suffix list where the server sends a host's
site (hosts under a suffix of several labels: `example.co.uk`, and shared hosting such as
`alice.github.io`, which is another site than `mallory.github.io`), else by the last two labels. Newsletters that
send every link through a tracking domain while showing their own address ask too. Plain-text
and HTML mail alike; the mail's own code never runs (the HTML is shown in a sandboxed frame
without scripts, which Rave's page listens to).

## Sender images

The message list (on phones, and on wider screens if you choose), the conversation and the
reading pane show a picture for each sender, from the first of these sources that has one
(Settings → Reading → Senders):

1. **Your contacts' photos** (on). Looked up in your browser from your own contacts; nothing is
   asked of anyone else.
2. **Brand logos (BIMI)** (on). The SVG logo a domain publishes at `default._bimi.<domain>`
   (`v=BIMI1; l=https://...`). Only for domains whose DMARC policy is enforcing (`p=quarantine` or
   `p=reject`, at 100 %; a subdomain without a record of its own follows its organisational
   domain's `sp=`), never for freemail domains (gmail.com, outlook.com, hotmail.*, yahoo.*,
   icloud.com, proton.me, gmx.*, ... where anyone can have an address).
3. **Gravatar and Libravatar** (off). The SHA-256 of the address: the domain's own Libravatar
   server when it announces one (DNS SRV `_avatars-sec._tcp`, asked on port 443 only, and only
   for new mail, see below), else Gravatar, else Libravatar, always with `d=404`.
4. **Website icons** (off). `/apple-touch-icon.png`, then `/favicon.ico` (the largest PNG inside
   it), then the icon the home page declares, on the address's domain and then its registrable
   domain; never for freemail domains.
5. Otherwise the coloured letter, as before.

**Relay senders.** Services that mail on someone's behalf from one shared address, with the
person's name as the display name ("Alex Doe <notifications@github.com>", "Sam Lee via
LinkedIn", "J. Smith (Jira)"), show the person's coloured letter (the colour from the name, the
suffixes "(via ...)", "(Google Docs)", "via ..." taken off) with the service's image, whatever the
address finds above, as a small badge in the corner. An address is a relay when it is one of the
known services (GitHub, GitLab, Atlassian, Bitbucket, Slack, Google Docs, Drive and Calendar,
Microsoft Teams and SharePoint, LinkedIn, Facebook, Discord, Figma, Notion, Trello, Asana, Linear;
`frontend/src/lib/relaySenders.ts`), or when your own mail has it with three or more clearly
different display names (no word in common; worked out on the server from the message index
and kept an hour, `GET /api/relay-senders`). Mail whose name is the service's own ("GitHub",
"github-actions[bot]", "LinkedIn Messages", the address) keeps the big logo. No contact photo is
looked for, as there is no address of the person's to match.

**When lookups happen, and what the outside learns.** Your browser only ever loads these images
from Rave. Rave's server does the lookups (through the same guarded client as the image proxy:
public addresses only, https on port 443 only on every redirect, no cookies or Referer, three
redirects at most) at two moments:

- **When new mail arrives** (synced from the last `IMAGE_PREFETCH_DAYS`, like the image proxy's
  prefetch), for its sender, in the background. This may ask the sender's own domain, a
  subdomain too: `_dmarc` and `default._bimi` TXT records, the BIMI logo, the Libravatar SRV
  record and server, the site's icons. The sender learns that the mail reached your server, at
  the time it arrived, not whether or when you read it.
- **When a row is shown** whose sender is not in the cache yet (older mail, another choice of
  sources, an entry that expired). Then only the **registrable domain** is asked (`example.com`
  for `news@u8f3a.mail.example.com`: its DMARC `sp=` policy, its BIMI record, its icons), never
  the subdomain, and Gravatar and Libravatar's own server, never the domain's Libravatar server
  (it would get the address's hash). A subdomain's own logo or icon is used only when it was
  found when mail from it arrived. What is still visible: the registrable domain's DNS servers
  (often only through your resolver's cache) and web server can see that the domain was looked
  up at that time, and Gravatar and Libravatar see the address's hash. A sender that
  gives every recipient its own domain can still tell from that when you looked at its mail,
  but not from a per-recipient subdomain or address of a shared domain.
- **When the Contacts view shows a contact without a photo of its own**: each of its addresses
  is looked up as for a row shown (registrable domain only), so with Gravatar and Libravatar on,
  the hash of **every address in your contacts** you scroll past goes to them, not only those of
  people who wrote to you.

Results are kept per user under the image cache: an image for 30 days, "none" for 7 days (1 hour
when a lookup failed). BIMI logos and site icons are kept once per domain, for every address
there; Gravatar per address. The cache is kept under 32 MB per user (the oldest entries go).
Lookups are limited: one at a time per domain over the server (other addresses wait for its
answer), six at a time over the server and two per user, and 2,000 new ones per user and hour
(rows, the conversation and the Contacts view together; as many again for new mail). A row whose lookup cannot start within a few seconds, or whose
user's hourly lookups are used up, shows the letter, nothing is remembered and it is asked
again on a later view. Gravatar and website icons tell those services about every sender you
look at, which is why they are off by default. `AVATARS_ENABLED=false` turns the lookups off for
the whole server; the public demo never makes them (contact photos only).

**Safety.** Only PNG, JPEG, GIF and WebP (recognised by their bytes, not the sender's
Content-Type) and BIMI's SVG are kept, at most 256 KB, served with `nosniff`, `no-referrer` and
`Content-Security-Policy: sandbox`. SVG logos are not passed through: they are parsed (no DTD or
entities) and written out again from an allow-list close to BIMI's SVG Tiny PS profile (shapes,
paths, gradients, text, plain styles). Scripts, event attributes, `foreignObject`, `image`,
animation, links to other documents, every `url()` except `#fragment`, CSS image functions
(`image-set()`, `image()`, `src()`, `element()`, `cross-fade()`) and anything with `://` are
dropped; a logo with more than 200 `<use>` is refused, and a `<use>` of a part holding a `<use>`
(copies of copies) is dropped. The pages only ever show them through `<img>`, where browsers run
no script anyway. Logos are not
rasterised: that would need an SVG renderer in the server for little gain once they are rebuilt
this way.

**Caveat (spoofing).** The logo is chosen by the From address and the domain's published BIMI/DMARC
records, not by whether that message passed DMARC. Requiring an enforcing DMARC policy means a
forged message from such a domain is rejected or sent to spam by a receiving server that checks
DMARC; if yours does not, a forgery that reaches the inbox would show the real domain's logo.
Verified Mark Certificates (`a=`) are not checked either, so a logo only says what the domain's
owner chose to publish, like a website's icon: a look-alike domain can publish a look-alike logo.

## PGP key lookups

Encrypting to someone, or checking a message they signed, needs their public key. For one of
your own addresses your own key is used (Settings → Security → PGP keys) and no one is asked.
Otherwise the browser asks the Rave server, which looks it up; the browser contacts no one else.

1. **WKD** (Web Key Directory): the address's own domain (`openpgpkey.<domain>`, then
   `<domain>`), over https, with the SHA-1 hash of the local part and the local part itself in
   the query. Only the recipient's own mail domain learns of the lookup.
2. **Public key servers** (`PGP_KEYSERVERS`, default `PGP_KEYSERVERS=keys.openpgp.org`), only
   when WKD has no key, and only for a user who has PGP keys of their own (Settings → Security
   → PGP keys): a user without keys never signs or encrypts, so opening signed mail does not send
   its sender's address to a key server (WKD is still asked). The Mailvelope key server
   (keys.mailvelope.com) is asked too when the administrator adds it. Both only publish keys
   whose address its owner confirmed. This sends the address in plain text to the key server,
   from the Rave server's IP address: the key server learns that someone on this server is
   writing to (or got signed mail from) that address. Lookups only happen for PGP: encrypting a
   message, or opening a signed or encrypted one. `PGP_KEYSERVERS=off` stops them.

Both use the same client: https only, no redirects, 10-second timeout, no private or local
addresses, and a size cap on the answer (64 KB for WKD, 256 KB for a key server). A key from a
key server is only used when one of its user IDs is the address (the browser checks with
OpenPGP.js), and Rave says where each key came from.

Key server answers are cached in the Rave server's memory, shared by all its users, so the same
address is not sent to a key server again and again: a key for an hour, "no key" for 15
minutes, at most 4096 addresses (the least recently used go first; a restart empties it). An
answer that says nothing (rate limited, a server error, a timeout) is not cached, and is not
taken as "no key": the next lookup asks again. WKD lookups are not cached.

## Translating messages

*Translate from …* in the reading pane ([mail.md](mail.md#translating-a-message)) works in one
of two ways, set by the administrator:

- **Bergamot (the default).** The message is translated in the browser, by Mozilla's engine as
  WebAssembly; its text is not sent anywhere. What leaves Rave's server is a download from
  Mozilla the first time a language pair is used on the server: the list of models and the
  pair's files, from `firefox.settings.services.mozilla.com` and
  `firefox-settings-attachments.cdn.mozilla.net`, over https, from the server's address. Mozilla
  learns that this server wanted that pair (as it learns from any Firefox), not which user, which
  message or any of its text. The browser gets the files from Rave's server, never from Mozilla.
  Which language a message is in is worked out in the browser too. Each file is checked against
  the hash Mozilla publishes with it (on the server, and again in the browser where it can).
  The page needs `'wasm-unsafe-eval'` in its Content-Security-Policy for the engine (it lets the
  page compile WebAssembly, not run `eval`); only scripts from Rave's server may run.
- **LibreTranslate** (`TRANSLATE_URL`): the paragraphs of the message go from the browser through
  Rave's server to the administrator's LibreTranslate server, and the translation back. Rave does
  not keep or log them; what that server does with them is its own. A message decrypted in the
  browser (PGP) is never sent there; it is not offered for translation then.

Nothing translated is stored on the server; the choice *Never for …* is kept with your other
reading settings. Cloud translation services (DeepL, Google, Microsoft) are not offered, as they
would get the text of your mail.

## S/MIME revocation lists

Checking whether an S/MIME signer's certificate was revoked means asking its authority, which
then learns something about this server's mail. Rave asks only when the administrator turns
`SMIME_CRL_FETCH` on, and then only for revocation lists (CRLs), never OCSP:

- A list is per authority (one list for all the certificates it issued), not per certificate,
  so fetching it names no sender. OCSP would name the certificate, and so the sender, on every
  check.
- Lists are never fetched when a message is opened. Opening a signed message only notes which
  lists its certificates name; the server fetches a new one after a random delay of up to an
  hour, and then on the list's own schedule (when its *next update* is due, at least daily)
  whether or not anyone reads mail, so the authority cannot tell when, or how often, its
  certificates' mail is read. It does learn, from the first fetch, that this server has seen
  one of its certificates. A list no certificate has named for 90 days is no longer fetched.
- Fetches come from the Rave server, never the browser, over http or https (the lists are
  signed by the authority, and one counts only when its signature checks out against the
  certificate's issuer), with the address checks calendar subscriptions use: no private or
  local addresses unless listed in `SMIME_CRL_ALLOWED_PRIVATE_HOSTS`, never cloud metadata
  addresses, timeouts, at most 32 MB a list.

Lists a signature carries itself are read without asking anyone, whether or not the setting is
on. See [S/MIME](mail.md#smime) for what the signature line then shows.

## Two-step verification and passkeys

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
Without an administrator who can, whoever runs the server does it
[on the command line](configuration.md#two-step-verification-from-the-command-line).
Passkeys need `WEBAUTHN_RP_ID` and `WEBAUTHN_RP_ORIGIN` ([configuration.md](configuration.md)).
The public demo turns the Security settings off.

## When someone else got into an account

A device was stolen, or someone knows the password and may have changed it.
Shut them out first and only then remove the second factor: the other way
round, the password they know is all they need.

1. **Set a new mail password.** With a user directory: Administration → Users →
   *Reset password*, which also signs the user out everywhere and revokes
   their app tokens. Otherwise set it where the mail server keeps its
   passwords; the old one is not needed there. Then end the mail connections
   that are still open (Dovecot: `doveadm kick <login>`).
2. **End the Rave sessions,** unless *Reset password* did. If the owner is
   still signed in somewhere: Settings → Security. If not, restart Rave; this
   signs everyone out, not only this user. With `SESSION_PERSIST=true` (as
   Rave's installers and example settings have it) sessions survive a restart,
   so remove the saved ones first:

   | Install | Commands |
   |---|---|
   | Docker stack, or the Rave image with `docker-compose.yml` | `docker compose exec rave sh -c 'rm -rf /data/sessions/*'`, then `docker compose restart rave` |
   | All-in-one image | `docker exec rave sh -c 'rm -rf /data/rave/sessions/*'`, then `docker restart rave` |
   | LXC, or a systemd unit of your own | as root: `rm -rf /var/lib/rave/sessions/*` (in your `DATA_DIR`), then `systemctl restart rave` |

3. **Remove the second factors.** They may have added a passkey or an
   authenticator app of their own: *Reset two-step*, or `remove-2fa`
   [on the command line](configuration.md#two-step-verification-from-the-command-line).
4. **Sign in and take away every other way in.** Set up two-step verification
   again. Under Settings → Security → Sign-in, disconnect single sign-on
   accounts you do not know: someone who linked their own signs in with it
   whatever the password is (*Reset two-step* removes these links,
   `remove-2fa` does not). Under Settings → Apps & access, remove what you do
   not know: a password set outside Rave does not revoke app tokens.
5. **Look for what they left behind.** A filter that forwards mail keeps doing
   so after a password change: check Settings → Filters, and any Sieve script
   on the mail server that Rave did not write. Also the webhooks, the other
   accounts and sender identities, the vacation reply, and what is shared from
   Files and calendars.
6. **Check the accounts elsewhere** that use this address: whoever reads the
   mailbox can reset their passwords. Look for such mails, in the trash too.
