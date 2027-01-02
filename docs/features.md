# Overview

<p align="center">
  <img src="screenshots/desktop-inbox.webp" alt="Rave on the desktop in the dark theme: the Inbox expanded into its accounts, quick filters (Unread, Starred, Attachments) above the message list, and an open message" width="100%">
</p>

<sub>Screenshots are from the [public demo](https://demo.rave.sensnology.se): a made-up mailbox
with made-up people, reset every hour.</sub>

## Why Rave

Many people use Gmail as the one place for all their mail: it fetches the work address and the old
ISP account, and *Send mail as* answers from the right address. According to
[Gmail Help](https://support.google.com/mail/answer/17101213) (updated 16 December 2026), Gmail on
the web removes POP fetching from other accounts and Gmailify in January 2027. *Send mail as*
through other providers stays: Google withdrew that part of the change. Google's suggested replacements are the Gmail mobile app, each provider's own
app, or a mail client that connects to every account over IMAP and SMTP. Rave is such a mail
client, in the browser and on your own server:

- **One inbox for every address.** Rave fetches your Gmail, Outlook.com and work accounts into a
  mailbox you own and replies through the account each message belongs to.
- **Search as you type** over the whole archive, including words inside attachments.
- **An app on phone and desktop** with push notifications for new mail.

Already run a mail server (Dovecot, mailcow, Mailu, [Stalwart](mail-server.md#stalwart))? Rave also works on its own in front of it,
in place of Roundcube or SnappyMail. It is not a mail platform: it connects to the server you have.

## What it does

A short tour; each part has a page of its own with the details.

### Connected accounts

Rave fetches mail from your other accounts (Gmail, Outlook.com, a work account, any IMAP or JMAP
server such as Fastmail or Stalwart) into the mailbox you own, keeps an inbox per account, reports
spam back to the source, can keep read, starred and answered in step with it in either direction,
and sends each address through its own account's server, or one you choose. One Accounts page lists every
account (mail, calendars and contacts, chat networks, Immich) as a compact row with one **+ Add**
for every kind. A whole account can be imported once, or mail from a file (a Takeout archive, an
mbox or an Outlook .pst) under Settings → Import & export. More in [Accounts](other-accounts.md)
and [Coming from Gmail or Outlook](moving-to-rave.md).

<p align="center">
  <img src="screenshots/desktop-accounts.webp" alt="Settings, Accounts in the dark theme: one compact row per account (the mailbox, Gmail switched off, Lumen &amp; Pine checked a minute ago, and an outgoing server with two addresses), a calendar subscription, the Import &amp; export shortcuts and the + Add button" width="100%">
</p>

### Mail

Conversations as a tree or one row per conversation, a compose window you can move, attachment
and PDF previews, quick filters, a [split inbox](mail.md#split-inbox) with Gmail's tabs, Gmail's [inbox types](mail.md#inbox-type) (*Unread first*, *Starred first*, sections of saved searches, tags or accounts),
selecting thousands of messages at once, *All Sent* and *All Archive* across shared mailboxes,
mute and follow-up reminders, [translating a message](mail.md#translating-a-message) in the browser, tags that other mail programs see, PGP and S/MIME, and filters
(which can also save attachments to Files or notify a webhook) and a vacation reply that keep
working while no Rave window is open. Shared mailboxes such as `support@` show who is reading or replying and who a
conversation is assigned to ([Shared mailboxes](shared-mailboxes.md)). More in [Mail](mail.md).

### Search

Ctrl+K searches mail, chats, files, contacts, events and tasks at once, as you type, with the
words inside attachments, scans and photos. More in [Search](search.md), and below: [how fast is
search?](#how-fast-is-search)

### Calendar

Calendars of your own, shared with other users (also as free/busy only), next to your Google,
Outlook and CalDAV calendars and the calendars you subscribe to: invitations sent and answered in
mail, reminders as notifications, events dragged to a new time, a side panel with mini months on
wide screens, bookings for flights, trains and hotels found in mail, booking pages where
others book your free time, and meeting polls where a group finds a time that suits everyone. Your phone's calendar app syncs with Rave over CalDAV. More in
[Calendar](calendar.md).

### Contacts

One address book of your own contacts, CardDAV address books and Google Contacts, both ways, with
vCard and CSV import and export, filters, and duplicates found and merged; your phone syncs
them over CardDAV. More in [Contacts](contacts.md).

### Tasks

Lists of Rave's own, CalDAV task lists and Google Tasks; any list as a Kanban board, and boards
shared with other people over chat, with comments and what changed since you last looked. Phone
apps (Apple Reminders, Tasks.org with DAVx⁵) and Home Assistant see your lists over CalDAV. More
in [Tasks and boards](tasks.md).

### Sharing

Calendars, boards, files and shared mailboxes are shared with one dialog: the same people
suggestions (those you already share with and your contacts, never a list of the server's
users), the same access names (*Busy times only*, *Can view*, *Can edit*, *Can manage*,
*Owner*; each kind offers only those it has) and a link to all your sharing. Settings →
**Sharing** shows everything shared with you and everything you share in one place, with your
public links, and where each kind is shared from.

### Files

Your own files next to the mail, when the administrator turns Files on: folders, versions, a
trash, the same tags as mail, search inside documents and scans, document fields with payment
details read from invoices, every mail attachment and chat file in one place, sharing (also with
people outside Rave), a WebDAV mount, PDFs signed and sent back, Immich photos, an import from
Google Drive or Paperless-ngx, and editors for Word, Excel, PowerPoint, PDF and pictures
(beta). More in [Files](files.md), and [editing](files.md#editing-beta).

### Notes

A notebook next to the mail, inspired by Trilium: a tree of Markdown notes at any depth
where one note can be in several places, tabs, a jump box (Ctrl+J), a slash menu, tables, code
blocks and Mermaid diagrams, links between notes with backlinks, the same tags as mail, templates,
a journal of day notes with the day's agenda beside them, revisions, a trash, attachments (also
from Files and Immich), search, mail saved as a note, an import of your Trilium export and AI
agents that read and write notes you have not hidden from them. More in [Notes](notes.md).

### Chat

WhatsApp, Signal, Telegram, Slack and other networks, and your own Matrix account, next to your
mail, with one search, one unread count and one set of notifications. More in [Chat](chat.md).

<p align="center">
  <img src="screenshots/chat-desktop.webp" alt="Rave's chat on the desktop in the dark theme: the chat list with People, Groups and network filters, and an open group chat with reactions, a thread reply and the composer's formatting bar" width="73%">
  <img src="screenshots/chat-phone.webp" alt="The chat list on a phone in the dark theme: chats from several networks with their icons, unread counts and the latest message of each" width="22%">
</p>

### Phone and desktop

An app to install on the desktop and on Android, push notifications with no window open, a phone
layout with swipe actions and a bottom tab bar, and [keyboard shortcuts](keyboard-shortcuts.md)
in the Gmail, Outlook or Thunderbird set. More in [Browser, PWA and Android app](apps.md).

Settings → Notifications holds every kind in one place: mail (with its folders and muted
conversations), chat (per network and sign-in, and the chats with their own notifications),
calendar and task reminders, boards (each shared board's level) and notices about your account,
each with its own switch; the devices that get notifications; sound and pictures; and *Do not
disturb* between two times or *for a while*, on every device (reminders still come). Notifications
are worded in your language: the one you picked under Appearance, else your browser's.

<p align="center">
  <img src="screenshots/desktop-notifications.webp" alt="Settings, Notifications in the dark theme: two muted conversations with Unmute, the Chat switch with a muted chat, Calendar and tasks reminders, and Boards, each with its own switch" width="80%">
</p>

### Privacy and security

Remote images through Rave's proxy with the blocked trackers shown, a sender check on every
message, warnings on risky attachments and misleading links, passkeys and two-step verification,
and connected accounts' passwords stored encrypted. What Rave keeps on disk, and how to encrypt it
at rest, is in [Data at rest](privacy-security.md#data-at-rest). More in [Privacy and
security](privacy-security.md).

### Agents, webhooks, Home Assistant and languages

- AI agents: Claude Desktop, Claude Code and other MCP clients can search your mail, read
  threads, look at pictures and files in it, write drafts for you to review, organise mail, use the calendar, tasks and contacts, and
  read your vacation reply, filters and tags, and make filters that file and tag mail, with a token
  whose permissions you choose and an activity log ([MCP](mcp.md)). A token with *Send chat
  messages* lets a script or automation post in a chat as you.
- Webhooks: tell Home Assistant, n8n or your own script when new mail or a chat message arrives
  or a filter rule picks out a mail (signed, retried and never with the content; the receiver
  reads the message through MCP), or when a task or board card is added, changed, done or deleted
  ([webhooks](webhooks.md), example in [contrib/webhook-mcp-mail](../contrib/webhook-mcp-mail/)).
- Home Assistant: Rave runs as a Home Assistant app, Assist reads your mail, calendar and tasks
  through Home Assistant's MCP integration, and blueprints connect filter rules and chats to
  automations ([Home Assistant](homeassistant.md)).
- 13 languages: English, Swedish, Danish, German, Spanish, Finnish, French, Italian, Norwegian
  (bokmål), Dutch, Brazilian Portuguese, Russian and Simplified Chinese. Automatic follows the browser, or choose one under
  Settings → Appearance ([translations welcome](translating.md)).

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

## Compared with other webmail

The [comparison page](https://rave.sensnology.se/compare) sets Rave next to Roundcube,
SnappyMail, plMail, MailFlow, SOGo and Nextcloud, with Gmail and Fastmail as hosted references:
mail, apps and notifications, calendar and contacts, chat, tasks and boards, files, notes, AI
and automation, and install and administration.
Every cell links to where its answer comes from, and which plugin or app it needs when it is not
built in.

More: [what Rave adds to Rav](changes.md) · [roadmap](https://rave.sensnology.se/roadmap) · [changelog](../CHANGELOG.md)
