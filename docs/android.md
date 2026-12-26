# The Android app (server side)

The Rave Android app is a small native shell around your server's Rave: you enter your server's
address, sign in as usual, and use the same web app. What the app adds needs a little from the
server, described here: notifications through a push relay, the bridge between the page and the
app, and OAuth sign-ins that work from inside the app.

The PWA does not need any of this: installed from Chrome on Android (or used in any browser) it gets
notifications through Web Push, with no relay. The app and the PWA can be used side by side; what
each can do is compared in [apps.md](apps.md).

## Notifications: `NATIVE_PUSH_RELAY`

Android apps receive push through Firebase Cloud Messaging (FCM), which needs the app publisher's
credentials. Your server does not hold those; a **push relay** does. It is a small stateless
service that knows the app's FCM credentials and nothing else.

```
NATIVE_PUSH_RELAY=https://push.rave.example
```

The address above is a placeholder: the public relay's real address is announced with the app.
It must be `https://` (plain `http://` is accepted only for `localhost`/loopback, a relay on the
same machine), and redirects from the relay are never followed.
When set, `/api/health` lists the `native_push` capability and gives the relay's address as
`native_push_relay` (the app registers there before it signs in).
Empty (the default) or `off`: push to the app is off; `/api/health` then does not list the
`native_push` capability and the app says the server does not send notifications. Everything else
in the app works without it.

### How it works

1. The app registers its FCM token with the relay and gets an opaque `push_ref` (the token sealed
   with a key only the relay has; the relay stores nothing).
2. The app makes its own Web Push key pair (P-256 key and 16-byte auth secret) and registers
   `{device_id, push_ref, p256dh, auth, name}` with your server (`POST /api/push/native`, with its
   session). Rave first asks the relay whether the ref works (`/v1/push/check`, below). The device
   shows up in Settings → Notifications → *Devices that get notifications* with its name, where it
   can be removed.
3. When Rave would send a Web Push (new mail, a calendar reminder, a returned snooze, the test
   notification), it encrypts exactly the same payload for the app's key (RFC 8291 `aes128gcm`, as
   for a browser), pads it to a fixed size, base64url-encodes it and posts it to the relay with the
   ref and a kind (`mail`, `calendar`, `test`, `badge`).
4. The relay sends a data-only FCM message to the phone (high priority; `badge` at normal
   priority); the app decrypts and shows the notification. Tapping it opens the message.

### Sound and language

The app's sound and vibration follow Android's notification channels (Mail, Chat, Calendar,
Tasks), set in Android's settings for the app; Settings → Notifications says so instead of
showing a sound switch. Titles and texts come from the server in the user's language (the one
picked under Appearance, else the browser's last seen); the service worker's `lang` and
`count_titles` are left out of the app's payload, and the app words reminder times and stacked
mail counts in the phone's own language.

### The unread count on the app icon

Mail pushes (new mail, a returned snooze) carry `unread`: the user's unread count as the tab
title counts it (subscribed folders except spam, trash, drafts and sent, as
[`/api/badge`](badge-api.md); with chat on, plus the unread chat messages the Chat icon counts),
read when the push is sent. The app numbers its mail notification with it, which is what Android
launchers show on the icon.

