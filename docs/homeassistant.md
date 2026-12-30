# Rave on Home Assistant

Rave runs as a Home Assistant app (add-on) on Home Assistant OS and Supervised installs. The app
is the [all-in-one image](../deploy/aio/README.md), with Rave, its mailbox store (Dovecot),
Office previews and, if you turn them on, the chat and the document editors inside, and all data
in the app's own folder, which Home Assistant's backups include. It has an entry in Home
Assistant's sidebar and answers on a port of its own, **3011**, over http or, with your
certificate, https.

You need Home Assistant OS or Supervised on an amd64 or aarch64 machine (tested on Home Assistant
OS 18.4 with Home Assistant 2026.12), about 2.5 GB of free disk for the image (a 700 MB
download), and a few hundred MB of free memory. The defaults suit a small box such as Home
Assistant Green (4 GB of memory, 32 GB of storage): OCR, the chat and the document editors are
off until you turn them on. Measured on a 4 GB virtual machine, the whole app took 117 MB with a
user signed in, and 160 MB with the chat on (its server alone, no bridges).

## Installing

Rave's app is not in Home Assistant's own app store. Add its repository first:

1. *Settings* → *Apps* (*Add-ons* on older versions) → *Install app* (*Add-on store*), the **⋮**
   menu at the top right → *Repositories*.
2. Paste `https://github.com/henrikekblad/rave-homeassistant` and press *Add*, then close the
   dialog.
3. Find **Rave** in the list (the page may need a reload), open it and press *Install*. The
   first install pulls the image and takes a few minutes.
4. Turn on *Show in sidebar* if you like, look at the options (below; the defaults are fine) and
   press *Start*.

## First steps

1. Open **Rave** in the sidebar and press *Open Rave*, or open
   `http://<your Home Assistant address>:3011`. With no users yet Rave shows **Create the first
   administrator**.
2. The **setup code** is in the app's *Log* tab, between the lines `Rave first-run setup`. Copy it
   into the page, choose a login (`admin`, or an address such as `you@example.com`) and a
   password, and press *Create administrator*. Then sign in. The code changes on every start
   and works only while Rave has no users.
