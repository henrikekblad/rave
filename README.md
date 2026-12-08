<div align="center">

# Rave

**Blazingly fast self-hosted webmail for all your email addresses.**

[![CI](https://github.com/henrikekblad/rave/actions/workflows/ci.yml/badge.svg)](https://github.com/henrikekblad/rave/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Docker](https://img.shields.io/badge/docker-ghcr.io%2Fhenrikekblad%2Frave-blue)](https://github.com/henrikekblad/rave/pkgs/container/rave)

**[▶ Try the live demo](https://demo.rave.sensnology.se)** · [Website and docs](https://rave.sensnology.se) · [Install](deploy/stack/README.md) · [Proxmox](docs/proxmox.md) · [Features](docs/features.md) · [Changelog](CHANGELOG.md)

</div>

<p align="center">
  <img src="docs/screenshots/desktop-inbox.webp" alt="Rave on the desktop in the dark theme: the Inbox expanded into its accounts, quick filters (Unread, Starred, Attachments) above the message list, and an open message" width="100%">
</p>

Rave fetches mail from all your accounts into a mailbox on your own server, sends through each of
them, and searches the whole archive as you type, like Gmail, in milliseconds. A self-hosted
replacement for Gmail's *Check mail from other accounts* and *Send mail as*, which Google removes
in January 2027. No mail server to expose: no MX record, no port 25.

**Try it first:** [demo.rave.sensnology.se](https://demo.rave.sensnology.se) is a live Rave with a made-up
mailbox of 2,000 messages, nothing to sign up for. It resets every hour.

<p align="center">
  <img src="docs/screenshots/phone-list.webp" alt="Message list on a phone in the dark theme" width="22%">
  &nbsp;
  <img src="docs/screenshots/desktop-calendar-week.webp" alt="Calendar week view in the dark theme" width="73%">
</p>

**Status:** 0.x, MIT licensed, a fork of [Rav](https://github.com/naust-mail/rav). Used daily by its
author on a 125,000-message archive; expect configuration changes between minor versions.

## Features

- **Instant search over everything:** results as you type across all folders, from Rave's own
  index (about 40 ms per search), including words inside PDF and Office attachments.
- **Every address, one inbox:** fetch from Gmail, Outlook.com and any IMAP account; each address
  sends through its own account's SMTP server; spam reports go back to the source.
- **Gmail import:** a whole account once (All Mail, labels as tags), or just the last N days.
- **Calendar:** Rave's own, Google and Outlook calendars two-way, CalDAV servers, ICS
  subscriptions, recurring events and invitations ([calendar](docs/calendar.md)).
- **Contacts and tasks:** contacts synced both ways with CardDAV servers (iCloud, Fastmail,
  Nextcloud...) and Google Contacts; tasks of Rave's own, from CalDAV servers and Google Tasks,
  and *Make task* from an email ([tasks](docs/tasks.md)).
- **Feels familiar:** keyboard shortcuts as in Gmail, Outlook or Thunderbird
  ([list](docs/keyboard-shortcuts.md)), the inbox split per account, quick filters, sender
  images (BIMI logos, Gravatar, site icons, fetched by your server), 11 languages.
- **AI agents (MCP):** Claude and other MCP clients can search, read, draft replies and organise
  mail with the permissions you give each token; sending is off unless you allow it
  ([how it works](docs/mcp.md)).
- **Phone and desktop:** an installable PWA with push notifications, and an
  [Android app on Google Play](https://play.google.com/store/apps/details?id=se.sensnology.rave)
  ([which does what](docs/apps.md)).
- **A Docker stack:** Rave, a preconfigured Dovecot and Apache Tika in one Compose file, or Rave
  alone in front of the IMAP server you already have.
- **Private:** remote images through a proxy, tracking pixels dropped, PGP, passkeys and TOTP;
  connected accounts' passwords stored encrypted.

The full list, benchmarks and a comparison with Roundcube: [docs/features.md](docs/features.md).

## Quick start

On a machine with Docker and the compose plugin and about 2 GB of free memory:

```bash
git clone https://github.com/henrikekblad/rave.git
cd rave/deploy/stack
cp .env.example .env && $EDITOR .env  # at least RAVE_DOMAIN=mail.example.com
docker compose up -d
./rave-stack adduser you@example.com
```

Then open `http://127.0.0.1:3001`. HTTPS, users, connecting accounts, backups and moving in from
Gmail: the [stack guide](deploy/stack/README.md). Rave alone in front of your own IMAP server:
[docs/getting-started.md](docs/getting-started.md#rave-alone-in-front-of-your-imap-server).

## Documentation

Also on the web at **[rave.sensnology.se/docs](https://rave.sensnology.se/docs/)**.

- [Install the stack](deploy/stack/README.md) · [Getting started and running it](docs/getting-started.md) · [Proxmox LXC / Debian without Docker](docs/proxmox.md)
- [Features](docs/features.md) · [Keyboard shortcuts](docs/keyboard-shortcuts.md) · [Configuration](docs/configuration.md)
- [Browser, PWA and Android app](docs/apps.md) · [Android app and push](docs/android.md)
- [Other accounts and sending](docs/other-accounts.md) · [Calendar](docs/calendar.md)
- [Reverse proxy](docs/reverse-proxy.md) · [Existing mail server](docs/mail-server.md) · [Virtualmin with Podman](docs/virtualmin.md)
- [Attachment search and OCR](docs/attachment-search.md) · [Message bodies on the server](docs/body-cache.md)
- [AI agents (MCP)](docs/mcp.md) · [Unread badge API](docs/badge-api.md) · [Translating](docs/translating.md) · [Development](docs/development.md)
- [Changelog](CHANGELOG.md) · [What Rave adds to Rav](docs/changes.md) · [Roadmap](ROADMAP.md)

## Support Rave

- **Report a problem or suggest something.** [Open an issue](https://github.com/henrikekblad/rave/issues/new).
  Leave out mail content and addresses; describe what you did and what you expected. Reports from
  setups other than the ones Rave is tested on (other mail servers, proxies, distributions) help most.
- **Tell someone who needs it.** If Rave works for you, a word to a friend or in a forum where people
  are looking for a way off Gmail's "Check mail from other accounts" (gone in January 2027) is the
  best way for it to find its next testers.
- **Contribute.** Pull requests are welcome, for code as well as [translations](docs/translating.md); see
  [Development](docs/development.md).
- ⭐ **Star the repository.** Stars help other people leaving Gmail find Rave.
- 💖 **Sponsor.** [GitHub Sponsors](https://github.com/sponsors/henrikekblad) takes a one-time or monthly
  contribution towards development, support and running the push relay the Android app uses.

Rave sends nothing about your installation anywhere. See the [privacy policy](https://rave.sensnology.se/privacy)
for the Android app and the push relay.

## License

[MIT](LICENSE). Rave started as a fork of [Rav](https://github.com/naust-mail/rav) (itself a fork
of [oxi](https://github.com/c0h1b4/oxi)); the name is short for *Rav Extension*.

<sub>Screenshots use a demo mailbox with made-up people and mail. Gmail and Google are trademarks
of Google LLC; Outlook and Microsoft are trademarks of Microsoft Corporation. Rave is not
affiliated with either.</sub>