When the count changes **without** new mail (mail read, deleted or moved elsewhere, also from
another client), Rave sends the user's app devices a **badge push**: kind `badge`, payload
`{"kind":"badge","unread":N,"title":"","body":"","tag":"rav-badge","hash":"#/mail/INBOX"}`, padded
and encrypted like any other. Any mail event (sync, flags, folder counts) asks for one; it goes
5 s later (so one sync's events and a following mail push come first), at most once per user every
30 s and 40 times per hour (the relay allows 60 pushes per device and hour, burst 10; mail pushes
need the rest), with the count as it is when it goes, and only when it differs from the count the
devices last got (by a badge or a mail push). Changes in between are folded into the next one.
Browsers never get badge pushes (an open page sets its own badge). Not sent while both mail and
chat notifications are off for the user (chat counting only where the user has chat). The app shows nothing for a badge push: it renumbers its mail notification,
or removes it at 0 (see the app's README).

While the app is open, the page also sends it the count over the bridge (`unread`, below), so
reading mail in the app updates the icon at once.

### Buttons on notifications

The app's notifications have buttons that act without opening Rave (#170):

- **Mail**: the buttons chosen in Settings → Mobile → *Notification buttons* (up to three, in
  that order; *Reply*, *Mark as read* and *Archive* unless changed), so *Delete* can take
  *Archive*'s place. *Mark as read* marks the mails the notification lists. *Reply* (a plain-text
  reply typed in the notification), *Archive* and *Delete* (to the trash, never for good) are
  only on a notification about one mail; one about several has only *Mark as read*, if chosen.
  The server sends the choice in each mail push (`mail_actions`); from a server older than the
  setting the app shows Reply, Mark as read, Archive and Delete as before (phones show the first
  three, a watch all four). A reply goes as the web's Reply writes it: to the
  Reply-To or the sender, `Re:` subject, `In-Reply-To` and `References`, the original quoted
  below *On <date>, <sender> wrote:* in the user's language (the date in the calendar's time
  zone), from the identity the web would pick, through the Outbox after the undo-send delay; it
  also marks the mail read. Mail in a shared mailbox's folder cannot be answered this way (the
  server refuses it and the app says it could not; answer it in Rave). Since the notification does
  not show who the reply goes to, the server also refuses a quick reply that would go to more than
  one address, or to an address at another domain than the original sender's (a Reply-To
  elsewhere, as a forged sender would set): `QUICK_REPLY_OPEN_IN_APP`. The app then says it could
  not, shows the notification again, and the mail is answered in Rave, where the recipient shows.
  *Archive* and *Delete* on mail in a shared mailbox use that mailbox's own Archive and Trash,
  never the member's; when the mailbox has none the server refuses (`SHARED_MAILBOX_NO_FOLDER`).
- **Chat**: *Reply* (shown in the conversation as yours once sent) and *Mark as read* (up to that
  message).
- **Calendar**: *Snooze 10 min* hides the reminder and shows it again on the phone ten minutes
  later (an inexact alarm: Doze may hold it back a little). A task's reminder or a board card's
  notice: *Done* completes the task.

Mail pushes name their folder and mails (`folder`, `uids`: the latest one, or for a push about
several the newest unread ones up to it), chat pushes their message (`event`), and every push
whose account it is (`account`, a short key of the login, as for `rooms`). The app sends the
request itself with the WebView's cookies, `X-Requested-With` (Rave's CSRF check) and
`X-Active-Account` for the signed-in account whose key matches (`GET /api/auth/accounts`): mail to
`POST /api/push/actions/mail` (`{action: read|archive|trash, folder, uids}`) and
`/api/push/actions/reply` (`{folder, uid, text}`), *Done* to `/api/push/actions/task` (`{id}`),
chat to the web's own `/api/chat/rooms/{id}/messages` and `/read`. When the session has ended (or
that account is not signed in in the app), a quiet notification offers to open Rave at the
message to sign in; other failures say so in a toast and leave the notification. A notification
adding up pushes from an older server without `uids` has no mail buttons.

### Conversations

On Android 11 and later the app's chat notifications are *conversations*, as Messenger's and
WhatsApp's are: the person's picture (in a group, the room's letter on its colour, as the web app
draws it) with Rave's icon in its corner, in the shade's conversation section, where Android's
own settings let you mark one as priority or give it its own sound. A room's notification names
a long-lived shortcut the app publishes for it, so the room can also show in the menu of a long
press on the app's icon; tapping it opens the room.

Mail from one of your contacts with a photo can show the same way, as a conversation with them:
their photo, their name and the subject (*Mail from contacts as conversations* under Settings →
Notifications → Mail, shown where the app gets notifications; on by default). The photo is the
contact's own, from your address books; the server looks it up when it sends the push and never
fetches a picture from anywhere for it (other senders keep the picture from the sender images
settings, as a plain notification). Only a notification about one mail is a conversation;
several new ones are listed as before. It needs *Show pictures in notifications*.