3. Add your mail accounts: Settings → My account → Accounts → *Add account*. A Gmail
   [app password](https://myaccount.google.com/apppasswords) works once the Google account has
   [2-Step Verification](https://myaccount.google.com/signinoptions/twosv) on.
4. More people: Settings → Administration → Users. An administrator needs two-step verification
   before that page opens; on a home network you can turn off **Administrators need two-step
   verification** in the app's options instead.

Rave's sign-in is its own: Home Assistant's users do not sign in to Rave, and a Rave user needs
no Home Assistant account. There is no SMTP server in the app: mail goes out through each
connected account's own server, as in the [all-in-one image](../deploy/aio/README.md).

## Why Rave opens on its own port

The sidebar entry uses Home Assistant's *ingress*, which shows an app inside Home Assistant's
page, under Home Assistant's address (`/api/hassio_ingress/<token>/`). Rave does not run there;
the sidebar shows a page with a button that opens Rave on its own port in a tab of its own.
Running Rave inside ingress would need it to give up protections it has on purpose:

- **Separate origins.** Under ingress, Rave's pages would share Home Assistant's origin. Rave
  shows mail from anyone, and Home Assistant keeps its sign-in tokens in that origin's storage:
  one flaw in the handling of a hostile message would then reach Home Assistant itself (your
  locks, alarm and cameras). On its own port, the browser keeps the two apart.
- **No framing.** Rave's pages refuse to be shown in a frame (`frame-ancestors 'none'` and
  `X-Frame-Options: DENY`) so that no other page can lay itself over them; ingress shows apps in a
  frame. Turning that off (`CSP_ENABLED=false`) is possible but not advisable.
- **Its address is fixed at build time.** The web app is a static build that expects to live at
  the root of its address, or under a path chosen when it is built (`BASE_PATH`); ingress puts it
  under a token that differs on every Home Assistant. Its pages, API calls, WebSocket, service
  worker, image proxy and attachment links would all point at Home Assistant instead.
- **Things tied to one address**: passkeys, the installed app (PWA), push notifications and the
  Android app each belong to one origin, the address you open Rave at
  ([Choose the address before you install](remote-access.md#choose-the-address-before-you-install)).

The sidebar page links to the public address if you set one (`public_url`), else to the host name
you opened Home Assistant by, with the port Home Assistant maps to Rave. Turn the port off
(*Network*) and the page says so.

## Options

| Option | Default | |
|---|---|---|
| HTTPS on Rave's port (`ssl`) | off | Serve port 3011 over https with the certificate below. Needed for passkeys, push notifications and installing Rave as an app, which browsers allow only over https |
| Certificate file, Private key file | `fullchain.pem`, `privkey.pem` | Files in Home Assistant's `/ssl` folder, such as the ones the Let's Encrypt or DuckDNS app writes. They are read at each start: restart the app after a renewal |
| Public address (`public_url`) | none | The address you open Rave at, `https://mail.example.com` (no path). It is the origin passkeys belong to (`WEBAUTHN_RP_ORIGIN`, `WEBAUTHN_RP_ID`), where links in invitation mails point, the page allowed to show the document editors, and what AI apps that sign in with OAuth use |
| OCR | off | Read scanned PDFs and photos for search (`OCR_ENABLED`); takes up to 1 GB of memory while it reads a file ([search](search.md#built-in-ocr)) |
| Office previews | on | Word, Excel, PowerPoint, OpenDocument and RTF attachments as a preview (`RAVE_OFFICE_PREVIEWS`); a few MB while idle, about 100 MB while converting |
| Files | on | Each user's own files next to the mail, 5 GB each ([Files](files.md)) |
| Administrators need two-step verification | on | `RAVE_ADMIN_REQUIRE_2FA` |
| Chat | off | The built-in chat server, for chat between Rave's users and the bridges ([Chat](chat.md)); about 50 MB more, and 10–20 MB per bridge |
| Chat bridges | none | WhatsApp, Signal, Telegram, Google Messages, Messenger, Instagram, Slack, LinkedIn, Bluesky, X. Telegram also needs `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` under *Other settings* |
| Document editors | off | Edit documents in Files ([editing](files.md#editing-beta)). They need an address of their own: turn on port 3104 under *Network*, and set the editors' address and the public address |
| Document editors' address (`editors_url`) | none | Where the browser reaches port 3104, e.g. `http://homeassistant.local:3104` |
| Home Assistant's MCP integration (`mcp_discovery`) | on | Offer Rave to Home Assistant's Model Context Protocol integration with an agent token ([below](#found-by-itself)). Off, the token is revoked and the integration removed |
| Rave user for Home Assistant (`mcp_user`) | the administrator | Whose mail, calendar and tasks the token reads, e.g. `alice@example.com`. That user must have signed in to Rave once |
| What Home Assistant may do (`mcp_scopes`) | read mail, calendar, tasks, contacts | The token's [scopes](mcp.md#scopes), from a short list that leaves out sending mail, changing files and filters, and the chat. Changing them makes a new token |
| Other settings (`env_vars`) | none | Any other setting from [configuration](configuration.md) or the [all-in-one image](../deploy/aio/README.md#settings), as a name and a value; they win over the options above. `HOST`, `PORT` and `DATA_DIR` are the app's own and left out |

A change takes effect when the app restarts (Home Assistant offers to restart it).

**Network** (the app's *Configuration* tab):

| Port | Default | |
|---|---|---|
| 3001/tcp | 3011 | Rave in the browser, the Android app and other devices. Change the host port here, or empty it to reach Rave only through a proxy app |
| 993/tcp | off | IMAPS for other mail apps ([below](#other-mail-apps-imaps)) |
| 3104/tcp | off | The document editors |

## HTTPS and use from outside

Without https Rave works in a browser on your home network. For the phone app, notifications,
passkeys and use away from home, give it an https address:

- **With Home Assistant's certificate.** If you already have one in `/ssl` (from the Let's
  Encrypt or DuckDNS app) for a name that points at Home Assistant, turn on `ssl`, set
  `public_url` to `https://<that name>:3011` and restart. Rave's port then speaks only https.
- **Tailscale, a VPN or Cloudflare Tunnel**, as for any home server:
  [Reaching Rave from outside your home](remote-access.md); set `public_url` to the address you
  get.
- **A reverse proxy app** (such as Nginx Proxy Manager) in front of port 3011 works as for any
  install ([reverse proxy](reverse-proxy.md)); add `TRUSTED_PROXIES` with the proxy's address
  under *Other settings*.

Choose the address before you set up passkeys and the phone app: both belong to it.

## Other mail apps (IMAPS)

To read the mailboxes with Thunderbird, Apple Mail or a phone's mail app, give 993/tcp a port
under *Network*. Users sign in with their Rave login and password. The certificate is
self-signed, made on the first start (expect a warning in the mail app). Plain IMAP is never
offered.

## Backups

Home Assistant's backups include the app with all of its data (`/data` inside the app: the
mail, Rave's databases and settings, Files, the chat, the keys that decrypt connected accounts),
so keep them as private as the mail. Left out, to keep them small: the image and preview caches
and the mail search index. After a restore, Rave builds the search index again from its
database the first time the user opens Rave, and then reads the attachments again for search in
the background; search may miss mail until then.

A restore does not keep the files' owners (everything comes back as root's): the app gives the
mail, Rave's data and the chat back to their users at its next start, and the log says so.

## Rave's MCP server and Home Assistant's MCP client

Rave has an [MCP server](mcp.md) for AI agents (`/api/mcp`), which Home Assistant's
[Model Context Protocol](https://www.home-assistant.io/integrations/mcp/) integration can use, so
that an Assist conversation agent can read your mail, calendar or tasks with the permissions you
give it.

### Found by itself

The app tells Home Assistant about Rave's MCP server (the *Home Assistant's MCP integration*
option, on by default):

1. Sign in to Rave once as the user Home Assistant should act for: the administrator, unless
   you name another user under *Rave user for Home Assistant*.
2. In Home Assistant, *Settings* → *Devices & services* shows **Discovered: Rave** (Model Context
   Protocol). Click *Add* (or *Configure*) and confirm.
3. Choose the Rave tools for your conversation agent (its options, *AI tools*).

Behind it, the app makes an agent token for that user with the scopes under *What Home
Assistant may do* (reading mail, the calendar, tasks and contacts to start with) and hands it to
Home Assistant through the Supervisor's discovery, with the address Home Assistant reaches the
app at on the Supervisor's own network (`http://<the app's host name>:3006/api/mcp`, port 3006
answering only Home Assistant, and only for `/api/mcp` and the chat messages of
[automations](#automations-webhooks-and-chat-messages)). No OAuth, public address or https is
needed for it. The token is kept in the app's folder (`/data/home-assistant/`), so a restart
sends the same one again; if it expires after 90 days unused, the next start makes a new one
and Home Assistant gets it by itself.

- **Other permissions:** change *What Home Assistant may do* and restart the app: it revokes the
  old token and hands Home Assistant a new one. Sending mail and the other scopes not in that
  list can be added to the token in Rave, under Settings → Apps & access, **Edit** (that asks for
  your password again); the app keeps such a change.
- **Revoking:** revoke the token named *Home Assistant* in Rave under Settings → Apps & access.
  At the app's next start Home Assistant's integration is removed as well, and no new token is
  made until you change the options above or turn the option off and on again. Turning the
  option off revokes the token and removes the integration at once (at the restart).

The app's log says what it did (`mcp: ...`), and why when it could not, for example while
nobody has signed in yet (it tries again every minute).

### With OAuth, at the public address

Home Assistant's own *Add integration* → *Model Context Protocol* signs in with OAuth instead: it
asks for the server's address, and for a client ID and secret when the server asks for a
sign-in. For Rave outside Home Assistant, or to approve each permission in Rave's page:

1. Rave needs an https address that Home Assistant reaches: set `public_url` to it, and add
   `MCP_OAUTH_ENABLED` = `true` under *Other settings* ([connecting with OAuth](mcp.md#connecting-with-oauth-claudeai-connectors)).
2. Register Home Assistant as an app, right before the next step (a registration never used is
   dropped after 30 minutes). Home Assistant sends you back through `my.home-assistant.io`:

   ```bash
   curl -s https://mail.example.com/api/oauth/register -H 'Content-Type: application/json' \
     -d '{"client_name":"Home Assistant","redirect_uris":["https://my.home-assistant.io/redirect/oauth"],"token_endpoint_auth_method":"client_secret_post"}'
   ```

   The answer has a `client_id` and a `client_secret`.
3. In Home Assistant: *Settings* → *Devices & services* → *Add integration* → *Model Context
   Protocol*, the address `https://mail.example.com/api/mcp`, then the client ID and secret.
   Rave opens and asks which permissions to give; leave sending off unless you mean it.
4. Choose the Rave tools for your conversation agent (its options, *AI tools*).

Treat it like any agent with access to your mail: the agent reads what it is allowed to, and
mail can contain instructions meant for agents. The connection shows up in Rave under Settings →
Apps & access, where it can be changed or revoked.

## Automations: webhooks and chat messages

Rave and Home Assistant's automations work together in both directions; the
[blueprints](../deploy/homeassistant/blueprints/README.md) are ready-made automations for both.

**Rave → Home Assistant (webhooks).** A Rave [webhook](webhooks.md) can call an automation's
webhook trigger, for example from a filter rule with *Notify a webhook*. The app lets Rave's
webhooks reach Home Assistant itself at `http://homeassistant:8123` (the name the Supervisor gives
Home Assistant on the apps' network, and its port, which the app asks the Supervisor for at each
start in case you changed it): it adds `homeassistant:8123` to `WEBHOOK_ALLOWED_PRIVATE_HOSTS`,
after any hosts you list there under *Other settings*. In Rave, give the hook the address
`http://homeassistant:8123/api/webhook/<webhook id>`. A Home Assistant that answers only https
(a certificate in its `http:` settings) is not reachable by that name, as its certificate is for
another one: give the hook the address the certificate is for, and list that host under *Other
settings*.

**Home Assistant → Rave (chat messages).** An automation can post a message as you in a chat in
Rave, so a WhatsApp, Signal or Telegram group bridged into Rave gets it from your account, with a
REST command ([Post to a chat room from an automation](mcp.md#post-to-a-chat-room-from-an-automation)).
From Home Assistant, the app answers at `http://<the app's host name>:3006/api/mcp/chat/send`,
the same port as the MCP server above, plain http on the Supervisor's network and only for Home
Assistant; it is there while *Home Assistant's MCP integration* is on (the default). With the
chat on, the app's log names the exact address (`chat: ...`). The token is not the one the app
makes for the MCP integration, which cannot send: in Rave, make an agent token with only *Send
chat messages* (Settings → Apps & access; Rave asks for your password again), and use it in the
REST command:

```yaml
rest_command:
  rave_chat_send:
    url: "http://<the app's host name>:3006/api/mcp/chat/send"
    method: post
    headers:
      authorization: !secret rave_chat_token   # "Bearer rave_…" in secrets.yaml
    content_type: "application/json"
    payload: '{"room": {{ room | to_json }}, "text": {{ text | to_json }}}'
```

## Updating

Home Assistant shows an update for the app when a new Rave release is out; it pulls the new
image and starts it with the same data. Back up first if you like (Home Assistant offers to).

## A shell when you need one

With `docker exec` on the host (a Supervised install, or Home Assistant OS's own console):
`docker exec -it <container> rave-aio users` lists the logins (`docker ps` shows the container's
name, which ends in `_rave`), and `rave-aio passwd you@example.com` sets a new
password when no administrator can sign in ([users without a shell](../deploy/aio/README.md#users-without-a-shell)).

## Support

Questions and ideas go to the [thread on the Home Assistant forum](https://community.home-assistant.io/t/rave-self-hosted-mail-calendar-and-chat-as-a-home-assistant-app-assist-via-mcp-mail-rules-to-automations-chat-from-automations-caldav-to-dos/1041644), problems to
[GitHub](https://github.com/henrikekblad/rave/issues).

## Making the app repository

For maintainers. `deploy/homeassistant/` is an app repository as Home Assistant reads one:
`repository.yaml` and the app in `rave/` (`config.yaml`, `Dockerfile`, `DOCS.md`, `icon.png`,
`translations/en.yaml`, and the start script and ingress page in `rootfs/`). Copy the folder's
contents to the root of a git repository Home Assistant can clone, such as
`henrikekblad/rave-homeassistant`, and push it.

`config.yaml` names the images `ghcr.io/henrikekblad/rave-ha-{arch}`, which the AIO workflow
(`.github/workflows/aio.yml`, job `homeassistant`) builds for amd64 and aarch64 on the release's
full AIO image and `release.yml` tags with the version; Home Assistant pulls the tag that is the
app's `version`, so nothing is built on the device. `scripts/release.sh after X.Y.Z` sets that
version (and the Dockerfile's `BUILD_FROM`) once the release is tagged. Without `image:` in
`config.yaml`, the Supervisor builds the Dockerfile itself, on top of the published AIO image;
that is how to try a change on a test Home Assistant: copy `rave/` into its local apps folder
(`/mnt/data/supervisor/apps/local/` on Home Assistant OS 18), remove the `image:` line, reload
the app store and install *Rave* from *Local apps*.
