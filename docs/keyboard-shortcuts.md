# Keyboard shortcuts

Rave has three sets of keyboard shortcuts, like Outlook on the web: **Gmail** (the default),
**Outlook** and **Thunderbird**, or **Off**. Choose one in Settings → **Keyboard shortcuts** (by the
mail program whose keys you know best; each choice says what its main keys are); the choice is
saved with your account, so every browser and device you sign in on follows it. On the same page
you can [change single keys](#your-own-keys) of a set and give keys to the command palette's
commands. Press `?` to see the keys in use, your own included (the list has a *Change* link to the
page). Settings → Reading → *Keyboard* links there too, and the command palette has *Change
keyboard shortcuts*; the settings search finds it as shortcuts, keybindings or hotkeys.

Someone invited to Rave by email picks a set on the invitation's onboarding page too, before
signing in: optional, *Gmail* stays without a choice, and the page says the set can be changed
later on the Keyboard shortcuts page. The choice is kept in that browser and saved to the account
when it is first signed in.

AI agents can read your keys with the MCP tool `list_shortcuts` (scope `settings.read`): every
action and palette command with its keys as they work for you, and the agent tool that does the
same where there is one, so an agent can do it for you or tell you the key. See
[AI agents](mcp.md#tools).

Ctrl+K (⌘K on a Mac) opens the [global search](search.md) in every set but *Off*: mail, chats,
files, contacts, calendar and tasks at once, with *Show all in …* for a product's own search. In
the Outlook and Thunderbird sets `/` opens it too; in the Gmail set `/` is the search of the view
(see [Searching](#searching-gmail-set)). Shortcuts do nothing while you type in a text field,
except Ctrl+K for the global search, the search keys below and Ctrl+P or Ctrl+Shift+P (⌘P,
⌘⇧P) for the command palette. On a Mac, Ctrl+Enter, Ctrl+K and Ctrl+P also work with ⌘ (the
? list shows ⌘); the other Ctrl keys of the Outlook and Thunderbird sets are the Control key on a
Mac as well, since several ⌘ keys (⌘Q, ⌘M, ⌘N) belong to the browser there.

The command palette (Ctrl+P or Ctrl+Shift+P, as in VS Code; ⌘P or ⌘⇧P on a Mac) runs commands by
name from any view and shows each one's key in the set in use (Firefox keeps Ctrl+Shift+P for a
private window, so use Ctrl+P there). Its key again (or Esc) closes it. The palette and the global
search switch to each other with their keys: Ctrl+K in the palette closes it and opens the global
search, Ctrl+P in the global search does the opposite, and what you had typed comes along. Text
that no command matches well offers *Search mail for "…"* and *Search everything for "…"* first,
a leading `/` turns the palette into the mail search (`/is:unread from:anna`, Enter searches),
`@` searches contacts, `#` notes and `!` tasks (with nothing typed, a line under the list names
these prefixes), and mail folders and the connected accounts' inboxes open by name. With nothing typed, what you used
last comes first. See [Search](search.md).

**Context actions.** With a message open, the palette lists what can be done with it first,
under *This message*: Reply, Reply all, Forward, Archive, Delete, Mark as junk (*Not junk* in the
spam folder), Star or Unstar, Mark as read or unread, Move to folder…, Tags…, Snooze… (and
Unsnooze in Snoozed), Mute or Unmute the conversation, Make task and Print. With messages selected,
the selection's actions take their place under *N selected*, as the keys then act on the
selection too. With a task open in Tasks, *This task* has Mark as done (on a board: into its done
column) or Mark as not done, Move to each other column, Assign to me or Assignees, Due date,
Labels, Milestone, Edit the notes, Write a comment, Move to another list…, Copy link, Archive,
Delete and Close the task. Each shows its key (your own keys included; the task panel's fixed
keys unless shortcuts are *Off*) and does what its button and key do. Typing finds them first
too, also by their name in the shortcut list (*Report spam*). They are not kept as recently used.

While messages are selected (with `x`, the `*` keys or the checkboxes), archive, delete, spam,
star, read/unread, move, tags, snooze, mute and assign act on the selection instead of the open message.
Archiving, moving, deleting or reporting spam several at once says how many went where, with
*Undo* (or `z`) for a few seconds, as for one message.
Actions that leave the mail where it is (read/unread, star and tags) keep the selection, as Gmail
does, so you can go on with another action; those that move it (archive, delete, spam, move,
snooze, mute) end it. A selected row that leaves the list afterwards (marked read under the
*Unread* filter, unstarred in Starred) is no longer selected, so a later key never takes mail you
cannot see. A row selected only for a key on the cursor (`Shift+I` or `l` with nothing selected)
is let go again after the action. On a phone every action ends the selection, as in Gmail's app.

## The list's cursor

With no message open (the list on its own, or after `u` or Esc closed one), the next and previous
keys (`j`/`k` and the arrows in the Gmail set, the arrows in every set) move a **cursor** over the
list without opening anything, as in Gmail's list. The row under it has a frame and a bar down its
left edge in the accent colour, drawn over the row so it shows on unread, read, starred and
selected rows in the light and dark themes alike, and is scrolled into view; it stays on the same
message when new mail comes in, and walks the messages of an expanded conversation and the lines of
the search results too. `o` or Enter opens its row.
While nothing is selected, the keys act on the cursor's row: `x` selects it, `s` stars it, and
archive, delete, spam, read/unread, mute, move, tags and snooze take it (its whole conversation in
conversation view) as if it were selected; a row that leaves the list moves the cursor on to the
next one. A menu (`v`, `l`, `b`) closed with Esc leaves the row unselected again.

Entering a list puts the cursor on its first row, as Gmail does: loading the page, opening a
folder or tag, and the `g` jumps (but `g l`, which goes to the search field), so `x`, `o` or `e`
act at once. Not when the folder opens its newest message in the reading pane by itself (then
`j`/`k` step through messages as below), not on a phone, and not with keyboard shortcuts off. The
focus and the list's scroll position stay as they were.

With a message open (in the reading pane or on its own), the same keys open the next or previous
message instead, as Gmail does in a conversation.

<p align="center">
  <img src="screenshots/desktop-shortcuts.webp" alt="The keyboard shortcut reference opened with ? over the inbox: the Gmail set's keys for composing, navigation, actions and selection, the Advanced shortcuts switch, and a Change link to the setting" width="100%">
</p>

## Your own keys

Settings → Keyboard shortcuts lists every action of the set in use with its keys, as VS Code's
keyboard shortcuts editor does, and under **Commands** every command of the [command
palette](#keyboard-shortcuts) that no set has a key for (New task, New event, New contact, New
note, Go to Trash, Go to Files, Toggle dark mode and so on; chat, Files and Notes commands only
where those are on). Commands a set already has an action for share its keys: *New mail* is
*Compose*, *Go to Inbox* is `g i`. The **search** above the list finds actions and commands by name
(in your language or English) and by key (`ctrl`, `g i`, `shift t`).

- **Click a key** and press the new one: it takes the old key's place. **+** adds a key (up to
  four per action), **×** takes one away (an action can be left without a key).
- A key with Ctrl, ⌘ or Alt is taken at once. A plain key waits a moment for a second one, so two
  keys pressed one after the other make a sequence like Gmail's `g` then `i`. Esc cancels (so Esc
  itself cannot be recorded; *Reset* gives an action its Esc back).
- **A key another action already has** is not taken silently: Rave says which action has it and
  moves it only if you say so. A single key that starts another action's sequence (`g` in the
  Gmail set) counts as taken too, as does a sequence that starts with another action's key.