What the pushes carry for it: a chat push names its room (`room_key`); a mail push from a contact
with a photo carries `sender`, `sender_key` (a short key of the address, never the address) and
`conversation: true` when the setting is on. The shortcuts are keyed by those keys only. The app
keeps at most eight, fewer when the scan folders' shortcuts take the launcher's room, and removes
the least recently used first; signing out and *Change server* remove them all.

### Privacy

- **Google and the relay see only ciphertext and timing.** No sender, subject, folder or server
  address passes through them in the clear; every push is padded to the same size (3000 base64url
  characters), so its length says nothing either. They can see that a device was woken, when, and
  the kind (`mail`, `calendar`, `test`, `badge`).
- The relay sees your server's IP address when it posts a push.
- The FCM token never reaches your server, only the sealed ref.
- A self-hoster who wants nothing to pass through the relay uses the PWA: Web Push goes from the
  server straight to the browser maker's push service, also only as ciphertext (for Chrome,
  including Chrome on Android, that is Google; for Firefox, Mozilla). Or no push at all.

### Relay protocol

What Rave sends (and what a compatible relay must answer):

`POST <NATIVE_PUSH_RELAY>/v1/push/wake`, JSON:

```json
{"v": 1, "push_ref": "<from the app>", "kind": "mail", "data": "<base64url, at most 3000 characters>"}
```

`kind` is `mail`, `calendar`, `test` or `badge`; a relay that refuses `badge` (an older one)
answers `400 bad_request`, which Rave logs and otherwise ignores.

| Answer | Meaning | What Rave does |
|---|---|---|
| `200 {}` | Sent to FCM | Clears a pending "gone" mark |
| `400 {"error":"invalid_ref"}` | The relay cannot open the ref (e.g. its key was rotated and the old one dropped) | Marks the device gone (see below) |
| `404 {"error":"unknown_ref"}` | FCM says the app is gone | Marks the device gone |
| `429 {"error":"rate_limited","scope":"token"}` + `Retry-After` | Too many pushes to this device | Sends nothing to that device until then (also when `scope` is missing) |
| `429 {"error":"rate_limited","scope":"address"\|"global"}` + `Retry-After` | This server, or the relay as a whole, is over its limit | Sends nothing to *any* app device until then |
| `503 {"error":"push_disabled"\|"fcm_unavailable"}` | The relay has no working FCM credentials | Logs it, keeps the device |
| anything else, or no answer in 8 s | – | Logs it, keeps the device |

A device is marked gone only for these two error codes, not for any 400 or 404 (a wrong URL keeps
the devices). It is dropped when it is still answered with one of them 24 hours after the first
time; a successful push in between, or the app registering again, clears the mark. So one bad
answer (a relay restarted with the wrong key, a passing FCM error) never loses devices. Pushes to
all of a user's devices (browsers and apps) are sent at the same time, so one slow relay or push
service does not hold up the others.

When the app registers a device, Rave asks the relay first:

`POST <NATIVE_PUSH_RELAY>/v1/push/check`, JSON `{"v": 1, "push_ref": "<from the app>"}`. The
relay answers `200 {}` when the ref opens and FCM accepts its token (nothing is delivered),
`400 invalid_ref` or `404 unknown_ref` when not. On those two the registration is refused with
`400` and a message starting with that code as a whole word (`invalid_ref: …`); the page passes it
on to the app in `push-registered.error`, and the app registers a fresh FCM token. Any other answer
(relay unreachable, limited, a relay without this route) registers the device anyway.

The app registers with the relay itself (`POST /v1/push/register` `{"v":1,"fcm_token":"…"}` →
`{"push_ref":"…"}`); Rave never calls that.

### Payload size

