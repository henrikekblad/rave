# Shared mailboxes

A shared mailbox is one address that several people read, and optionally answer from, such as
`support@example.com` or `info@example.com`. Each member sees it in Mail below their own
folders and keeps their own login, settings and search.

Shared mailboxes need the mail server that comes with Rave (the Docker stack, the all-in-one
image or the Debian / Proxmox LXC install). With an external IMAP server the section is not
shown and the API answers `SHARED_MAILBOX_UNAVAILABLE`.

## Creating one

Administration → Users → **Shared mailboxes** → **New shared mailbox**. Give it:

- **Address**: the login of the mailbox on the mail server (`support@example.com`). It gets a
  random password nobody sees; it cannot sign in to Rave, IMAP or SMTP by itself and is not
  listed among the users.
- **Name**: what members see in the folder list (*Support*).

Mail for the address is delivered to it like to any user, so the address must be one the mail
server accepts (the same domain as the users).

## Members

Add members from the mailbox's card. At most 20 people per mailbox; there is no limit on the
number of mailboxes. Each member has one role:

| Access | What the member can do |
|---|---|
| **Can view** | See every folder and message; marking mail read or unread is shared, so it changes for everyone |
| **Can edit** | Also move, delete, flag and file mail, make folders, and send as the mailbox's address |

(These are the names used for every kind of sharing in Rave; the server stores them as `read`
and `send`.) Members see the mailbox in Settings → **Sharing** under *Shared with me*, with
**Open**; they cannot leave it themselves, only an administrator removes them.

Removing a member takes the mailbox away within seconds: Rave first stops letting them in, then
takes their rights on the mail server, and then deletes their copy of its messages (cache and
search index). Deleting a user, or the mailbox itself, does the same.

## In Mail

The mailbox shows as its own group in the folder tree, with its Inbox, Sent, Drafts, Trash,
Junk and Archive, and folders members make. Read-only members see it marked *Read only* and
get no menus or drag and drop there.

- **Answering**: a reply from a shared folder is sent as the shared address. In your own
  folders the shared address is not offered unless you pick it under *From*.
- **Sending**: mail sent as the shared address goes through the mailbox's own connected account
  (below), never through your login, and the copy lands in the mailbox's Sent folder. A member
  whose access changes to *Can view* while mail waits in the outbox cannot send it any more.
