# Roadmap

What Rave is missing compared with the clients people switch from (Gmail, Fastmail, Outlook,
Proton, Thunderbird, Roundcube, SnappyMail), roughly in the order it would be built. Ideas and
votes are welcome in the [issues](https://github.com/henrikekblad/rave/issues). What has shipped
is in the [changelog](CHANGELOG.md).

## Next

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
- **Export** a message or thread as `.eml`/mbox; forward as attachment.
- **Offline reading** beyond the cached recent mail: a chosen folder kept on the device.
- **Large attachments as links**.
- **AI agents (MCP), next steps**: OAuth 2.1 so claude.ai connectors can use Rave's MCP server;
  a filter tool limited to filing and tagging (no forwarding); attachments and HTML in agent
  drafts; events with attendees, and creating events in connected calendars.

## Recently shipped

- **0.9:** tasks (Rave's own, CalDAV and Google Tasks), contacts from CardDAV servers and Google
  Contacts, sender images, the Android app on Google Play.

## Maybe

- Rave as a CalDAV/CardDAV server for phones (today: connect them to the same CalDAV server).
- Tracker statistics, free/busy and shared calendars, accessibility settings
  (font size), more interface languages (11 today; see
  [Translating](docs/translating.md)).