- **↺** next to a changed action gives it the set's keys again; **Reset all** does that for the
  whole set (it shows when you have changed something).
- **Export** saves the set's keys in use (yours included) as a JSON file; **Import** reads such a
  file and, after asking, puts its keys in place of your changes to the set the file was made from
  (a Gmail file changes the Gmail set). Keys the browser keeps are left out of an import.

Your keys are saved with your account and belong to the set they were made in: switching to
another set uses that set's keys (with your changes to it), and switching back brings yours back.
*Off* stays off (and has no keys to change). The `?` list, the command palette and the tooltips
show the keys in use; the `?` list shows the commands you gave keys under *Commands*. As with the
sets, single keys without Ctrl, ⌘ or Alt do nothing while you type, so a letter you chose types
that letter in a draft. A command's key never runs while you type in a text field or an editor,
not even with Ctrl, ⌘ or Alt, and a command this account does not have (New chat without chat)
does nothing. The *Reset* button at the end of the page puts back the Gmail set and leaves your
own keys alone.

Some keys cannot be used, because the browser or the system keeps them or they must keep their
usual job: Tab and Shift+Tab, Ctrl+C, Ctrl+X and Ctrl+V, Ctrl+N, Ctrl+T, Ctrl+W (with or without
Shift), Ctrl+Tab and Ctrl+Shift+Tab, Ctrl+Space, Alt+Tab, Alt+F4, F5, F11, F12,
Ctrl+Shift+I and Ctrl+Shift+J; on a Mac the same with ⌘, and also ⌘Q, ⌘H and ⌘M. A key recorded with ⌘
on a Mac is Ctrl on Windows and Linux (and the other way round), so it works on all your devices.