The relay takes at most 3000 characters of `data`, which is 2250 bytes: 102 bytes of RFC 8291
header and tag, and a record of 2148 bytes (the payload, the `0x02` delimiter and zero padding).
So the payload (JSON) may be at most 2147 bytes. A longer one is cut: first the body (the latest
sender and subject when several arrived, or the folder name), then a calendar reminder's location,
then the title, each on a character boundary and ending in "…".

## API

All with the session cookie and the usual CSRF header, like the rest of the API.

- `POST /api/push/native` `{"device_id","push_ref","p256dh","auth","name","platform":"android"}` →
  `{"id": "<id in the device list>"}`. `device_id` is generated by the app (8–64 letters, digits
  or dashes) and stays the same: the same device registering again replaces its ref, keys and name.
  A ref belongs to one device: the same ref registered under another `device_id` replaces that
  device. A user keeps at most 10 app devices; registering an 11th drops the one registered (or
  last re-registered) longest ago, rather than refusing the new one, since the newest is the one in
  the user's hand. `p256dh` is the uncompressed P-256 public key (65 bytes), `auth` 16 bytes, both
  base64url. `400` with `invalid_ref: …` or `unknown_ref: …` when the relay rejects the ref (see
  above); `503` when `NATIVE_PUSH_RELAY` is not set.
- `DELETE /api/push/native/{device_id}`: no more push to that device.
- `GET /api/push/devices` lists app devices too (`"service": "app"`, with `name` and `platform`;
  never the ref); `DELETE /api/push/devices/{id}` removes them. When the removed device is the app
  the page runs in (`current`, from `X-Native-Device`), the page also sends `push-disable` to the
  app, so it does not register again on its next start.
- Signing out in the app sends `X-Native-Device: <device_id>` and the device stops getting push for
  that mailbox; once no session of the mailbox is left, all its devices are dropped (as for
  browsers).

Devices are stored per user (`native_push_devices`, migration V076, with the time of the last
registration and of the first "gone" answer) and count as push devices for the background watch
(`BACKGROUND_WATCH`).

## OAuth sign-ins from the app

Google refuses OAuth sign-ins inside an app's WebView, so the app opens the provider's page in a
Custom Tab (the system browser), whose cookies are not the WebView's. Rave's sign-ins (mail
accounts and the Google calendar alike) are bound to the browser that started them by an HttpOnly
cookie holding a nonce and the PKCE (S256) verifier, so the callback in the Custom Tab lacks it.

When the page runs in the app it starts the sign-in with `?app=1`
(`POST /api/fetch-accounts/oauth/{provider}/start?app=1`, `GET /api/calendar/google/connect?app=1`).
The provider returns to the usual callback in the Custom Tab. There, a callback **without this
sign-in's cookie** whose state is genuine, unexpired and was started with `app=1` is **not
completed**: it redirects to

```
se.sensnology.rave:/oauth-callback?code=…&state=…&path=<the callback's path>
```

(or `error=…` instead of `code` when the user cancelled), with a small page with a *Back to Rave*
link in case the redirect is not followed. The app then loads
`<server><path>?code=…&state=…&from_app=1` in its WebView, where the cookie is, and the normal
callback completes. A callback carrying `from_app=1` is **never bounced again**: if the cookie is
missing there too (cleared, another WebView profile), it fails with the normal error (`expired`)
instead of looping between the WebView and the app. A callback is never completed without the
cookie; an intercepted code is of no use without it (it holds the PKCE verifier, for the mail
sign-ins and the Google calendar alike).
Sign-ins started outside the app are unchanged. Nothing has to be added to the OAuth clients: the
redirect URIs stay the same.

## The page and the app

