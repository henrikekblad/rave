<div align="center">

# Rave

**All your email and chats in one place, on your own server.**

[![CI](https://github.com/henrikekblad/rave/actions/workflows/ci.yml/badge.svg)](https://github.com/henrikekblad/rave/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Docker](https://img.shields.io/badge/docker-ghcr.io%2Fhenrikekblad%2Frave-blue)](https://github.com/henrikekblad/rave/pkgs/container/rave)

**[▶ Try the live demo](https://demo.rave.sensnology.se)** · [Website and docs](https://rave.sensnology.se) · [Install](https://rave.sensnology.se/docs/install) · [Proxmox](https://rave.sensnology.se/docs/proxmox) · [Features](https://rave.sensnology.se/docs/features) · [Changelog](CHANGELOG.md)

</div>

<p align="center">
  <img src="docs/screenshots/desktop-inbox.webp" alt="Rave on the desktop in the dark theme: the Inbox expanded into its accounts, quick filters (Unread, Starred, Attachments) above the message list, and an open message" width="100%">
</p>

Rave is blazingly fast self-hosted webmail: it fetches mail from all your accounts into a mailbox
on your own server, sends through each of them, and searches the whole archive as you type, like
Gmail, in milliseconds. Your calendars, contacts and tasks sit next to the mail, and with chat on,
so do WhatsApp, Signal, Slack, Telegram and Matrix. A self-hosted replacement for Gmail's *Check
mail from other accounts*, which Google removes in January 2027. No mail server
to expose: no MX record, no port 25.

**Try it first:** [demo.rave.sensnology.se](https://demo.rave.sensnology.se) is a live Rave with a made-up
mailbox of 2,000 messages, nothing to sign up for. It resets every hour.

**Status:** 0.x, MIT licensed, a fork of [Rav](https://github.com/naust-mail/rav). Developed with heavy use of AI coding agents: see [AI_DISCLOSURE.md](AI_DISCLOSURE.md). Used daily by its
author on a 125,000-message archive; expect configuration changes between minor versions.

## Features

The full list is in [docs/features.md](https://rave.sensnology.se/docs/features); how Rave compares with
Roundcube, SnappyMail, SOGo, Nextcloud and others is on [rave.sensnology.se/compare](https://rave.sensnology.se/compare).

### Mail and search

- **Instant search over everything:** results as you type across all folders, from Rave's own
  index (about 40 ms per search), including words inside PDF and Office attachments and scans.
- **Every address, one inbox:** fetch from Gmail, Outlook.com, JMAP servers (Fastmail, Stalwart)
  and any IMAP account; each address sends through its own account; spam reports, and if you like
  read and starred, go back to the source.
- **Account import:** a whole account once, from Gmail (All Mail, labels as tags) or any IMAP
  server (every folder), or just the inbox's last N days; or mail from a file (a Google Takeout
  archive, any mbox, .eml or an Outlook .pst) under Settings → Import & export
  ([moving to Rave](https://rave.sensnology.se/docs/moving-to-rave)).
- **Shared mailboxes:** one address such as `support@` that several people read and answer from,
  each with their own login and search ([shared mailboxes](https://rave.sensnology.se/docs/shared-mailboxes)).
- **Feels familiar:** keyboard shortcuts as in Gmail, Outlook or Thunderbird, with your own keys
  for any command, and a command palette that acts on what is open
  ([shortcuts](https://rave.sensnology.se/docs/keyboard-shortcuts)), a [split inbox](https://rave.sensnology.se/docs/mail#split-inbox) with Gmail's
  tabs (Primary, Promotions, Social…), the inbox by account, quick filters, sender images
  (BIMI logos, Gravatar, site icons, fetched by your server), 13 languages.
- **Private:** remote images through a proxy, tracking pixels dropped, warnings on risky
  attachments and links, PGP and S/MIME, passkeys and TOTP; connected accounts' passwords stored
  encrypted ([privacy and security](https://rave.sensnology.se/docs/privacy-security)).

<p align="center">
  <img src="docs/screenshots/global-search-desktop.webp" alt="Search everything (Ctrl+K) for Harbor, opened over Files: hits grouped under Mail, Chat and Files, the selected Word file showing the matching text from inside it" width="100%">
  <br><sub>Search everything (Ctrl+K): mail, chat and files at once, here a word found inside a Word file.</sub>
</p>

### Calendar, contacts and tasks

- **Calendar:** calendars of your own, shared with other users with free/busy, next to Google and
  Outlook calendars two-way, CalDAV servers and ICS subscriptions; recurring events and invitations;
  bookings found in mail; booking pages and meeting polls; and Rave as a CalDAV server, so your phone's calendar app
  syncs with it ([calendar](https://rave.sensnology.se/docs/calendar)).
- **Contacts and tasks:** contacts synced both ways with CardDAV servers (iCloud, Fastmail,
  Nextcloud...) and Google Contacts; tasks of Rave's own, from CalDAV servers and Google Tasks,
  and *Make task* from an email; any list as a Kanban board, also shared with other users, with
  comments and agents that can pick up cards; contacts and task lists on your phone over CardDAV
  and CalDAV ([contacts](https://rave.sensnology.se/docs/contacts), [tasks](https://rave.sensnology.se/docs/tasks)).

<p align="center">
  <img src="docs/screenshots/phone-calendar.webp" alt="The calendar on a phone in the dark theme: three days of week 50 with meetings, an all-day deadline and a task, above the bottom bar with Mail, Chat and Calendar" width="22%">
  &nbsp;
  <img src="docs/screenshots/desktop-calendar-week.webp" alt="Calendar week view in the dark theme" width="73%">
  <br><sub>The calendar on a phone and on the desktop, with your own, shared and connected calendars side by side.</sub>
</p>

### Files

Your own files and folders next to the mail, with versions, every mail attachment and chat file in
one place, *Save to Files* from mail and chat, search inside scans and photos with OCR, document
fields with payment details read from invoices, sharing also with people outside Rave, WebDAV,
and import from Google Drive or Paperless-ngx; optional in-browser editors for Word, Excel, PowerPoint, PDF and pictures (beta)
([Files](https://rave.sensnology.se/docs/files)).

<p align="center">
  <img src="docs/screenshots/files-phone.webp" alt="Files on a phone in the dark theme: recent files as a grid of thumbnails, a Photoshop poster, a scanned letter, a photographed receipt and Word and Excel pages" width="22%">
  &nbsp;
  <img src="docs/screenshots/files-desktop.webp" alt="Files on the desktop in the dark theme: the folder tree with Mail attachments and Chat files below it, and recent files as a grid of thumbnails of pictures, a PSD, PDFs and Word and Excel pages" width="73%">
  <br><sub>Files on a phone and on the desktop: attachments and chat files sit next to your own folders.</sub>
</p>

### Agents and automation

- **AI agents (MCP):** Claude and other MCP clients can search, read, draft replies and organise
  mail, also in shared mailboxes, and work with the calendar, tasks, notes and chats, with the permissions you give
  each token; sending is off unless you allow it ([how it works](https://rave.sensnology.se/docs/mcp)).
- **Home Assistant:** Rave runs as a Home Assistant app; filter rules can start automations,
  automations can post to your chats, Assist can read your mail, calendar and tasks, and task
  lists show as to-do lists
  ([Home Assistant](https://rave.sensnology.se/docs/homeassistant)).
- **Webhooks:** new mail, mail a filter rule picks out, chat messages and task changes sent to
  your own services
  ([webhooks](https://rave.sensnology.se/docs/webhooks)).

### On your phone, and where it runs

- **Phone and desktop:** an installable PWA with push notifications, and an
  [Android app on Google Play](https://play.google.com/store/apps/details?id=se.sensnology.rave)
  ([which does what](https://rave.sensnology.se/docs/apps)).
- **Runs where you do:** a Docker stack with a preconfigured Dovecot, an all-in-one image (also
  for Portainer), a Proxmox LXC, apps for Home Assistant, Unraid, TrueNAS, CasaOS and ZimaOS,
  umbrelOS and Synology, or Rave alone in front of the IMAP server you already have (Dovecot,
  Stalwart and others) ([install](https://rave.sensnology.se/docs/install)).

<p align="center">
  <img src="docs/screenshots/phone-list.webp" alt="Message list on a phone in the dark theme" width="30%">
  &nbsp;
  <img src="docs/screenshots/chat-phone.webp" alt="Chat on a phone in the dark theme: filters for people, groups and each network above one list of Slack, WhatsApp, Telegram, Signal and Matrix chats with unread counts" width="30%">
  &nbsp;
  <img src="docs/screenshots/tasks-phone.webp" alt="A task board on a phone in the dark theme: the Backlog column with cards, labels, due dates and blocked markers, and tabs for the other columns" width="30%">
  <br><sub>Mail, chat and tasks on a phone.</sub>
</p>

## Chat

Rave can also hold your chats, next to the mail and in the same app:

- **One list for every network:** WhatsApp, Signal, Telegram, Slack, Google Messages (SMS),
  Messenger, Instagram, LinkedIn, Bluesky and X through bridges the stack runs on your server, and
  your own Matrix account with end-to-end encryption. Filters for people, groups and each network.
- **Search across chats and mail:** every message, also in encrypted chats, and the text of files
  posted in them, from the same kind of index as mail search.
- **Like Slack:** reactions, threads, replies, edits, forwarding (also as mail), saved messages,
  *Remind me* as a task, a formatting bar, voice messages, and pictures that open large and zoom.
- **Notifications your way:** per chat (all, mentions, off), muted for a while, or off for a whole
  network or account; one unread count for mail and chat.
- **Your messages are yours:** what you write on your phone shows as you, with your own name and
  picture on each network.

Chat is in the published images and stays off until the administrator sets it up. The networks
need an internal Matrix homeserver with the bridges: the Docker stack's `chat` profile,
`rave-admin chat enable` on the Proxmox LXC / Debian install, or `RAVE_CHAT=on` in the
all-in-one image (Unraid, TrueNAS, Synology, Home Assistant); on any install users can connect
their own Matrix account when `MATRIX_EXTERNAL=on`. The
[chat guide](https://rave.sensnology.se/docs/chat) covers turning it on, signing in to each network, what each one
supports, what the server can see and the known limits.

<p align="center">
  <img src="docs/screenshots/chat-desktop.webp" alt="Rave's chat on the desktop in the dark theme: the chat list with People, Groups and network filters, and an open group chat with reactions, a thread reply and the composer's formatting bar" width="100%">
  <br><sub>A group chat with reactions and a thread, next to the list of every network's chats.</sub>
</p>

## Notes

A notebook next to the mail, inspired by Trilium: a tree of notes at any depth, tabs, a
jump box, Mermaid diagrams and tables, day notes with the day's agenda beside them, templates,
mail saved as a note, and an import of your Trilium export. More in [Notes](https://rave.sensnology.se/docs/notes).

<p align="center">
  <img src="docs/screenshots/notes-phone.webp" alt="Notes on a phone in the dark theme: the Launch plan note with its tag, the formatting bar, a Mermaid flowchart and a checklist, and the path bar showing the note is in two places, above the bottom bar with Mail, Notes, Calendar, Tasks and Files" width="22%">
  &nbsp;
  <img src="docs/screenshots/notes-desktop.webp" alt="Notes on the desktop in the dark theme: the tree with projects, meeting notes and the journal of day notes, three tabs, and today's day note with a checklist, a Mermaid flowchart and a table; beside it the day notes calendar and the day's agenda" width="73%">
  <br><sub>A note on a phone, and today's day note beside the day's agenda on the desktop.</sub>
</p>

## Quick start

On a machine with Docker and the compose plugin and about 1 GB of free memory:

```bash
git clone https://github.com/henrikekblad/rave.git
cd rave/deploy/stack
cp .env.example .env && $EDITOR .env  # at least RAVE_DOMAIN=mail.example.com
docker compose up -d
./rave-stack adduser you@example.com
```

Then open `http://127.0.0.1:3001`. HTTPS, users, connecting accounts, backups and moving in from
Gmail: the [stack guide](https://rave.sensnology.se/docs/install). Rave alone in front of your own IMAP server:
[docs/getting-started.md](https://rave.sensnology.se/docs/getting-started#rave-alone-in-front-of-your-imap-server).

## Documentation

Also on the web at **[rave.sensnology.se/docs](https://rave.sensnology.se/docs/)**.

- [Install the stack](https://rave.sensnology.se/docs/install) · [Getting started and running it](https://rave.sensnology.se/docs/getting-started) · [One container (Portainer, Docker)](https://rave.sensnology.se/docs/docker) · [Proxmox LXC / Debian without Docker](https://rave.sensnology.se/docs/proxmox) · [Home Assistant](https://rave.sensnology.se/docs/homeassistant) · [CasaOS and ZimaOS](https://rave.sensnology.se/docs/casaos) · [umbrelOS](https://rave.sensnology.se/docs/umbrel) · [Unraid](https://rave.sensnology.se/docs/unraid) · [TrueNAS SCALE](https://rave.sensnology.se/docs/truenas) · [Synology DSM](https://rave.sensnology.se/docs/synology)
- [Overview](https://rave.sensnology.se/docs/features) · [Mail](https://rave.sensnology.se/docs/mail) · [Shared mailboxes](https://rave.sensnology.se/docs/shared-mailboxes) · [Search, attachments and OCR](https://rave.sensnology.se/docs/search) · [Contacts](https://rave.sensnology.se/docs/contacts) · [Tasks and boards](https://rave.sensnology.se/docs/tasks) · [Privacy and security](https://rave.sensnology.se/docs/privacy-security) · [Keyboard shortcuts](https://rave.sensnology.se/docs/keyboard-shortcuts) · [Configuration](https://rave.sensnology.se/docs/configuration)
- [Browser, PWA and Android app](https://rave.sensnology.se/docs/apps) · [Android app and push](https://rave.sensnology.se/docs/android)
- [Accounts and sending](https://rave.sensnology.se/docs/other-accounts) · [Coming from Gmail or Outlook](https://rave.sensnology.se/docs/moving-to-rave) · [Single sign-on](https://rave.sensnology.se/docs/sso) · [Calendar](https://rave.sensnology.se/docs/calendar) · [Chat](https://rave.sensnology.se/docs/chat) · [Files](https://rave.sensnology.se/docs/files) · [Notes](https://rave.sensnology.se/docs/notes) · [Document editors](https://rave.sensnology.se/docs/document-editors)
- [Reverse proxy](https://rave.sensnology.se/docs/reverse-proxy) · [Remote access](https://rave.sensnology.se/docs/remote-access) · [Existing mail server](https://rave.sensnology.se/docs/mail-server) · [Virtualmin with Podman](https://rave.sensnology.se/docs/virtualmin)
- [AI agents (MCP)](https://rave.sensnology.se/docs/mcp) · [Webhooks](https://rave.sensnology.se/docs/webhooks) · [Unread badge API](https://rave.sensnology.se/docs/badge-api) · [Translating](https://rave.sensnology.se/docs/translating) · [Development](docs/development.md) · [Architecture](https://rave.sensnology.se/docs/architecture) · [Message bodies on the server](docs/body-cache.md)
- [Changelog](CHANGELOG.md) · [Limitations](https://rave.sensnology.se/docs/limitations) · [What Rave adds to Rav](docs/changes.md) · [Roadmap](https://rave.sensnology.se/roadmap)

## Support Rave

- **Ask, discuss or share your setup.** [Discussions](https://github.com/henrikekblad/rave/discussions) is for
  questions, ideas and how you run Rave. Planning a larger pull request? A short post there first saves time.
- **Report a problem.** [Open an issue](https://github.com/henrikekblad/rave/issues/new/choose).
  Leave out mail content and addresses; describe what you did and what you expected. Reports from
  setups other than the ones Rave is tested on (other mail servers, proxies, distributions) help most.
- **Suggest a feature.** [Open a feature request](https://github.com/henrikekblad/rave/issues/new?template=feature.yml);
  the [roadmap](https://rave.sensnology.se/roadmap) shows what is planned already.
- **Tell someone who needs it.** If Rave works for you, a word to a friend or in a forum where people
  are looking for a way off Gmail's "Check mail from other accounts" (gone in January 2027) is the
  best way for it to find its next testers.
- **Contribute.** Pull requests are welcome, for code as well as [translations](https://rave.sensnology.se/docs/translating); see
  [Development](docs/development.md).
- ⭐ **Star the repository.** Stars help other people leaving Gmail find Rave.
- 💖 **Sponsor.** [GitHub Sponsors](https://github.com/sponsors/henrikekblad) takes a one-time or monthly
  contribution towards development, support and running the push relay the Android app uses.

Rave sends nothing about your installation anywhere. See the [privacy policy](https://rave.sensnology.se/privacy)
for the Android app and the push relay.

## License

[MIT](LICENSE). Rave started as a fork of [Rav](https://github.com/naust-mail/rav) (itself a fork
of [oxi](https://github.com/c0h1b4/oxi)); the name is short for *Rav Extension*.

<sub>Screenshots use a demo mailbox with made-up people, mail and chats. Gmail and Google are trademarks
of Google LLC; Outlook and Microsoft are trademarks of Microsoft Corporation. Rave is not
affiliated with either.</sub>
