# Roadmap

What Rave is missing compared with the clients people switch from (Gmail, Fastmail, Outlook,
Proton, Thunderbird, Roundcube, SnappyMail), roughly in the order it would be built. Ideas and
votes are welcome in the [issues](https://github.com/henrikekblad/rave/issues). What has shipped
is in the [changelog](CHANGELOG.md).

## Next

- **Home-server app stores**: submitted to the CasaOS/ZimaOS app store, the TrueNAS SCALE catalog
  and Unraid's Community Applications; umbrelOS has a community app store. Until they are
  listed, each installs by hand from the docs (Synology too, as a Container Manager project).
- **OpenPGP the way other mail programs expect it** (RFC 3156): the whole message signed or
  encrypted, attachments included, signatures that verify in Thunderbird, and decrypted messages
  shown with their files. In review.
- **Your own keyboard shortcuts**: change single keys on top of the Gmail, Outlook or Thunderbird
  set.

## Later

- **Outlook / Microsoft 365 mail through Microsoft Graph**, for tenants where IMAP is turned off.
- **Single sign-on (OIDC)** for signing in to Rave.
- **Invitations from CalDAV calendars**: mail invitations and updates to guests for servers that
  do not send them themselves (Radicale, Baïkal), and apply updates and cancellations that arrive
  by mail. (Google and Outlook calendars send them already.)
- **Sender trust**: show DKIM/SPF/DMARC results and warn about look-alike or external senders.
- **Select all matching** a search or folder, not just the loaded rows.
- **Mute thread**, follow-up reminders.
- **Export** a thread as mbox (a single message downloads as `.eml` from ⋯ More, or is forwarded
  as an attachment).
- **Offline reading** beyond the cached recent mail: a chosen folder kept on the device.
- **Large attachments as links**.
- **AI agents (MCP), next steps**: OAuth 2.1 so claude.ai connectors can use Rave's MCP server;
  **webhooks for new mail** (a signed HTTP POST to an address you choose when mail matching a
  rule arrives, with the message id but no content, retried until it is taken), so an agent or a
  tool such as n8n can act at once instead of polling, e.g. answering simple support questions
  and handing the rest to a person, with loop protection (`Auto-Submitted` on mail agents send;
  auto-replies, lists and no-reply senders never answered); a filter tool limited to filing and
  tagging (no forwarding); attachments and HTML in agent drafts; events with attendees, and
  creating events in connected calendars.

## Recently shipped

- **0.10:** apps for CasaOS/ZimaOS, umbrelOS, Unraid, TrueNAS SCALE and Synology (an all-in-one
  image with Dovecot), a first-run setup page, expandable conversations in the list and in
  search, download as `.eml`, new subfolders from a folder's menu, one login's mailbox on another
  IMAP server, and a copy of it here in case that server is lost (LXC).
- **0.9:** tasks (Rave's own, CalDAV and Google Tasks), contacts from CardDAV servers and Google
  Contacts, sender images, the Android app on Google Play.

## Maybe

- **Chat (Matrix) beside mail**, being explored: connect your existing Matrix account, with chats
  in Rave's search and notifications. Rave would not run a Matrix server. Opinions welcome in
  [Discussions](https://github.com/henrikekblad/rave/discussions).
- Rave as a CalDAV/CardDAV server for phones (today: connect them to the same CalDAV server).
- Tracker statistics, free/busy and shared calendars, accessibility settings
  (font size), more interface languages (11 today; see
  [Translating](docs/translating.md)).