## Gmail (default)

The keys of [Gmail's list](https://support.google.com/mail/answer/6594), for what Rave has.

### Compose

| Key | Action |
|---|---|
| `c` | Compose a new message |
| `r` | Reply |
| `a` | Reply all |
| `f` | Forward |
| Ctrl+Enter | Send (while writing) |

### Navigation

| Key | Action |
|---|---|
| `j` or ↓ | With no message open: move the [cursor](#the-lists-cursor) down. With one open: the next message (older). In an expanded conversation, its next message in the folder (in search results, its next line) |
| `k` or ↑ | The same, up (newer) |
| `n` / `p` | Next / previous message in the conversation (conversation view) |
| `o` or Enter | Open the message under the cursor |
| `u` or Esc | Back to the list, the cursor on the message. A selection ends first, then a search is cleared (a message covering the list, on a phone or without a reading pane, closes before both) |
| `/` | Search in the view: the mail search in Mail, the settings search in Settings, elsewhere the global search |
| Ctrl+K | Search everything (global search) |
| Ctrl+P or Ctrl+Shift+P | Command palette |
| `?` | Show the keyboard shortcuts |

### Actions

| Key | Action |
|---|---|
| `e` | Archive |
| `}` / `{` | Archive and open the newer / older message |
| `]` / `[` | Remove from the view and open the newer / older message: in a tag's list the tag comes off (the message stays where it is), elsewhere the message is archived |
| `.` | More actions: a menu of all actions for the open message, the selection or the cursor's row |
| `#`, Delete or Backspace | Delete (move to Trash; in Trash, delete for good) |
| `!` | Report spam |
| `z` | Undo the last action (that offered Undo, while its notice shows) |
| `s` | Star / unstar |
| Shift+I | Mark as read |
| Shift+U | Mark as unread |
| `_` | Mark unread from the open message on: it and the later messages of its conversation, then back to the list |
| `;` / `:` | Show / hide the open conversation's list of messages |
| `v` | Move to folder (opens the menu; arrow keys and Enter pick) |
| `l` | Tags (opens the tag menu: type to narrow it, arrow keys and Enter pick, a new name offers *Create tag*; see below) |
| `b` | Snooze |
| `m` | Mute the conversation (again: unmute) |
| Shift+A | Assign the conversation to a member (a [shared mailbox](shared-mailboxes.md#working-together) you can edit; opens the picker) |
| Shift+T | Make a task from the message ([tasks](tasks.md)) |

**The tag menu.** `l` (or the Tags button) opens the tag menu with a field at the top: type part
of a tag's name, in any case, and the list keeps only the tags that have it. The arrow keys move
through what is left and Enter picks the highlighted tag: on an open message it puts the tag on or
takes it off (the check marks show which it has) and the menu stays open for more; on the
selection or the cursor's row it adds the tag and closes. When no tag has the name typed, the
last item is *Create tag "…"*, which makes the tag and puts it on the same messages. Esc closes
the menu and leaves the focus where it was. On a phone the field does not take the focus by
itself, so the keyboard only comes up when you tap it.

Rave shows one message of a conversation at a time with the conversation's messages listed above
it, so `;` and `:` fold that list out and in (Gmail opens and closes every message).

**Advanced shortcuts.** The `?` list has a switch for Gmail's advanced keys: `.`, `;`, `:`, `_`,
`[`, `]`, `{`, `}` and `*` then `r`, `u`, `s` or `t`. Turned off they do nothing and are not
listed (your own keys for those actions are kept for when you turn them on again). The switch is
saved with your account and is on to begin with.

### Selection

| Key | Action |
|---|---|
| `x` | Select the open message, or the one under the cursor |
| `*` then `a` | Select all |
| `*` then `n` | Select none |
| `*` then `r` / `u` | Select read / unread |
| `*` then `s` / `t` | Select starred / unstarred |

### Jumping

| Key | Action |
|---|---|
| `g` then `i` | Inbox |
| `g` then `s` | Starred (a search for `is:starred`, in every folder) |
| `g` then `b` | Snoozed |
| `g` then `t` | Sent |
| `g` then `d` | Drafts |
| `g` then `a` | All mail: a search for `in:all`, every folder but the trash and spam (Rave has no All Mail folder) |
| `g` then Shift+A | Archive (Gmail has no Archive folder; Rave's moved here from `g a`) |
| `g` then `l` | A tag: the mail search with `label:` typed in, your tags (then Gmail's system labels, `inbox`, `unread`, ...) suggested |
| `g` then `c` | Contacts |
| `g` then `k` | Tasks |

Press the second key of a pair within 1.5 seconds. A jump to the folder already shown (`g` `i`
in the inbox) keeps the selection: the open message closes and the cursor goes to the first row,
as in Gmail. A jump to another folder, a search, or the same folder from a quick filter, one year
or one account, ends the selection. Inbox, Sent, Drafts, Snoozed and Archive open
the folder itself (with conversations, quick filters and the reading pane), not a search; Starred
and All mail are searches, as Rave has no such folders, listed with the same rows as a folder (with
the folder each message is in before its tags), not as search results. So is any search made only
of `is:`, `in:`, `label:` and `tag:`; a search for words keeps the results' layout with the matches
marked. None of them puts the cursor in the search field, so `j`/`k` go on to the list at once, and
a message starred or unstarred anywhere shows in Starred straight away. The Calendar has no key in the Gmail set (Gmail has
none); give it one under [Your own keys](#your-own-keys) or use the command palette.

### Searching (Gmail set)

`/` puts the cursor in the mail search, as in Gmail. Enter searches and leaves the field: the
results are the list, the first one is not opened, and `j`/`k` move through them. Esc leaves the
field and keeps the search; Esc again (or the × in the field) clears it. `label:` works as
`tag:` (Rave's tags are Gmail's labels), Gmail's system labels included: `label:unread`,
`label:starred`, `label:inbox`, `label:sent`, `label:drafts`, `label:spam` and `label:trash`
find what they do in Gmail unless you have a tag of that name. `in:all` searches every folder but
the trash and spam.

With Settings → Reading → *Mark as read* set to *On open*, a message opened with Enter (or a
click) is marked read at once; one reached with `j`/`k` or the arrow keys, or the next one shown
after a delete or archive, is marked read after 1.5 seconds, so the messages you step past stay
unread.

Not in Rave, so not in the set: importance (`+`, `-`, `=`), chat (`q`), the toolbar key (`,`),
compose in a new tab (`d`), reply or forward in a new window (Shift+R, Shift+F; Gmail's
Shift+A for reply all there assigns a shared mailbox's conversation in Rave),
next/previous page (`g n`, `g p`: the list loads more as you scroll), inbox sections (`` ` ``,
`~`), the search chips (`g f`) and the sidebar's height (⌘⌥V).

## Outlook

The keys of Outlook on the web and the new Outlook (Microsoft's "Keyboard shortcuts for
Outlook", Outlook set), for what Rave has: `n` new message, `r` or Ctrl+R reply, Shift+R or
Ctrl+Shift+R reply all, Shift+F or Ctrl+Shift+F forward, Ctrl+Enter send, ↓ or Ctrl+. next, ↑ or
Ctrl+, previous, Enter open, Esc back to the list, Alt+Q search mail (in Settings: the settings; in other views everything), Ctrl+K or `/` search everything, `e` archive, Delete delete,
Ctrl+Z undo, Insert flag (star), `q` or Ctrl+Q read, `u` or Ctrl+U unread, Ctrl+Shift+V move to
folder, Ctrl+A select all, Ctrl+Alt+1 / 2 / 4 Mail / Calendar / People, Shift+T make a task
from the message (Outlook's own Ctrl+Shift+K opens the browser console in Firefox), and Shift+A
assign a [shared mailbox](shared-mailboxes.md#working-together)'s conversation (Rave's own).

Ctrl+N is left out (the browser opens a new window and does not let a page have it), so New
message is `n` only.

## Thunderbird

Thunderbird's keys, for what Rave has: Ctrl+M write, Ctrl+R reply, Ctrl+Shift+R reply all, Ctrl+L
forward, Ctrl+Enter send, `f` or ↓ next message, `b` or ↑ previous, Enter open, Esc back to the
list, Ctrl+Shift+K search mail (in Settings: the settings; in other views everything), Ctrl+K or `/` search everything, `a` archive, Delete delete, `j` junk, Ctrl+Z undo, `s` star,
`m` read/unread, `k` mute the conversation (Thunderbird's *Ignore thread*), Ctrl+A select all, Ctrl+Shift+B address book (Contacts), Shift+T make a task
from the message (Thunderbird has no key for that; its Ctrl+D for a new task bookmarks the page
in a browser), and Shift+A assign a [shared mailbox](shared-mailboxes.md#working-together)'s
conversation (Rave's own).

Ctrl+N is left out (the browser keeps it), so Write is Ctrl+M, Thunderbird's other key for it.
Ctrl+Shift+C (calendar) is left out: it opens the browser's developer tools. Ctrl+R, Ctrl+Shift+R
and Ctrl+L are the browser's reload and address bar keys; with the Thunderbird set they reply and
forward while Rave has the focus (click the address bar first to use them for the browser).

## Chat

In a chat these keys act on the message under the pointer or
with the focus, whatever the shortcut set: `e` edit (your own message), `u` mark the chat unread,
`l` copy a link to the message, Ctrl+Shift+S save or forget it, Ctrl+C copy its text (when no
text is selected) and Delete delete it (your own, after asking). With text selected inside one
message, `q` quotes it in a reply (the [*Quote* button](chat.md)), and Esc hides the button. In the empty composer ↑ edits
your last message in its place; there Esc cancels and Enter saves (Shift+Enter is a new line).

## Tasks

In the [task panel](tasks.md#the-task-panel), while it has the focus and you are not typing, in
every set but *Off*: `e` edit the notes, `c` write a comment, `a` assignees (on a list of your own:
assign the task to yourself or not), `l` labels, `m` milestone, `d` due date, and Esc closes the
task. The `?` overlay lists them when the Tasks view is open.

## Notes

In [Notes](notes.md#tabs), in every set but *Off*, also while you write in a note: Ctrl+J (⌘+J
on a Mac) opens the [jump box](notes.md#jump-to-a-note) (in Notes only; elsewhere the key stays the
browser's), Alt+W closes
the note's tab, Alt+→ and Alt+← go to the next and previous tab (round the end), and
Alt+Shift+T reopens the last closed tab. Ctrl+W, Ctrl+Tab and Ctrl+Shift+T stay the browser's
own. On a Mac, ⌥+← and ⌥+→ still move by word while you type, and switch tabs only when the
focus is outside the text; with a single tab, Alt+← keeps its usual meaning (Back). The `?`
overlay lists these keys when Notes is open.

## Files

In Files, while you are not typing: with a file's details shown (beside the list, or the sheet
on a phone), `j` and `k` show the next and previous file of the list in them, folders passed
over (in every set but *Off*); with the preview pane on they step with the details hidden too.
The list's own keys work in every set: ↑ and ↓ move the selection (Shift+↑/↓ extend it,
Ctrl/⌘+↑/↓ move only the focus), and the details and the preview pane follow it; Delete moves
the selection to the trash (Undo in the toast), F2 renames the selected item, and Backspace (or
Alt+↑) goes up a folder. Keys pressed in the preview pane or in a field of the details are
theirs, not the list's. The `?` overlay lists them when Files is open.

## Previews

In an attachment's or a file's preview, whatever the shortcut set: ← and → step to the previous
and next file. On a picture `+` and `-` zoom, `0` fits it, `1` shows it at 100 %, and `R` and
`Shift+R` turn the view right and left. While *Quick edit* is open, `R` and `Shift+R` rotate the
picture itself, Ctrl/⌘+Z undoes the last step, Enter applies a crop, and `D` opens *Draw*. While
drawing, `P` pen, `A` arrow, `E` circle, `R` rectangle, `T` text and `B` blur pick the tool, `[`
and `]` make lines thinner and thicker, Ctrl/⌘+Z undoes a mark, Ctrl/⌘+Shift+Z (or Ctrl+Y)
redoes it, Enter is *Done*, and Esc drops the text being typed, then leaves *Draw* (asking first
when marks would be lost) instead of closing the preview.

## Off

No shortcuts at all, also not `?`, Esc in the message list or Ctrl+Enter in compose. Turn them
back on in Settings → Keyboard shortcuts; your own keys of the other sets are kept.