The page detects the app by `window.RaveNative` (injected by the app for your server's origin only)
and exchanges JSON messages with it: `ready`, `push-enable`, `push-disable`, `push-registered`,
`back-result`, `can-go-back`, `unread` (`{count}`, whenever the unread count changes while the
page is open), `print` (below), `scan` (`{id}`: scan a document for Files) and `scan-presets`
(the user's scan folders, below) from the page; `push-registration`, `compose` (a `mailto:` link or a
share, with attachments; a share has `share: true` and, with chat on, asks "New mail" or "Send in
chat…"), `open` (an in-app `#/…` view, checked; also refetches that folder's list), `back` and `resume`
(back after at least 30 s in the background: the page reconnects and refetches mail), `capabilities`
(`{bridge_login, scan}`, after each `ready`: the page offers the in-app chat sign-in and *Scan* only
when the app says so) and `scan-result` from the app. Inside the
app the page leaves out what does not apply there: the browser notification permission and Web Push
(Settings → Notifications shows the app's devices instead) and the Linux badge help.

### Scanning: `scan`

*Scan a document* in Files sends `{"type": "scan", "id": "<request id>"}`. The app scans with
Google's ML Kit document scanner when Play services are there (the scanner module is downloaded by
Play services on first use), else with the camera app one picture per page, and answers

```json
{"type": "scan-result", "id": "<request id>", "status": "ok", "method": "scanner",
 "files": [{"name": "scan.pdf", "type": "application/pdf", "data": "<base64>"}]}
```

`status` is `ok`, `cancelled`, `busy` (a scan is already open), `unsupported` (no camera app),
`too-large` (over 40 MB a file or 50 MB in all) or `error`; `method` is `scanner` (one PDF) or
`camera` (one JPEG a page). The page asks for the folder and name and uploads the files with the
normal Files upload (`POST /api/files`), so there is no endpoint of its own and OCR runs as for any
upload. A `scan-result` with `id` `""` is a scan the app started from its launcher shortcut: the
page goes to Files and asks where it goes, starting in the folder the last scan went to (kept in
the browser's storage). Older pages ignore the shortcut's result.

The user's scan folders (Settings → Files, `scan_folders` in `GET /api/files/settings`) go to the
app as launcher shortcuts. The page sends, after `capabilities` says `scan` and whenever the list
changes,

```json
{"type": "scan-presets", "presets": [{"id": "3f9a1c0b2d4e", "name": "Private"}]}
```

in the user's order and without the broken ones (an empty list when there are none or Files are
off). The app keeps the list and publishes a dynamic shortcut for each (*Scan to Private*), as many
as the launcher takes beside the static *Scan* and *Change server*; removed ones are turned off if
pinned to the home screen. Such a shortcut starts a scan like *Scan* and its answer carries the
preset: `{"type": "scan-result", "id": "", "preset": "3f9a1c0b2d4e", …}`; the page opens the save
dialog with that scan folder chosen (its folder, and its tag for the uploaded files) so the name can
still be changed. Signing out and *Change server* clear the list and the shortcuts.

### Printing: `print`

The app's WebView has no `window.print()` (and no popups), so Print in the message toolbar and in
the phone's More menu sends the message to the app instead:

```json
{"type": "print", "title": "<subject>", "html": "<!DOCTYPE html>…"}
```

`html` is the same document the browser prints in its sandboxed iframe (`buildPrintFrameDocument`
in `frontend/src/lib/print-email.ts`): the message body (or the plain text, escaped) with a strict
CSP (`default-src 'none'`, images only from the Rave origin, `data:` and `cid:`) and no script.
Remote content is in it only when the user allowed it for that message in the reader (and never
around the image proxy: then the server has already pointed remote images at `/api/img/…`);
otherwise remote images, stylesheets and fonts are stripped, in the browser and in the app alike.
The whole JSON message is at most 5 MB (5 × 1024 × 1024 characters); a larger message shows "too
large to print" on the page and nothing is sent. The app ignores a `print` without `html` and any
message over 6 MB.

The app loads the document into a WebView of its own that is never shown, with JavaScript, file
and content access off and every navigation refused, and the Rave origin as the base URL
(`loadDataWithBaseURL`), so inline (`/api/inline/…`) and proxied images load with the app's
cookies. When it has loaded, its `createPrintDocumentAdapter` goes to Android's print service as
the job "Rave – <subject>" (the system print dialog: a printer or *Save as PDF*). The WebView is
kept until the print framework is done with it.

