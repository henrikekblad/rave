# What Rave uses from the mail server

Rave works with any IMAP + SMTP server. Some features depend on what the server offers; this
page lists them and shows the Dovecot 2.4 settings that turn them on. Rave needs no account of
its own: people sign in with their normal mail login.

| Server feature | What it gives in Rave | Without it |
|---|---|---|
| IMAP `IDLE` | New mail in the open folder within a second | Checked every 30 s |
| IMAP `NOTIFY` (RFC 5465) | New mail in *every* folder at once (mail that server filters file into a folder shows up immediately) | Other folders are checked every 30 s |
| Full-text search (FTS) | Search also finds mail Rave has not indexed yet, and words inside attachments (Rave reads them itself) | Rave's own index only (it fills in the background) |
| ManageSieve | Filters run on the server, also when no Rave window is open | Rules are kept in Rave and applied while Rave is watching the mailbox |
| Special-use folders (`\Sent`, `\Drafts`, `\Junk`, `\Trash`, `\Archive`) | Rave finds them whatever they are called | Common names are guessed |
| LMTP | Mail fetched from other accounts is delivered like incoming mail (Sieve, quota, duplicates) | It is appended to Inbox / Junk without server-side filters |
| ACL + shared namespace (bundled Dovecot) | [Shared mailboxes](shared-mailboxes.md) | No shared mailboxes |

## Dovecot 2.4

### IDLE and NOTIFY

Both are on by default. Dovecot announces `NOTIFY` when mailbox list indexes are enabled,
which is the default (`mailbox_list_index = yes`). Rave logs `notify=true` when it starts
watching a mailbox.

### Special-use folders

```
namespace inbox {
  mailbox Sent    { special_use = \Sent    auto = subscribe }
  mailbox Drafts  { special_use = \Drafts  auto = subscribe }
  mailbox Junk    { special_use = \Junk    auto = subscribe }
  mailbox Trash   { special_use = \Trash   auto = subscribe }
  mailbox Archive { special_use = \Archive auto = subscribe }
}
```

### Full-text search (flatcurve)

Optional with Rave: Rave indexes attachment contents itself and stops asking
the server once its own index covers the mailbox (`SERVER_SEARCH=auto`).
[search.md](search.md) explains how to switch Dovecot's FTS off then, and
what other mail programs lose. Keep it if they rely on server-side search.

```
mail_plugins {
  fts = yes
  fts_flatcurve = yes
}
fts_autoindex = yes
fts_search_add_missing = yes

language en {
  default = yes
}
language_tokenizers = generic email-address
language_filters = normalizer-icu snowball stopwords

fts flatcurve {
}
```

Build the index for existing mail once (it then stays up to date by itself):

```bash
doveadm index -A -q '*'
```

To rebuild it from scratch, remove the old index first: `doveadm fts flatcurve remove -A '*'`.

### ManageSieve

```
protocols {
  sieve = yes
}
service managesieve-login {
  inet_listener sieve {
    port = 4190
  }
}
```

and in Rave's `.env`:

```
SIEVE_HOST=mail.example.com
SIEVE_PORT=4190
SIEVE_SCRIPT=active
```

With `SIEVE_SCRIPT` Rave edits the user's active Sieve script itself, so rules made in Rave,
Roundcube's managesieve plugin or Thunderbird's Sieve add-on are one set of rules. Rules Rave's
editor cannot show are kept untouched and can be edited as Sieve text. The vacation responder is
Rave's own, not a Sieve rule: Rave answers new mail itself (also while no window is open, with
`BACKGROUND_WATCH`), so it works on any server; a `vacation` rule already in the script is kept
and shown as Sieve text.

### LMTP for other accounts

Mail Rave fetches from other accounts (Settings → My account → Accounts) is best delivered over LMTP,
so the user's active Sieve script runs on it. See [other-accounts.md](other-accounts.md#dovecot-24-an-lmtp-listener-for-rave)
for the listener, the userdb it needs and `LMTP_HOST`.

