# Rave

Rave is a self-hosted webmail: it collects the mail of your Gmail, Outlook.com, work and other
accounts into a mailbox of your own, with a calendar, contacts, tasks, notes, files and,
if you turn it on, chat. This app runs Rave with its mailbox store (Dovecot) and Office
previews in one container; everything it keeps is in the app's folder, which Home Assistant's
backups include.

The full guide: [Rave on Home Assistant](https://github.com/henrikekblad/rave/blob/main/docs/homeassistant.md).

## First start

1. Start the app and open **Rave** from the sidebar, then *Open Rave*. Rave opens on its own
   port, 3011, in a tab of its own (see the guide for why it does not run inside Home
   Assistant's page).
2. Rave asks for a **setup code**: it is in the *Log* tab, between the lines
   `Rave first-run setup`. Enter it, choose a login and a password, and create the first
   administrator.
3. Add your mail accounts under Settings → My account → Accounts.

Rave's sign-in is its own, separate from Home Assistant's.

## Options

- **HTTPS on Rave's port**, with a certificate and key from Home Assistant's `/ssl` folder:
  needed for passkeys, notifications, installing Rave as an app and the Android app.
- **Public address**: the address you open Rave at (`https://mail.example.com`), for passkeys,
  links in mails and the sidebar's button.
- **OCR**, **Chat** and its bridges, and the **Document editors** are off, to suit small
  machines such as Home Assistant Green; turn them on when you want them.
- **Home Assistant's MCP integration** (on): Home Assistant finds Rave by itself under
  *Settings* → *Devices & services* (Discovered), with an agent token that may read the mail,
  calendar, tasks and contacts of the administrator (or the user you name) once they have signed
  in to Rave. Revoke it in Rave under Settings → Apps & access.
- **Other settings**: any of Rave's settings by name, such as `SMTP_HOST` or `RAVE_ADMINS`.

Rave's webhooks may call Home Assistant's automations at `http://homeassistant:8123`, and
automations can post to your chats in Rave with a REST command; see the guide's *Automations*.

## Network

- **3001/tcp** (host port 3011): Rave for browsers, the Android app and other devices.
- **993/tcp** (off): IMAPS for other mail apps.
- **3104/tcp** (off): the document editors.

## Support

Questions and ideas: the [thread on the Home Assistant forum](https://community.home-assistant.io/t/rave-self-hosted-mail-calendar-and-chat-as-a-home-assistant-app-assist-via-mcp-mail-rules-to-automations-chat-from-automations-caldav-to-dos/1041644).
Problems: [GitHub](https://github.com/henrikekblad/rave/issues).
