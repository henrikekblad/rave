# Limitations

What Rave does not do, on purpose or because something outside Rave decides it. These are not
listed again in every release's notes. Problems that can be fixed are under *Known issues* in the
[changelog](../CHANGELOG.md), each with a card or an issue, until they are.

## By design

- **With an existing mail server, the mail server owns the users.** On the Debian/Proxmox install
  with a mail server of your own there is no Administration page in Rave: users and passwords are
  made and changed on the mail server. See [Existing mail server](mail-server.md).
- **A Stalwart group's folders are not a shared mailbox in Rave:** there are no members or roles
  to manage in Rave, Archive files the group's mail in your own Archive, and mail sent as the
  group is kept in your own Sent. (Delete and Junk keep it in the group.) See
  [Stalwart](mail-server.md#stalwart).
- **The document editors run at an address of their own,** never under a path of Rave's: they run
  third-party code on untrusted documents and must not share Rave's session and cookies. See
  [the editors' address](../deploy/office/README.md#the-editors-address).
- **Signing a PDF puts a picture of your signature on it,** as when you sign a printout. It is not
  a digital (cryptographic) signature. A PDF that needs a password to open cannot be signed. See
  [Files](files.md#signing-a-pdf).
- **Archives Rave cannot look into are not checked:** 7z, RAR, tar and password-protected zip files
  are marked *not checked*, never *safe*. See
  [Risky attachments and links](privacy-security.md#risky-attachments-and-links).
- **Rave keeps only the start of each message's text,** so a filter's count of matching messages
  is *at least* so many when it looks for words in the body, and some conditions (Rspamd's verdict,
  "does not contain") cannot be counted on mail already there. See
  [Mail](mail.md#filters-and-vacation).
- **S/MIME certificates are not checked with OCSP,** which would tell the certificate authority
  each time you open a message. Revocation lists are used instead, and fetching them is off by
  default. See [S/MIME revocation lists](privacy-security.md#smime-revocation-lists).
- **S/MIME certificates and encrypted S/MIME mail need Rave opened over https:** browsers allow
  the crypto they need only there. See [Mail](mail.md#smime).
- **Messages are not translated by cloud services** (DeepL, Google, Microsoft): they would get
  the text of users' mail. Translation runs in the browser with Mozilla's models, or on a
  LibreTranslate server the administrator runs ([Translation](configuration.md#translation)).
  Mozilla's models translate to and from English, so other pairs go through English, and
  languages without a model are not offered.
- **The public demo leaves out** booking pages, meeting polls, CardDAV, WebDAV, and the Paperless-ngx and Immich
  connections, since anyone can use it.

## Decided elsewhere

- **Chat shows only what the bridges carry.** No bridge carries whether someone is online
  (presence), and in bridged groups people can be invited only where the network's bridge supports
  it (not on Bluesky, for example). See [Chat](chat.md#what-you-can-do).
- **Read, starred and answered from servers without CONDSTORE** (Outlook.com, Exchange) are
  checked for the 200 newest messages of the last 30 days, at most every 15 minutes: those servers
  cannot say what changed. See
  [Other accounts](other-accounts.md#bring-read-starred-and-answered-here).
