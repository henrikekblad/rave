# Mail

Reading and writing mail in Rave: conversations, compose, previews, mute and follow-up
reminders, tags and the archive, and the filters and vacation reply that run on the server.

## Folder sidebar

Choose **Unread & pinned** above the folder list to show folders with unread mail and folders you pin, plus Drafts while it holds a draft and the folder you have open.
Inbox, Sent and Trash are always pinned, so they always show.
Right-click a folder or tap its **⋯** menu and choose **Always show**. Choose **Unpin** to remove the pin.
A pinned folder shows a small pin in its folder icon; Inbox, Drafts, Sent, Spam and Trash keep their own icons.
The open folder stays visible until you leave it. Nested folders appear with their parents.
Choose **All folders** to restore your full tree. Search, move and copy always use the full folder list.
The view and pins follow your mailbox across browsers and the Android app.

### Sent and Drafts show the recipient

In Sent and Drafts, the folders under them and the shared mailboxes' own, a row of the message
list says whom the message is to instead of who sent it: *To: Bob*, or *To: Bob +2 more* (the
tooltip names everyone), with the recipient's circle. A draft without a recipient says so; a
message sent to Cc or Bcc only shows its sender. The rows of such messages do the same in All
Sent, All Drafts, Starred and a tag's list. A search for words keeps showing the sender, and so
do the lines of a conversation expanded in any other folder.

### All Sent, All Drafts and All Archive

Rave keeps your mail in one mailbox: what your other accounts fetch arrives in its Inbox (or
their *Deliver to folder*), and what you send from any of your addresses is saved in its one
Sent folder. So your own Sent already holds the mail of every account. What it does not hold is
the mail of the [shared mailboxes](shared-mailboxes.md) you are in (each keeps its own Sent,
Drafts and Archive) and the folders under your own (`Sent/2019`, `Archive/2023`, as an import or
another mail program leaves them). Right under the Inbox (and its accounts), the folder list has
an entry that gathers them, newest first:

| Entry | What it lists |
|---|---|
| **All Sent** | Your Sent folder (found by its special use, else a common name such as *Sent Items*), each shared mailbox's Sent, and every folder under one of them |
| **All Drafts** | Your Drafts folder, each shared mailbox's Drafts, and the folders under them |
| **All Archive** | Your archive (the folder *Archive* moves to), each shared mailbox's Archive, and the folders under them |

- An entry is there only when it gathers more than one folder; with no shared mailbox and no
  folders under your own, Sent is all there is and none shows. In the *Unread & pinned* view an
  entry shows only while it has something to count, or while it is open.
- Each counts as its folders do: unread mail for All Sent and All Archive, the drafts waiting
  for All Drafts. Its tooltip lists the folders it takes.
