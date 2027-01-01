<div align="center">

# Rave

**All your email and chats in one place, on your own server.**

[![CI](https://github.com/henrikekblad/rave/actions/workflows/ci.yml/badge.svg)](https://github.com/henrikekblad/rave/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Docker](https://img.shields.io/badge/docker-ghcr.io%2Fhenrikekblad%2Frave-blue)](https://github.com/henrikekblad/rave/pkgs/container/rave)

**[▶ Try the live demo](https://demo.rave.sensnology.se)** · [Docs](https://rave.sensnology.se/docs/) · [Install](https://rave.sensnology.se/setup) · [All features](https://rave.sensnology.se/docs/features) · [Compare](https://rave.sensnology.se/compare) · [Changelog](CHANGELOG.md)

</div>

<p align="center">
  <img src="docs/screenshots/desktop-inbox.webp" alt="Rave on the desktop in the dark theme: the Inbox expanded into its accounts, quick filters above the message list, and an open message" width="100%">
</p>

Rave is fast self-hosted webmail. It fetches mail from all your accounts into a mailbox on your
own server, sends through each of them, and searches the whole archive as you type. Calendar,
contacts, tasks, files, notes and, if you like, your chats sit next to the mail. No MX record, no
port 25: a self-hosted replacement for Gmail's *Check mail from other accounts*, which Google
removes in January 2027.

- **[Every address, one inbox](https://rave.sensnology.se/docs/other-accounts):** Gmail, Outlook.com, Fastmail and any IMAP or JMAP account, each
  sending through its own account. Imports from Gmail, Takeout, mbox and Outlook .pst.
- **[Search in milliseconds](https://rave.sensnology.se/docs/search):** one index over all folders, including the text inside PDF and
  Office attachments and scanned documents.
- **[Chats next to the mail](https://rave.sensnology.se/docs/chat):** WhatsApp, Signal, Telegram, Slack, Messenger and more, through
  bridges on your server.
- **[Calendar](https://rave.sensnology.se/docs/calendar), [contacts](https://rave.sensnology.se/docs/contacts), [tasks](https://rave.sensnology.se/docs/tasks), [files](https://rave.sensnology.se/docs/files) and [notes](https://rave.sensnology.se/docs/notes):** synced with Google, Outlook, CalDAV and CardDAV,
  booking pages and meeting polls, Kanban boards, and Rave as a server for your phone's apps.
- **Works with [AI agents](https://rave.sensnology.se/docs/mcp) and [Home Assistant](https://rave.sensnology.se/docs/homeassistant):** Claude and other MCP clients with the permissions
  you give them; filter rules that start automations, and automations that post to your chats.
- **[Private by default](https://rave.sensnology.se/docs/privacy-security):** remote images through a proxy, trackers dropped, PGP and S/MIME,
  passkeys. Rave sends nothing about your installation anywhere.

Runs as a [Docker stack](https://rave.sensnology.se/docs/install), [one container](https://rave.sensnology.se/docs/docker), a [Proxmox LXC](https://rave.sensnology.se/docs/proxmox), or an
app for [Home Assistant](https://rave.sensnology.se/docs/homeassistant), [Unraid](https://rave.sensnology.se/docs/unraid), [TrueNAS](https://rave.sensnology.se/docs/truenas),
[CasaOS](https://rave.sensnology.se/docs/casaos), [umbrelOS](https://rave.sensnology.se/docs/umbrel) and [Synology](https://rave.sensnology.se/docs/synology), or in front of
[the mail server you have](https://rave.sensnology.se/docs/mail-server). There is a PWA and an
[Android app](https://play.google.com/store/apps/details?id=se.sensnology.rave).

## Quick start

On a machine with Docker and about 1 GB of free memory:

```bash
git clone https://github.com/henrikekblad/rave.git
cd rave/deploy/stack
cp .env.example .env && $EDITOR .env  # at least RAVE_DOMAIN=mail.example.com
docker compose up -d
./rave-stack adduser you@example.com
```

Then open `http://127.0.0.1:3001`. HTTPS, backups and the other ways to run it are in the
[install guide](https://rave.sensnology.se/docs/install).

## Status

0.x and MIT licensed, used daily by its author on a 125,000-message archive; expect configuration
changes between minor versions. Developed with heavy use of AI coding agents, see
[AI_DISCLOSURE.md](AI_DISCLOSURE.md). Rave started as a fork of
[Rav](https://github.com/naust-mail/rav) (itself a fork of [oxi](https://github.com/c0h1b4/oxi)).

## Get involved

Questions and ideas go to [Discussions](https://github.com/henrikekblad/rave/discussions),
problems to [issues](https://github.com/henrikekblad/rave/issues/new/choose). Pull requests and
[translations](https://rave.sensnology.se/docs/translating) are welcome, see
[Development](docs/development.md). If Rave works for you, a ⭐ or
[sponsoring](https://github.com/sponsors/henrikekblad) helps.

<sub>Screenshots use a demo mailbox with made-up people, mail and chats. Gmail and Google are trademarks
of Google LLC; Outlook and Microsoft are trademarks of Microsoft Corporation. Rave is not
affiliated with either.</sub>