### Learning spam from *Mark as Junk*

Rave moves the message to the `\Junk` folder. To teach the spam filter, let Dovecot react to
the move with IMAPSieve, for example to pipe the message to `rspamc learn_spam` (and
`learn_ham` when it is moved out of Junk again). See the
[Dovecot IMAPSieve documentation](https://doc.dovecot.org/main/core/plugins/imap_sieve.html).
With `RSPAMD_URL` set, Rave trains Rspamd itself (spam and ham). With `RSPAMD_SCAN=true` too,
Rspamd also scans the mail Rave fetches from other accounts before it is delivered
([Spam scanning with Rspamd](other-accounts.md#spam-scanning-with-rspamd)).

### Shared mailboxes

[Shared mailboxes](shared-mailboxes.md) use Dovecot's `acl` plugin and a `shared/` namespace.
The bundled server (Docker stack, all-in-one image, LXC install) is set up for them; Rave sets
every right itself with `doveadm acl`, per user. With one mail path for every user (a
`MAIL_HOME` or `MAIL_PATH` without the user in it) the stack leaves them off, and so do the
stack and `rave-admin migrate` while a user has a folder of their own named `shared` (the
namespace would hide it): the log names the Maildir; rename the folder and restart Dovecot (or
run `rave-admin migrate` again). From then on Rave does not let anyone name a folder `shared`.
When a member's rights shrink (removed, or *Read and send* → *Read*), Rave closes their open
IMAP connections with `doveadm kick`. What the stack writes:

```
mail_plugins {
  acl = yes
}
acl_driver = vfile
namespace shared {
  type = shared
  separator = /
  prefix = shared/$user/
  mail_path = %{owner_home}/Maildir
  subscriptions = no
  list = children
}
acl_sharing_map {
  dict file {
    path = /srv/vmail/.rave/acl-sharing.db
  }
}
# A member's IMAP process looks up the owner's home; it needs the uid to.
userdb passwd-file {
  fields {
    uid = 1000
    gid = 1000
  }
}
```

With the `fs` layout (`MAIL_INBOX_DIR`), the namespace also needs
`mail_inbox_path = %{owner_home}/Maildir/<inbox dir>`.

## Other servers

- **Stalwart**: see [Stalwart](#stalwart) below.
- **Gmail / Google Workspace** and **Outlook.com** work where the account allows IMAP with a
  password (usually an app password). They have no ManageSieve and no NOTIFY, so filters stay
  in Rave and folders other than the open one are checked every 30 seconds. Gmail has no
  archive folder: Archive moves mail to `[Gmail]/All Mail` (found by its `\All` flag, in any
  language), which only takes away the Inbox label, as Gmail's own Archive does. Rave does this
  on Gmail only (it says so with `X-GM-EXT-1`): elsewhere a folder flagged `\All`, such as one
  made with Dovecot's virtual plugin, is a search over every folder that takes no mail, so it
  is never the archive (muting makes an Archive folder instead).
- **Servers without special-use flags** (older Courier, Cyrus and cPanel setups): Rave finds the
  trash, spam, Sent and Drafts by their common names (*Deleted Items*, *Junk Mail*), also under
  the inbox (`INBOX.Trash`, `INBOX.Junk`), and Delete everywhere in Rave moves to the same folder.
  Folders the server shares with you (its NAMESPACE answer) are never yours.

## Stalwart

Rave works as a client of [Stalwart](https://stalw.art) (tested with 1.3 and 1.4.0, which behave
the same for Rave): mail stays on Stalwart, Rave keeps its search index and cache. Stalwart also
speaks JMAP, so JMAP clients see the same mailboxes. Rave's `.env`, for Stalwart's default
listeners:

```
IMAP_HOST=mail.example.com
IMAP_PORT=993
SMTP_HOST=mail.example.com
SMTP_PORT=465
SIEVE_HOST=mail.example.com
SIEVE_PORT=4190
SIEVE_SCRIPT=active
```

Port 465 is TLS from the start; with a submission listener on 587 (STARTTLS) use
`SMTP_PORT=587` instead. ManageSieve on 4190 uses STARTTLS.

What works as with Dovecot: signing in with the mail login, the special-use folders (Stalwart
calls them *Sent Items*, *Deleted Items*, *Junk Mail*), new mail within a second or two (also
mail Stalwart's filters file into another folder, although Stalwart has no `NOTIFY`), threads,
drafts, sending with one copy in *Sent Items* (Stalwart keeps none itself), reply, forward,
moving, deleting, junk, flags and Undo, Rave's search (also of attachments), and filters as the
user's active Sieve script, which Stalwart runs on delivery. The `$hasattachment` keywords
Stalwart sets are not shown as tags.

Settings that matter:

- **A real certificate.** Without one Stalwart presents a self-signed certificate for
  `localhost` and makes a new one at every start, so even trusting it with `TLS_CA_CERT_PATH`
  stops sign-ins after Stalwart restarts. Give Stalwart a certificate for its host name (ACME or
  your own).
- **Headers in the search index.** Stalwart answers IMAP searches from its search index, which by
  default holds no headers (1.4 too), so a search for a Message-ID finds nothing. Rave then
  compares the folder's Message-IDs itself (for drafts, snoozed mail, follow-up reminders, muting
  and connected accounts): it reads them once per folder and again only when the folder has
  changed, and for an hour it does not ask the server to search; the first lookup in a large
  folder is still slow. With `headers` added to the index's email fields (`indexEmailFields`, in
  Stalwart's search settings; a restart applies it) the server finds them in new mail. Mail that
  was there before is searchable by header only once Stalwart has reindexed it: create a
  `StoreMaintenance` task with `maintenanceType` `reindexAccounts` (in Stalwart's web admin under
  *Management → Tasks*, or with `stalwart-cli create Task/StoreMaintenance`; see Stalwart's
  [Rebuilding the index](https://stalw.art/docs/storage/indexing#rebuilding-the-index)). Until
  then Rave still finds older mail in a folder whose Message-IDs it has read in the last half hour;
  elsewhere a lookup of older mail finds nothing.
- **An Archive folder.** Stalwart makes none (1.4 neither), so Archive is greyed out and the
  archive swipe deletes. Make a folder named *Archive* (Rave finds it by that name) or one with the
  `\Archive` special use.

Group mailboxes: a Stalwart group's folders show in Rave under *Shared Folders* →
*family@example.com* for each member (subscribed or not), its Inbox, Drafts, Sent Items, Junk
Mail and Deleted Items first, as your own. Members read, flag and move mail there, it is
searched and new mail in it shows at once. Delete and Junk keep a group's message in the group:
it goes to the group's own *Deleted Items* or *Junk Mail* (Not junk back to its Inbox), not the
member's, so the other members still find it. Rave knows these folders from the server's
`NAMESPACE` answer (Stalwart's other users' namespace, `Shared Folders`) and, since Stalwart
gives them no special-use flags, by their names. In a group without a *Deleted Items* folder,
Delete (the button or a swipe) asks first and deletes for good, as in a mailbox without a trash,
and Delete from a notification is refused there (it cannot ask); without *Junk Mail* there is no Junk. Other mail servers' shared folders work the same way: on
Dovecot, folders other users share with you (`shared/<user>/…`, when not a Rave shared mailbox)
and public folders keep their mail in their own tree when it has a Trash or Junk folder. Archive still files the message in your own *Archive*. To send as the group,
add its address as an identity (Settings → My account); the copy goes to the member's own *Sent
Items*. Rave's
[shared mailboxes](shared-mailboxes.md) (members, roles, assignment) are a different thing and
need the bundled Dovecot.