- The list has the message list's rows, as Starred does: each row's chip says whose mail it is,
  the shared mailbox's name, or in your own Sent and Drafts the connected account whose address
  it was sent from (your mailbox's address for the rest), in your own archive the account the
  mail came to. A folder under the one of its kind adds its path (*Work · 2019*).
- Everything acts on the message where it is: opening it opens it in its own folder, a draft
  opens in the composer (one waiting in the outbox with *Send later* shows the outbox instead),
  a reply goes out from the identity the message calls for as anywhere, and archive, delete and
  spam (from the row's menu, a swipe, the toolbar or the selection, also *Select all N
  matching*) move each message to its own mailbox's Archive, Trash or Junk, never from a shared
  mailbox into yours or the other way round. A mailbox without such a folder keeps its
  messages, and Rave says how many it skipped. Archive leaves mail in a folder under an archive
  (*Archive/2023*) where it is: it is archived already. `j`/`k`, `x`, `e`, `#` and the other list keys
  work as in a folder.
- They are searches made for the purpose, `in:all-sent`, `in:all-drafts` and `in:all-archive`,
  so they combine with the rest of the [search syntax](search.md) (`in:all-sent
  to:bob@example.com`), can be saved as a search, and load page by page however much mail they
  hold.
- A connected account's own folders at its provider (its Sent at Gmail, say) are not in them:
  Rave fetches an account's inbox and spam, not its Sent, and an import puts the account's sent
  mail into your Sent here.

## Reading and writing

- Mail is listed, sorted and dated in the list by when it arrived (the server's arrival time,
  IMAP INTERNALDATE), as in Gmail, not by the *Date* header the sender sets: mail held up on the
  way for hours comes in at the top, and mail dated in the future cannot stay there. A
  conversation goes by its last arrival, and search results and `after:`/`before:` use the same
  time. The reading pane shows the *Date* header as when the message was sent, and *Received …*
  as well when the two are more than half an hour apart. Fetched mail and imports keep their
  arrival time at the source, and moving mail between folders keeps it too. Mail that arrived
  here more than five days after its *Date* (a copy or upload that had no arrival time of its
  own) is listed by its *Date*, as is mail without an arrival time.
- Booking confirmations (flights, trains, buses, hotels, restaurant tables, tickets, rental cars)
  that carry schema.org data show a card above the message with *Add to calendar*; see
  [Bookings found in mail](calendar.md#bookings-found-in-mail).
- Conversations as a tree: the replies of a thread in order, with the open message marked.
- In conversation view the message list has one row per conversation; its count badge expands it
  into its messages (newest first, those in other folders such as Sent marked with the folder),
  as in Outlook. Opening an older message of a conversation expands its row by itself and marks
  the message there; another conversation opened folds it away again, unless you expanded it.
  A selected conversation row stands for all of its messages in the folder (as many as its count
  says, within the list's filters): delete, archive, move, junk, mark as read/unread, snooze and
  export take them all; star and tags mark the row's own message.
- Compose in a window you can move and enlarge, in the full view, or in place of the reading
  pane, as in Outlook (Settings → Composing → *Compose in*, kept per device; outside the mail
  view the reading pane choice opens a window). The buttons in compose's title bar move a draft
  between the three as you write. Recipients complete from your contacts and the
  people you write to most recently (or A–Z); click a recipient's chip (or press Left in the
  empty field) to edit it, and an address that cannot be sent to is shown in red. Templates, *Send later*, undo send, a
  reminder when the text mentions an attachment that is not there, and in-browser
  [PGP](#pgp).
- A reply you send marks the message it answers as answered (`\Answered`), a forward the message
  it forwards as forwarded (`$Forwarded`), on the mail server, so other mail programs show it
  too. Every copy in your own folders is marked, not those in folders others share with you
  (a shared mailbox, another user's or a group's folders, public folders: what the mail server
  lists as not your own); a reply sent as a shared mailbox marks
  only that mailbox's copies. This happens when the message actually goes out: after the undo
  delay or at the time picked with *Send later*, never for a send you undid or that failed.
  Answered also goes back to the account fetched mail came from when that account [sends read,
  starred and answered back](other-accounts.md#send-read-starred-and-answered-back).
- PGP (Settings → Security → *PGP keys*, when the server has `PGP_ENABLED`): *Encrypt & sign*
  needs each recipient's public key, and checking a signed message needs the sender's. For
  your own addresses Rave takes your own key (one assigned to that identity, or whose user IDs
  carry the address; *your own key*), and mail from an address is signed with that key (your
  newest key when none fits). Each address's details in Settings → Accounts say which key it
  uses and why, and *Change* assigns another of your keys or goes back to automatic; for others it asks the address's own domain first (WKD, the Web Key Directory), and when it has none, the
  public key servers the administrator chose (`PGP_KEYSERVERS`; keys.openpgp.org by default),
  through the Rave server (only once you have PGP keys of your own). A key from a key server is
  only used when it carries the address.
  A checked signature says where the key came from (*key via WKD* or *key from
  keys.openpgp.org*), and sending encrypted mail with a key from a key server says so too.
  Recipients without a key are listed before anything is sent.
- Pictures in the message body (inline images): *Insert image* in the editor's toolbar, or paste
  or drop one. A large picture (over 1600 px or 500 KB) is shrunk first to the size you pick
  (small 640 px, medium 1280 px, large 1920 px, or the original; the choice can be remembered),
  and goes in the mail as an inline image. With [Files](files.md) on, *Insert image* opens a
  menu: *From your computer*, *From Files* and, with an [Immich](files.md#immich) server
  connected, *From Immich*. Those pick one or more pictures (PNG, JPEG, GIF, WebP; HEIC and
  Photoshop files as their JPEG preview); a photo from Immich goes in as Immich's preview
  (about 1440 px), not the original. Each is then shrunk and inserted as one from the computer.
- Signatures (one per address, Settings → My account → Accounts): written in the visual editor
  or, with *Edit HTML*, as HTML source, which is how a company's HTML signature is pasted in.
  Pasting a signature copied from a web page or another mail program into the visual editor
  keeps its layout too. A signature with tables or inline styles stays HTML (the visual editor
  would lose them): it shows in the preview and is changed with *Edit HTML* or cleared. In
  compose such an HTML signature is one locked block below your text, sent as it is; a plain
  signature (text, bold, links, images) can be edited in the mail. Switching the From address
  or the signature button replaces or removes either whole. The mail's text part gets
  its text (a table's cells apart on their row). Signatures are cleaned when saved, in the
  browser and on the server: they keep text formatting, links (web, `mailto:`, `tel:`), images
  (web, inline or `cid:`), lists, simple tables with their layout attributes (`cellpadding`,
  `width`, `align`, `valign`, `bgcolor`, …) and inline styles for fonts, colours, borders,
  margins, padding, sizes and alignment; scripts, event handlers, forms, frames, `<style>`
  sheets, classes, `javascript:` links and CSS such as `position`, `url()` or `display` go.
- Attachment previews: images, and PDFs drawn with pdf.js (page counter, zoom, pinch on phones;
  their text, also that of a scan made searchable, can be selected and copied).
  A picture zooms (the buttons, `+`/`-`, `0` to fit, `1` for 100 %, the wheel, a pinch), pans
  when zoomed, and its view turns a quarter with `R`/`Shift+R` for a photo lying on its side;
  *Quick edit* rotates, flips, resizes (*For mail*, 50 % or a long side in pixels), crops or
  draws on it (pen, arrow, circle, rectangle, text, a pixelated box to hide personal details;
  see [Files](files.md)), previewed first, and saves the result to Files as a copy.
  Word, PowerPoint, Excel, OpenDocument text and spreadsheet, and RTF files open as PDF too when
  the server converts them ([rave-office](../deploy/stack/README.md#office-previews)'s converter,
  `OFFICE_CLI_URL`; a spreadsheet shows every sheet as it prints); otherwise they download. Old
  Excel files (`.xls`) and OpenDocument presentations need an older-formats converter
  (`OFFICE_CONVERTER_URL`, [configuration](configuration.md)).
- Risky attachments (programs, installers, scripts, disk images, web pages and SVG pictures,
  macro Office files, old Word and Excel files with macros, disguised names, archives with such a
  file inside) have a warning and ask before they are opened, downloaded, dragged out or saved, in
  the reading pane and in Files → Mail attachments; links show where they really go on hover or a
  long press, and one that shows another domain than it goes to (also two sites on one shared
  host such as `github.io`), one to a look-alike, or one to an international domain Rave could not
  check asks first. See [Risky attachments and links](privacy-security.md#risky-attachments-and-links).
- Sign a PDF attachment: *Sign* in its preview puts your signature, initials and the date on its
  pages (a visual signature, not a digital one), then *Reply with signed copy* answers with the
  signed PDF attached, *Forward* sends the message on with it in place of the original, and
  *Save to Files* keeps it. Signatures you draw or type are kept for next time. See
  [Files](files.md#signing-a-pdf).
- Print a message from the toolbar's *⋯* menu, also on phones and in the Android app (Android's
  print service, or *Save as PDF*).
- Save mail as files: *Download (.eml)* in the *⋯* menu saves one message; *Export conversation
  (mbox)* next to it saves the whole conversation, across folders and oldest first, as one `.mbox`
  file named after its subject. *Export as mbox* in the selection's actions (on phones in its
  *More* menu) does the same for the selected messages, also search results from several folders
  (with conversations on, each selected row's whole conversation, as *Export conversation* has it),
  and *Export folder (mbox)* in a folder's menu (right-click or press and hold) for every message
  in it. The file is mboxrd, the format Thunderbird, Apple Mail, mutt and Python's `mailbox`
  read: each message exactly as the mail server holds it, attachments included, with LF line ends
  and `From ` lines in the text quoted as `>From `. It is made while it downloads, one message at
  a time, so a large folder needs no memory on the server and the browser's download can be
  cancelled at any point. Not in the public demo.
- The reading pane's buttons fit on one line: Reply, Reply all and Forward with their text, the
  rest as icons whose tooltips name the action and its shortcut, and Snooze, Mute, the follow-up
  reminder, Print and *Make task* in the *⋯* menu. *Settings → Appearance → Reading pane buttons* puts text on all of them or on
  none; *Automatic* drops the text of the reply buttons too when the pane is narrow.
- Quick filters above the message list: *Unread*, *Starred* and *Attachments*, alone or together,
  in any folder, year of the archive or account's inbox. Over search results the same chips add
  or take out their search operator (`is:unread`, `is:starred`, `has:attachment`) in the search
  field; each chip's tooltip names its operator. Settings → Reading → *Quick filters* hides the
  row or chooses which chips it has (saved with your account); a filter that is on, say from a
  link, still shows its chip so it can be cleared.
- [Split inbox](#split-inbox): the inbox in tabs (Primary, Promotions, Social, Updates,
  Forums), off by default.
- [Inbox type](#inbox-type): *Unread first*, *Starred first* or up to four *Sections* of your own,
  each above the rest of the inbox, as in Gmail.
- The Mail icon (the left rail, or the bottom bar on a phone) shows the unread count of every
  subscribed folder except Junk, Trash, Drafts and Sent, as the tab title does. Right-click it,
  long-press it or press Shift+F10 on it for *Mark all as read*, which asks first and leaves those
  folders as they are.
  From another view a tap on it shows Mail as you left it; with Mail already shown it opens
  nothing (on a phone it goes back to the message list). Settings → Reading → *Click again for
  the next unread* (off by default) makes a tap with Mail shown and unread mail open the oldest
  unread message in those folders, so tapping again and again works through them oldest first;
  the Chat and Tasks icons then do the same with their unread chats and changed boards. The tap
  that brings you to Mail never opens one, and a double-click counts as one tap.
- Stars, snooze, undo, and several accounts side by side.
- [Mute a conversation, and follow-up reminders](#mute-and-follow-up-reminders).
- Selecting messages: a checkbox at each row's left edge (or a click on the sender's circle),
  Shift-click for the range from the last one; the selection's actions take the place of the
  list's header (on phones, of the top bar) so the list does not move. On a phone the circle
  flips round to a check, and while anything is selected a tap on a row adds it to the selection
  or takes it out instead of opening it, as in Gmail (a message listed under an expanded
  conversation is not selectable on its own, so a tap on it does nothing then); once the last one
  is deselected, a tap opens again. The first time a phone shows a list with sender circles, a
  line above the rows says *Tap the circle to select* (with *or press and hold* when a long press
  selects); it goes for good, on every device, with its × or the first selection. Wider layouts
  keep a click opening the message, with Ctrl/⌘-click to add or take out a row. Back (and Esc)
  ends the selection. Settings → Mobile →
  *Press and hold* chooses what a long press on a row does: *Menu (more actions)* (the default,
  below) or *Select*, which starts selecting with that row (with a short vibration where the
  device has one) and, during a selection, adds or takes out the row as a tap does; the menu is
  then still a right-click or Shift+F10 away, and a swipe set to *Menu (more actions)* opens it.
  The selection can be archived, deleted, moved, marked read or unread, starred, snoozed, marked
  as junk, and tagged or untagged (the minus next to a tag in the tag menu). In the spam folder
  (or a search that found mail there) *Not junk* takes the place of *Mark as junk*, as for one
  message: each selected message in a spam folder goes back to its own mailbox's inbox (a shared
  mailbox's to that mailbox's, never to yours), is reported to the spam filter as not spam, and
  its sender is taken out of the *Spam senders* rule; *Undo* moves them back and reports them as
  spam again. With *Select all N matching* it is offered in the spam folder's own list and moves
  the whole list to the inbox, as *Mark as junk* over all matching moves without reporting.
- A message's own menu, as in Gmail: press and hold a row with a finger, on a phone, a tablet or
  any other touch screen (unless *Press and hold* is set to *Select*), right-click it, or press Shift+F10 (or the menu key) on it. It has
  *Reply*, *Reply all* and *Forward* (not on drafts), which open the composer without opening the
  message first (a reply draft already saved for it opens again), then *Archive*, *Delete*,
  *Move to…*, *Tags…*, *Assign…* (in a shared mailbox you can edit, see [Working
  together](shared-mailboxes.md#working-together)),
  *Snooze…*, *Mark as read* or *unread*, *Star* or *Unstar*, *Mark as spam* (*Not spam* in the
  spam folder) and *Select*, which starts selecting with that row selected; only what works where
  the message is (no *Archive* in the archive, no *Snooze* in the trash, in a shared mailbox you
  may only read just *Reply*, *Reply all*, *Forward*, *Mark as read*/*unread* and *Select*). On a
  phone it opens as a sheet from the bottom. A conversation's row replies to and forwards the
  row's message (the newest of the conversation in the folder) and otherwise acts as its swipes
  do (archive, delete, spam, read and move take its messages in the folder; star and tags the
  row's own message); the menu of a message listed
  under an expanded conversation acts on that message alone. Settings → Mobile → *Swipe actions*
  can open the same menu with a swipe (*Menu (more actions)*). Deleting from the trash asks first.
- Swipes and press and hold follow the finger, not the screen size: on a touch laptop, a touch
  monitor or a tablet showing the wide layout (with the reading pane, compact or comfortable
  rows), a finger swipes a row and presses and holds it as on a phone, with the same settings
  (Settings → Mobile). A mouse on the same device never swipes: it still drags rows to a folder,
  and a held mouse button is a drag, not a press and hold. A Menu swipe on a wide row opens the
  menu next to the row; on a phone it is a sheet. Messages listed under an expanded conversation
  have the menu on a press and hold but do not swipe, as on a phone. Swiping in an open message
  (previous, next, back to the list) is still the phone's.
- Buttons on new-mail notifications: Settings → Mobile → *Notification buttons* picks up to three,
  in order, from *Reply*, *Mark as read*, *Archive* and *Delete* (*Reply*, *Mark as read* and
  *Archive* unless changed; picking one another place has swaps the two). The
  [Android app](android.md#buttons-on-notifications) shows all three, *Reply* as a reply typed in
  the notification; browsers have no quick reply and show the first two of the others. *Delete*
  moves the mail to the trash. A notification about several mails has only *Mark as read*, if
  chosen.
- *Select all N matching*, as in Gmail: once every loaded row of a folder (with its year, account
  and quick filters) or of a search (operators included) is selected and there are more, a line
  above the list offers to select all of them. The selection's actions (all but snooze) then run
  on the server over the whole set, in batches of 500, as a background job: a card above the list
  shows how far it got and has *Stop* (it stops after the batch it is on; what is done stays
  done), and the list follows as it goes. A job cut short by a restart or a lost connection goes
  on where it was (or *Resume*). When it ends a notice says how many were done; a move (archive,
  move, trash, junk) offers *Undo*, which moves them back. Undo takes back the messages whose new
  place the server reported (UIDPLUS); when it did not report all of them the notice says how
  many of them it can move back, and when none, that the move cannot be undone. Marking, starring
  and tags have no undo, as for a single message. *Export as mbox* saves the whole set as one
  file. Delete moves to the trash; only the trash itself (the folder the server marks as trash,
  or one named *Trash* when none is marked; not a subfolder that happens to be called *Trash*),
  or an account without one, is deleted for good, after a confirmation that names the number.
  The job acts on the set whose number you saw: when mail came or went in the meantime, Rave
  says so with the new number and asks again. When the server renumbers a folder's messages
  (its UIDVALIDITY changes) the job stops with an error rather than act on other messages, and
  Undo is refused for the same reason. A server that offers neither MOVE nor UIDPLUS cannot be
  moved on safely: nothing is moved there. For a search, the set is what Rave's own index finds:
  when the server's full-text search added hits of its own to the results, *Select all N
  matching* is not offered. A job takes up to 100,000 messages; one job runs at a time (tag jobs
  included). Not in the demo.
- *Empty Trash and Junk automatically* (Settings → Accounts, the mailbox card): a period for each
  folder, Off (the default), 7, 14, 30, 60 or 90 days. Once a day, messages that have been in the
  folder longer than that are deleted for good, on any IMAP server. The age counts from when the
  message was put in the folder where the server records that (Dovecot's save date, `SAVEDATE`),
  else from its received date: there an old message moved to the Trash today can go at the next
  run, and Settings says so. Only the folder the server marks as Trash or Junk, or the one with a
  common whole name (*Trash*, *Junk*, *Spam*, ...) when none is marked, and of several such names
  the one Delete or Spam moves to; with none, or more than one marked, that folder is skipped,
  never another one (never the Inbox, never a shared mailbox's). Only the messages found are
  removed, by UID: other mail marked deleted in the folder stays (a server without UIDPLUS gets the
  folder skipped while any is). Before a folder is turned on or its period shortened, Settings
  counts the messages that would go right away, per folder (zero too), and saving asks first when
  any would; turning it off or lengthening needs no count. The server takes a folder turned on or
  shortened only after that count, and a change from a page showing old settings (another window)
  is refused and the page shows the current ones. By received date a message stays a day longer
  (servers compare that date in the message's own time zone). A removal that fails after
  marking the messages takes the marks off again, and a server clock far ahead of the last run
  and of the newest mail deletes nothing. Under the setting, the last run's
  outcome per folder; a folder that failed is tried again within the hour. With no Rave window
  open it runs as long as Rave keeps your login for work in the background (the same as for push
  and scheduled mail), otherwise at your next sign-in. For [connected accounts](other-accounts.md),
  mail expiring from the Trash counts as deleted on purpose, as when you empty the Trash, so
  cleanup and *Delete at the source too* follow it (with their usual exceptions); mail expiring
  from Junk does not, so a message wrongly in Junk never takes its original at the source with it.
  Not in the demo.
- A long subject in the reading pane is cut at two lines; a click or tap unfolds it.
- After Delete or Junk the reader opens the next message, or with Settings → Reading → *After
  Delete or Junk* set to *Return to message list*, goes back to the list with nothing open (also
  for keyboard shortcuts and deleting for good from Trash). Undo works either way.
- [Keyboard shortcuts](keyboard-shortcuts.md) in three sets, like Outlook on the web offers:
  Gmail's (the default), Outlook's or Thunderbird's, or none, with
  [your own keys](keyboard-shortcuts.md#your-own-keys) on top. `?` shows the keys in use.
- Light and dark themes in seven colour palettes (Rave, Nordic, Forest, Ocean, Rosé, Graphite and
  High contrast), or a custom one from your own accent colour and a warm, neutral or cool tone.
  Secondary text (dates, read senders, descriptions) passes WCAG AA in every palette. Settings →
  Appearance → *Text contrast: High* takes all text meant to be read to AAA (7:1) with any palette,
  keeping its colours' hues: secondary and faded text get darker (lighter in the dark theme), and
  the accent is deepened where it is text or carries text, such as links and buttons.

<p align="center">
  <img src="screenshots/desktop-thread.webp" alt="A conversation of five messages shown as a tree above the open message" width="49%">
  <img src="screenshots/desktop-compose.webp" alt="A new message with the recipient field completing an address" width="49%">
</p>

<p align="center">
  <img src="screenshots/desktop-pdf-preview.webp" alt="A PDF invoice opened in the attachment preview" width="70%">
</p>

### Translating a message

When a message is in another language than Rave's, a bar above it offers *Translate from …*
(the language the browser recognised) and *Never for …*. The translation replaces the message
in place, paragraph by paragraph, keeping its links, lists, tables and formatting; *Show
original* switches back, and the message itself is not changed. Nothing translated is stored.
Long messages show their first part translated while the rest is still being done.

- **In your browser (the default).** Rave translates with Bergamot, the engine of Firefox's
  translations, as WebAssembly in the page (also in the Android app). It needs a language model
  per pair of languages: the first time a pair is used, Rave's server downloads it from Mozilla
  (20 to 60 MB, a progress bar shows it) and your browser keeps it, so later translations start
  at once, offline too. The message's text does not leave your device. Mozilla's models all have
  English on one side, so other pairs go through English (Swedish to German is Swedish to English
  to German). Mozilla has models between English and 57 languages (January 2027: Afrikaans to
  Vietnamese, with Chinese, Japanese, Korean, Arabic, Hindi and the Nordic languages among them);
  the bar only appears when there is a way from the message's language to yours.
- **On the server**, when the administrator set up a LibreTranslate server (`TRANSLATE_URL`,
  see [configuration](configuration.md#translation)): the message's text is sent through Rave's
  server to it. A message you decrypted in the browser (PGP) is never sent there.
- Which language a message is in is recognised in the browser from its text (not from the
  quoted messages below it when there is enough new text). A short message, or one whose
  language is unclear, gets no bar.
- *Never for …* leaves that language out from then on; Settings → Reading → *Translation* has
  the list (with a language to add), and the switch *Offer to translate messages*. The bar's
  close button hides it for the open message only.
- Fails are said in the bar (the model could not be downloaded, the engine cannot run in this
  browser, the translation service did not answer), with *Try again*.

## PGP

With `PGP_ENABLED` on, Settings → Security → *PGP keys* makes or imports your OpenPGP key; the
private key is stored encrypted with its passphrase and only ever unlocked in your browser.
Signing, encrypting, verifying and decrypting all happen there. Which key an address signs with
is on its row in Settings → Accounts (a *PGP* chip on addresses with a key of their own; the
address's details name the key, say whether it is assigned or matched by its user ID, and change
it). A key whose user IDs lack the address can be assigned, with a warning: other mail programs
may show such a signature as not from the sender.

<p align="center">
  <img src="screenshots/desktop-address-pgp.webp" alt="Settings, Accounts, the address table: alex@lumenpine.example has a PGP chip, and opened it names its key, Alex Morgan &lt;alex@lumenpine.example&gt;, chosen because the key's user ID carries the address, with Change; the address sends through smtp.sendwell.example" width="80%">
</p>

**Reading.** Rave reads both kinds of PGP mail:

- *PGP/MIME* (the whole message signed or encrypted as one part, as Thunderbird, Mailvelope,
  Proton and Rave send it): a line above the message says whether the signature is good, and an
  encrypted message asks for your key's passphrase. Only the signed part of a signed message is
  shown, and search reads only that: a part someone put after the signature (a text or a file
  beside a genuine signed message) is not shown, and the line says *Invalid signature*, as for
  S/MIME.
- *Inline PGP* (armored blocks in the text, as older mail programs and `gpg --clearsign` make
  them): a `-----BEGIN PGP SIGNED MESSAGE-----` block is checked against the sender's key, a
  `-----BEGIN PGP MESSAGE-----` block is decrypted with your passphrase (one passphrase opens
  every encrypted block and file of the message). When the whole text is one block it is shown
  like PGP/MIME. When only part of it is signed or encrypted (a mailing list's footer, a line
  someone added above a forwarded block), each block is framed with its own status and the text
  around it is marked *Not signed or encrypted*: only what is inside a green frame was signed.
  Dash-escaped lines, `Hash` and `Charset` armor headers and Latin-1 text are handled, and armor
  in an HTML message without a text part is found too.
- Files encrypted one by one (`report.pdf.pgp`, `.gpg`, an `.asc` that is not a key or a
  signature) are offered for decryption with the same passphrase and listed decrypted under the
  message, to open or save, each with its own signature status (*Signed by* above them only
  when every file has a good signature); nothing decrypted goes back to the server. Which attachments are
  encrypted is told from their data, so a detached signature (`release.tar.gz.asc`) or a public
  key sent along (`pubkey.gpg`) is left as it is. A block or file your key cannot open (one
  encrypted for someone else) is marked *could not be decrypted*; the rest is still shown.

The sender's key is looked up from the From address as described above (WKD, then the key
servers), and inline status lines say where it came from too; without one the signature shows
as *No key to verify signature*.

**Writing.** The lock button in compose's toolbar goes from off to *Sign only* to *Encrypt &
sign*. Next to it, while it is on, *PGP/MIME* / *Inline* chooses how for this message:

- *PGP/MIME* (the default) signs or encrypts the whole message as it is: text, HTML,
  pictures and attachments.
- *Inline* sends plain text: an HTML message is turned into text (formatting is lost, pictures
  in the text go as attachments; compose says so). Encrypted, the text is one armored block and
  each attachment goes as its own encrypted `name.pgp`. Signed, the text gets a cleartext
  signature and each attachment goes as it is with a detached signature `name.sig` beside it
  (`gpg --verify name.sig name` checks it); lines starting `From ` are dash-escaped so a server
  that writes mbox files cannot break the signature. Inline is for recipients whose mail program
  does not read PGP/MIME; the subject is never encrypted either way.

Drafts keep the choice (sign or encrypt, PGP/MIME or inline), and a reply to a message with
inline PGP is set to inline. Encrypted mail goes to every recipient whose key is found (WKD or a
key server) and to you; Rave asks before sending when some recipients have none.

## S/MIME

S/MIME is the other way mail is signed and encrypted, with certificates from an authority (as
Outlook, Apple Mail and many companies and public agencies use it) rather than PGP keys. Rave
checks signed S/MIME mail and opens encrypted S/MIME mail with your own certificate; it does not
sign or encrypt S/MIME yet.

**Signed mail.** The server checks the signature each time the message is opened, so the web,
the Android app and AI agents see the same result. A line above the message says what it found:

- *Signed with S/MIME by …* (green): the message is unchanged since it was signed, the
  certificate is made out to the sender's address, and it leads to an authority the server
  trusts. The [sender check](privacy-security.md#sender-check) shield then shows the sender as
  verified too.
- *Invalid S/MIME signature* (red): the message was changed after it was signed, the
  signature cannot be read, or the message has parts after its signature, which the signature
  does not cover. Often nobody tampered with it: a mailing list or a forwarding service
  that adds a footer or tags the subject changes the message on the way, and the line says so.
- Amber when the signature matches but the certificate does not hold up: it is not from an
  authority the server trusts (self-signed, or a company's own authority), it has expired (or is
  not valid yet), or it is made out to another address than the sender's.
- *The signature could not be checked right now* when the mail server could not be reached,
  or, inside an encrypted message, when the browser cannot ready it without sending the
  message (a signature without signed attributes, or made with SHA-224, which browsers lack);
  the details say why.

The certificate is judged as it was when the message was signed, as Thunderbird and Outlook do:
at the signature's own signing time (which the signature covers), or, for a signature without
one, at the message's Date, when that time falls within the certificate's validity and is not
in the future (an hour's leeway for a fast clock); otherwise now. A message signed while the
certificate was valid stays green after it expires, with *Certificate expired on … (valid when
signed)* under it. A signing time from before the certificate was issued, after it expired or
in the future is not believed: the certificate is judged now, so one that has expired is
*expired*, and the Date header (which anyone on the way can change) does not stand in for it.
The signature inside an encrypted message is judged the same way.

Click the line for the certificate: who it is issued to and by, its addresses, when it is valid,
when the message was signed, its SHA-256 fingerprint and serial number, why a check failed,
and whether the certificate was revoked.

**Revocation.** An authority revokes a certificate whose key was stolen or that should no longer
be used, and publishes it in a revocation list (CRL). A certificate on its issuer's current list
(or one of the authorities above it on theirs) makes the line red, *Invalid S/MIME signature*,
with when and why it was revoked, whenever the message was signed: the signing time is the
signer's own word, and a stolen key can sign with any time. The details say *Not revoked* with
the list's date when the certificate is on none, and *Not checked* when there is nothing to check
with. Rave reads the lists a signature carries itself (few do); the lists the certificates point
to are fetched only when the administrator turns on `SMIME_CRL_FETCH` (off by default, see
[Configuration](configuration.md) and [S/MIME revocation lists](privacy-security.md#smime-revocation-lists)),
and then never when a message is opened: the first time a list is needed the details say *not
checked yet*, and the server fetches it in the background. A list must be signed by the
certificate's issuer and be current; an out-of-date list still counts for a revocation, never for
*not revoked*. OCSP is not asked, as it would tell the authority whose mail is read and when.
Nothing else is looked up elsewhere (the certificate comes with the signature).

Only the signed part of the message is shown, its text and its attachments: a
part put after the signature (a text or a file added beside a genuine signed message, inside an
encrypted message too) is not shown, and the line is red. The signature part (`smime.p7s`) is
not listed as an attachment. A message
signed as one opaque part (`smime.p7m` with *signed-data*) is shown as its content, text and
attachments, with the same line above it; search finds its text too.

**Senders' certificates.** S/MIME has no key lookup like PGP's: a sender's certificate comes with
their signed mail. When you open a message with a valid signature, Rave keeps its certificate in
your database (with its addresses, validity, issuer and when it was first and last seen), to
encrypt to that sender once Rave can encrypt S/MIME. Only certificates of valid signatures are
kept; mail opened before this version adds its certificate when you open it again.

**Trusted authorities.** The server's operating system's (the `ca-certificates` bundle in the
image; `SSL_CERT_FILE` or `SSL_CERT_DIR` point it at another), which are the authorities web
browsers trust for websites, and the authorities Mozilla trusts for email, which come with Rave:
some issue only mail certificates and are not in the system's bundle. That list is made from
Mozilla's root store (NSS's `certdata.txt`, the certificates with the email trust bit, under the
[Mozilla Public License 2.0](https://mozilla.org/MPL/2.0/)) by
`backend/crates/smime/roots/generate.py` from a pinned NSS release; nothing is downloaded when
Rave is built or runs. A new Rave release brings the updates.

**Encrypted mail** (`smime.p7m` with *enveloped-data*) is opened in your browser, as PGP mail is:

1. Import your certificate under Settings → Security → *S/MIME certificates*: the `.p12` or
   `.pfx` file your mail program or certificate authority exports, with its password, and a
   passphrase for Rave (at least 8 characters; it may be the file's password). The browser
   reads the file and seals the private key with the passphrase (PBKDF2-SHA-256, 600,000
   rounds, and AES-256-GCM); the server stores the certificate and the sealed key, never the
   key in clear, and cannot open it.
2. An encrypted message shows *Encrypted with S/MIME* with a passphrase box. Rave picks the
   certificate the message is encrypted to, the browser opens the key with your passphrase and
   decrypts the message there, and it is shown with its attachments (remote images blocked;
   only the message's own inline pictures load).
   Nothing decrypted is cached or stored.
3. A message signed and then encrypted (as Outlook sends it) has its signature checked like any
   signed message, by the server, without the server seeing the decrypted message: the
   browser sends only the signature (without the content, for a signature that carries it)
   and a digest of what was signed, made with the algorithm the signature names. The server
   checks the signature against that digest and judges the certificate as for any signed
   message (the sender's From and Date come from the server's own copy), keeps a valid
   signature's certificate, and the line above the message shows the result.

What it opens: RSA certificates (PKCS#1 v1.5 key transport, which most mail uses, and RSA-OAEP)
and EC certificates (ECDH), with AES-CBC content. Not yet: AES-GCM mail in the newer
*authEnveloped-data* form, and the old 3DES and RC2 ciphers (Rave says so). The `.p12` file must
use AES encryption, as current programs write it (OpenSSL 3, Windows' *AES256-SHA256*,
Thunderbird, macOS); an old 3DES or RC2 file is refused with how to export it again, and so is
a file whose private key belongs to none of its certificates. Decrypting
and importing need Rave opened over https (or on localhost): browsers offer their cryptography
only there.


## Split inbox

Settings → Reading → *Split inbox* (off by default) sorts the inbox into tabs, as Gmail does:
**Primary**, and the kinds of mail you tick under the switch, **Promotions** (newsletters and
offers), **Social** (social networks' notifications), **Updates** (receipts, confirmations,
bills, statements and other automatic mail) and **Forums** (mailing lists and discussion
groups). Promotions and Social are ticked at first. A kind without a tab of its own stays in
Primary, so no mail is ever out of sight, and changing the tabs takes effect at once. Each tab
shows its unread count; on a phone the tabs are a compact row that scrolls sideways. `g` `i`
from another tab goes back to Primary. The folders
connected accounts deliver into have the same tabs. Turning the switch off brings back the one
list of today, with every message in it; the sorting and your choices for senders are kept, so
turning it on again needs no new sorting.

The server sorts every message as it arrives, from a few header fields (list headers,
`Precedence`, `Auto-Submitted`, bulk-mail services' markers) and from what it knows about the
sender: a reply from someone you wrote that mail to, a contact or someone you have written to goes
to Primary, unless they post to a mailing list, which goes with the list. No header a sender writes
can put mail into Primary. Mail from social networks' own addresses
goes to Social. Nothing is looked up elsewhere and nothing leaves the server. Mail that was in the
inbox before you turned the split on is sorted in the background ("Sorting N messages…" next to
the tabs); until then it shows under Primary. A message whose headers the server will not give is
sorted by its sender alone.

A message in the wrong tab: its menu (right-click, press and hold, or Shift+F10) has *Move to
tab*. On a conversation's row it moves the conversation. That teaches Rave the sender: their
other mail in the inbox moves too, and so does what they send later. The notice that follows has
*Undo* and *Only this message*, which moves just that one and leaves the sender as they were. One
move teaches at most 500 senders; select fewer messages to move more.

## Inbox type

Settings → Reading → *Inbox type*, next to the split inbox, lists the inbox the way Gmail's inbox
types do:

- **Default**: one list, newest first (in the split inbox's tabs when that is on).
- **Unread first**: the unread mail at the top, then *Everything else*.
- **Starred first**: the starred mail at the top, then *Everything else*.
- **Sections**: up to four sections of your own, then *Everything else*. Each section is a
  [saved search](search.md#what-search-does), a [tag](#tags-and-the-archive) or an account (a connected
  account's mail, or *Other* for the mail that came to your own mailbox), with a name of its own if
  you give it one; the arrows change their order. This covers Gmail's *Priority inbox* (a saved
  search such as `from:boss@example.com is:unread`) and *Multiple inboxes* without a set
  of rules of its own: whatever a search can find, a section can show. Save the search first
  (it then shows in the folder list), then pick it here.

Each section is a list of its own, newest first, with its count in its heading; a click on the
heading folds the section or opens it again (remembered on that device). A message shows in the
first section it belongs to only, so a starred message from a connected account with a section
before its tag's is listed once, under the account; with conversations on, a conversation with a
message in an earlier section is listed in that one, whole. Reading, starring or tagging a message
moves it to the section it now belongs to. A section shows its first 50 rows and
*Show more* for the rest; the last section open loads on as you scroll, as the one list does.
Where opening a folder opens its newest message (with a reading pane), that is the newest of all
sections, whichever it is in.

It applies to the inbox and to each account's inbox in the folder list, not to other folders, a
year of the archive or a tag's list. The quick filters apply to every section: with *Attachments*
on, each section shows its mail with attachments. As in Gmail, the split inbox's tabs are only for
*Default*: any other inbox type turns them off (sections inside tabs would be confusing), and
*Default* brings them back as they were. The keys go from the last row of one section to the
first of the next (a folded section is skipped), and selecting, acting on selected mail and
opening messages work across sections as in one list. *Select all N matching* is not offered across
sections: select within the loaded rows instead, or turn the quick filter or search on that finds
them. A saved search counts its 5,000 newest messages in the inbox; older ones it finds show under
a later section.

## Mute and follow-up reminders

- **Mute a conversation** you no longer want to hear about: *Mute conversation* in the reading
  pane's *⋯* menu, the bell in the selection bar, or `m` (Gmail set; `k` in the Thunderbird set,
  like Thunderbird's *Ignore thread*). In the inbox the conversation is archived (and marked read)
  at once, with Undo. From then on every new reply in it skips the inbox: it goes to the archive
  marked read, and gives no notification, no push and no `message.received`
  [webhook](webhooks.md); in another folder (where a filter put it) it stays but is quiet. Rave
  knows a reply by its References and In-Reply-To headers, also when a client kept only
  In-Reply-To. This covers mail [fetched from other accounts](other-accounts.md), also those
  delivered into a folder of their own, and mail the server's Sieve filters leave in the inbox.
  Muted rows show a crossed-out bell, and the open message says it is muted, with *Unmute*;
  *Unmute* is also in the *⋯* menu and the selection bar. Without an archive folder, Rave makes
  one named *Archive*. Only new replies leave: what you move back into the inbox yourself (also
  with Undo, in Rave or another mail app), a snoozed message that wakes, a follow-up reminder's
  message, and mail that arrived before you muted the conversation stay there. Muted mail is
  marked read once it is in the archive; when it cannot be moved it stays unread.
- **Follow-up reminders:** *Remind me if no reply…* in the *⋯* menu of a message you sent (from
  your address or one of your identities), or the bell beside *Send* while writing, picks 1, 2,
  3, 5, 7 or 14 days. If nobody else has written in the conversation by then, the sent message
  comes back to the top of the inbox, unread, with a note (*No reply in 3 days*) and a
  notification (*No reply: subject*), like a [snooze](#reading-and-writing). A reply cancels the
  reminder, as does *Cancel reminder* (in the menu, or on the note above the open message); the
  note of a message that came back goes away with *Dismiss*, a reply, or after 30 days. Chosen
  while writing, the days count from when the message is sent (after undo send or *Send later*);
  set later, from then. A waiting reminder shows as a bell on the row in Sent. The message comes
  back as a copy in the inbox; the one in Sent stays. The reminder is about that one message:
  the one you set it on, or the copy Rave put in Sent; if that is gone, only a copy in Sent from
  one of your addresses, never someone else's mail that carries the same Message-ID. A message
  you deleted (only in the trash) ends the reminder; trash and junk get none. Replies count by
  when they arrived, and only from others: your login, identities and connected accounts are you. Like snooze, it comes back while Rave is
  open or the background watch has your login (with notifications on, or other accounts).

## Tags and the archive

- Tags are IMAP keywords, so other mail programs see them. They sit as a tree in the folder list
  ("/" in a name makes a branch), with a colour and, like a folder, a count of its unread
  messages. A tag can show messages from several folders. Open messages or select them and use bulk actions directly from the tag list.
- Mail, Files and Notes share one list of tags, but each lists the tags used there: the sidebar
  and the tag menus show the tags on at least one message, and tags not used anywhere yet, so
  tags made for documents (*Receipt*, *Invoice*) stay out of Mail. Type in a tag menu to find any
  tag, also one used only in Files or Notes; once it is on a message it is listed in Mail too.
  *Show all tags* under the sidebar's tags shows the others, with those hidden in Settings → Tags.
- Tags sit beside the subject in every list, so a tagged row is no taller: up to six names in
  comfortable lists and search results, and coloured dots in narrow compact lists. On a phone they
  follow the preview, cut short.
  A count such as `+2` shows how many names are hidden when chips are shown. Hover over the chips
  or dots to see every tag name.
- Settings → Tags (under *General*, as Mail, Files and Notes share the tags) makes new tags
  (*New tag*: a name, with `/` to nest it, and a colour) and lists every tag with its total
  message count (and how many files and notes have it, when any do), and renames, recolours,
  merges and hides them in the sidebar. Search finds every tag (`tag:`, `label:`), wherever it
  is used.
- A folder tree can be archived as tags: the messages are tagged with the folder's path, moved
  to the archive folder and the empty folders deleted; each tag can be restored as a folder.
- A big archive folder by year: the years sit under it in the folder list with their counts, and
  each opens the archive's list for that year.

<p align="center">
  <img src="screenshots/desktop-tags-settings.webp" alt="Settings, Tags: a Clients branch with three tags, two more tags, message counts and sidebar switches" width="80%">
</p>

## Filters and vacation

- Filters are your server-side Sieve script, so they run when Rave is closed
  (`SIEVE_HOST` and `SIEVE_SCRIPT`, set in the stack): conditions on sender, recipients, subject,
  body, subject or body, size or attachments; actions move, tag, star, mark read, forward, delete,
  save attachments to Files or notify a webhook.
- *Create filter* in the search bar (and under the search tips) opens the filter editor with the
  search's operators as conditions: `from:`, `to:`, `cc:` and `subject:` become "contains" (negated,
  "does not contain"), `has:attachment` the attachment check, and free text "subject or body
  contains" per word (a condition Rave's own filters check, on the subject and the preview); folders, dates, read state, tags, attachment names and invitations have no filter
  equivalent and are listed as not used. *Filter messages like this* in a message's ⋯ menu starts
  with its sender, or anyone at the sender's domain. Such a rule (and one from a filter
  suggestion) is named after what it does
  (*From @example.com → tag Receipts*) until you type a name, goes before the other rules (in a
  server-side Sieve script after *Spam senders*), and stops further rules when it moves or deletes
  (unless you untick it). The editor warns when a rule above already moves the same messages or
  stops further rules for them. *Also apply to the N messages that match now*
  runs the new rule over the mail already there as a job with progress, Stop and Undo for the move
  (forwarding only for new mail). It takes only what the filter would have seen on arrival: mail in
  the inbox (and in the folder the search names with `in:`), never Sent, Drafts, Archive or other
  folders, and never mail from your own addresses. "From contains" looks at the sender's name as
  well as the address, so a filter from `from:"Alice Smith"` files Alice's later mail; "is",
  "starts with" and "ends with" compare the address. When your filters also run on the mail
  server (ManageSieve), the editor warns when a rule the server runs would file the mail before a
  rule only Rave can run sees it, wherever that rule is in the list; with *Stop processing further
  rules* ticked it says when a rule below forwards or answers mail. Filters made first go below
  the *Spam senders* rule and spam tests at the top of a server-side script. If the mail server
  does not take the filters (ManageSieve down or refusing the script), Rave runs all of them on new
  mail until it does. A rule that deletes moves the mail to the Trash, also in a server-side Sieve
  script (it was discarded there); a filter's folder with non-ASCII letters (*Räkningar*) is
  written as such for the server. When the server-side script has changed since Settings listed
  it (another tab, Roundcube), changing or deleting a rule there says so instead of hitting
  another rule. A rule Sieve cannot hold (body, subject-or-body or regex conditions, tags) says
  in the editor that it runs only in Rave, while Rave is connected.
- While you write or change a rule, the editor restates it in plain words below the actions
  (*New mail where the sender is at example.com and it has an attachment: move it to Bills and
  mark it as read.*, in the language you use Rave in) and counts the messages already there that it
  matches, as soon as you stop typing: those in the inbox, where the filter sees new mail, leaving
  out mail from your own addresses (within the search's folders when the rule came from a search).
  *See them in search* opens those messages in a new tab when a search can say the same (sender,
  recipients and subject "contains" or "does not contain", an address's domain, an attachment,
  subject or body words; not "is", "starts with", patterns, size, replies, or "any" of several
  conditions). The count is Rave's own, from the messages it has stored, and asks nothing of the
  mail server. Rave keeps only the start of each message's text, so with a "body contains"
  condition the count says *at least*; for a condition it cannot check on mail already there
  (*Marked as spam by Rspamd*, or the text "does not contain", "is" or a pattern) it says so and
  shows no number. *Also apply to the N messages that match now* is not offered then (with
  *at least* only for a rule that deletes or moves to the trash), and the editor says why.
- *Filter suggestions*: when you keep moving mail from the same sender to the same folder (or
  giving it the same tag), a note after the move asks "You often move mail from X to Y. Create a
  filter?" *Create filter* opens the editor with the sender (or its domain) and the move or tag,
  and *Also apply to existing messages* on offer; *Not for this sender* and *Never ask* turn it
  down. It takes at least 3 times to the same place within 30 days, and that place at least 80 % of
  where that sender's mail went (folders and tags are counted apart). A whole domain is suggested
  when at least 2 of its senders go there, never for webmail domains (gmail.com, outlook.com,
  hotmail, yahoo, icloud.com, proton.me, gmx, web.de, …). Not when a filter with that sender or
  domain and that action exists, and at most once a week per sender. Only your own moves into your
  own folders and the tags you add count: not Archive, Delete, Junk or the Inbox, not mail from
  your own addresses or moved out of Sent or Drafts (and never anyone at your own domain), not filters,
  *Select all N matching* jobs or AI agents. The counts stay in your own database, per sender, for
  90 days. Settings → Filters has the *Suggest filters* switch (off forgets the counts) and the
  senders and domains you turned down, each with Undo.
- *Marked as spam by Rspamd* (offered when the server scans fetched mail, `RSPAMD_SCAN`): a
  condition on the `X-Rave-Spam: Yes` header Rave writes when Rspamd took a fetched message for
  spam ([Spam scanning with Rspamd](other-accounts.md#spam-scanning-with-rspamd)). It is a header
  test, so it also runs in a server-side Sieve script (`header :is "X-Rave-Spam" "Yes"`), and
  any scanner that writes the header can use it. The verdict alone does nothing: with no such
  rule, the mail arrives where it always would. Typical rule: *Marked as spam by Rspamd* → move to
  Junk, stop further rules. Mail already in the inbox has no mark Rave's cache knows, so *Also
  apply to the N messages that match now* finds none for this condition; *Apply to inbox* asks
  the mail server and does.
- *Save attachments to Files* (when Files is on): the matching message's attachments become
  files in a folder of My files you pick (*Saved from mail* unless you choose another, or the
  top of My files), with a link back to the message, the message's tags and, if you like, a tag
  of the action's own; their text is read for search (OCR for scans and photos) as for any file.
  *Which attachments*: PDFs only (the default), PDFs and pictures, or all. Pictures shown in the
  message's text and pictures under 20 kB (signature logos, social icons) are never saved, nor
  S/MIME or PGP signature parts. Rave does the saving, on new mail: also when your filters run on
  the mail server (ManageSieve, or your server-side Sieve script), whose Sieve cannot save files;
  the rule's other actions still run there, and mail the server filed into another folder is
  saved from there. In a server-side script the action is a comment in the rule,
  `# rave:save_files` and its options, which the server skips (a rule that only saves has an
  empty block); another Sieve editor that rewrites the script may drop it, and the rule then just
  stops saving. Rave cannot tell whether a rule kept as Sieve text (one the editor cannot show)
  matched, so a saving rule below such a rule with `stop` in it does not save: Rave does not
  know whether the server got that far. A change to the script made elsewhere counts for saving
  within five minutes, one saved in Rave at once. Each attachment
  is saved once per rule: a restart, a second look at the folder or the same invoice sent again
  does not make a second file (as long as the first is in Files or its trash). *Apply to inbox*
  saves too; *Also apply to the N messages that match now* does not (like forwarding, it is for
  new mail). When Files is at its quota the attachments are skipped (the server log says so) and
  the mail goes on as usual. Not available for AI agents' filters.
- *Notify a webhook* (when webhooks are on): the matching message's sender, subject and date go to
  one of your [webhooks](webhooks.md#mail-a-filter-rule-sends-here) as a `message.filtered` event,
  with the rule's name, never the message text. Only webhooks with *Mail a filter rule sends here*
  ticked can be chosen; the editor links to them when there is none. Use it to have Home Assistant
  or another service react to some mail only, such as the alarm company's
  ([Home Assistant and filter rules](webhooks.md#home-assistant-and-filter-rules)). Rave sends it on
  new mail, also when the rule's other actions run on the mail server (a comment in a server-side
  script, `# rave:notify_webhook` and the hook's id), once per message (alerts that share one
  Message-ID are each announced); not for mail already there.
  A webhook a rule names cannot be deleted until the rule is changed. Not available for AI agents'
  filters.
- Filters an AI agent made are marked *agent* in the list; agents can make filters that only file
  and tag, and change or delete only those ([MCP](mcp.md#filters)).
- A vacation reply with a subject, a message, optional dates and how often one sender gets it.

<p align="center">
  <img src="screenshots/desktop-filters.webp" alt="Settings, Filters: a new filter rule with a condition and a move-to-folder action" width="55%">
</p>