- **Search** finds messages in the shared mailbox too. Every member has their own index.
- **All Sent, All Drafts and All Archive** under your Inbox list the mailbox's Sent, Drafts
  and Archive together with your own, each row named by its mailbox; what you do there stays in
  the mailbox the message is in. See [Mail](mail.md#all-sent-all-drafts-and-all-archive).
- **Notifications** for new mail in the shared Inbox come as push notifications (like your own
  Inbox, within about 30 s); the unread badge counts only your own mail. Their *Archive* and
  *Delete* buttons move the mail to the shared mailbox's own Archive or Trash (never yours), and
  say they could not when it has none; *Reply* in the Android app's notification is refused
  for it (the app says it could not; answer in Rave, from the mailbox's address).
- Snooze, mute, follow-up reminders, filters, filter suggestions and *Empty trash
  automatically* apply only to your own mailbox, and addresses in shared mailboxes are not
  suggested as your own contacts.
- **AI agents and webhooks** see a shared mailbox only when its administrator allows it (below)
  and a member picks it ([AI agents](#ai-agents)).
- **Unsubscribe** takes the shared address off a mailing list, so only members with *Can edit*
  can use it there.

## Working together

So that two people do not answer the same mail, members see what the others are doing in the
mailbox, and a conversation can be given to one of them.

- **Who is reading or replying.** While someone else has a conversation of the mailbox open, its
  row and the bar over the message show an eye with their name (*bob is reading this*); while
  they write a reply or forward to it, a pen (*bob is writing a reply*). It shows within a second
  or two and goes about 45 seconds after they close it, their tab or their computer. Nothing of
  this is stored: it is only in the server's memory while it lasts, and every member sees it,
  members with *Can view* too.
- **Assigning.** A member with *Can edit* gives a conversation to themselves or to another member
  with *Can edit* (members with *Can view* cannot answer, so they are not offered): **Assign…**
  in the message's **⋯** menu, the **Assign** button in the bar over the message, **Assign** on
  the bar for selected messages (several conversations at once), or **Shift+A** in every shortcut
  set. The picker also has *Assign to me* and *Unassign*. The row then shows who has it (*Me*
  when it is you) and the bar over the message *Assigned to bob* or *Assigned to you*. The
  member it was given to gets a notice in Rave and a push notification when someone else
  assigned it (with mail notifications on; Do not disturb holds it back like new mail); a
  conversation you assign to yourself tells nobody. Assignments stay until someone changes them;
  a member who is removed from the mailbox loses theirs (the conversations go back to
  *Unassigned*).
- **Assigned to me / Unassigned.** Above the list of every folder of the mailbox, two chips show
  only the conversations assigned to you, or to nobody. They combine with the quick filters,
  and *Select all N matching* takes what the filter shows.
- **Answered by.** A reply sent from Rave as the mailbox's address is recorded with who sent it
  (and the AI agent, when an agent sent it for them); the row and the bar over the message show
  *Answered by …*, newest first. The message answered is also marked answered (`\Answered`) in
  the mailbox, so other mail programs show the reply arrow; a reply sent from another mail
  program has the arrow there but no name in Rave.

Assignments and answers belong to the mailbox, not to one member: they are kept in the server
database (`server.sqlite`, by the mailbox and the conversation's root Message-ID, which every
member's copy works out the same), so they are the same for everyone and survive a restart. They
are not written into the mail: a keyword on a message can say *assigned* but not to whom, unless
each member had a keyword of their own, which other mail programs would show as tags. Members
see each other's addresses in the Assign picker and in who is reading; the rest of the mailbox's
setup stays with administrators.

## Connected accounts

A shared mailbox gets mail sent to its address. On its card under **Connected accounts** you can
also connect other accounts for it, the same way as under Settings → Accounts
([Accounts](other-accounts.md)): their mail is fetched into the shared mailbox, and an account
marked *Members send through it* is what members with *Can edit* send through. Without
one, members can read but not send. Only administrators connect, change or remove these
accounts.

## AI agents

By default AI agents ([MCP](mcp.md)) never see a shared mailbox. Two things open it to one:

1. An administrator turns on **AI agents** on the mailbox's card (off for new mailboxes). This
   allows its members to give their agents access; it gives no agent access by itself.
2. A member ticks the mailbox on one of their agent tokens or connections in Settings → Apps &
   access (*Include shared mailboxes*, nothing ticked by default). Ticking one asks for the password
   again, as adding a permission does.

An agent never gets more than its member: for a member with *Can view* it only reads the
mailbox (and with `get_assignments` who has which conversation); with *Can edit* it can also move,
file, tag and assign mail there (`assign_conversations`) with `mail.organize`, write
drafts from the mailbox's address with `mail.draft`, and send them with `mail.send`. Sending
is checked again when the mail leaves the outbox, so turning **AI agents** off, removing the
member, changing them to *Can view*, taking `mail.send` from the token or revoking it stops
mail that is still waiting. Removing a member also unticks the mailbox on their tokens;
turning **AI agents** off keeps the ticks but no agent reaches the mailbox until it is turned
on again.

Webhooks follow the same rule: a hook's *All folders* never includes a shared mailbox, but its
folders can be picked under *Folders I pick*, and Rave announces new mail there only while the
member is in the mailbox and its **AI agents** switch is on ([Webhooks](webhooks.md#which-folders)).

## Activity

Each mailbox's card has an **Activity** list: who was added, changed or removed, and who sent
which message (the subject, never the text). A message an agent sent says so, with the token's
name next to the member (*… sent “…” through the AI agent Assistant*). Recipients see only the shared address;
who sent is not written into the message.

## Mail server details

Rave turns on Dovecot's `acl` plugin with a `shared/` namespace and sets the rights itself
(`doveadm acl`); see [What Rave uses from the mail server](mail-server.md#shared-mailboxes).
Rights are given per user, never to `anyone` or `authenticated`, and nobody gets the `admin`
right, so a member cannot share the mailbox further.
