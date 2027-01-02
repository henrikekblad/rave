use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

pub use rave_mail::error::{ConnectError, describe_io, mentions_quota};

/// Stable error codes for the `code` field of the error envelope.
///
/// The frontend translates errors by code (`errors.server` in its messages)
/// and shows the English `message` for codes it does not know, so a code must
/// not change meaning once it is in use. Errors without a specific code keep
/// the generic one of their kind (`BAD_REQUEST`, `INTERNAL_ERROR`, ...).
pub mod codes {
    // Sign-in
    /// Wrong address or password (also a wrong TOTP code, a locked-out or
    /// passkey-only account: the response must not tell these apart).
    pub const INVALID_CREDENTIALS: &str = "INVALID_CREDENTIALS";
    /// Email or password missing.
    pub const CREDENTIALS_REQUIRED: &str = "CREDENTIALS_REQUIRED";
    /// The account is already signed in in this browser.
    pub const DUPLICATE_ACCOUNT: &str = "DUPLICATE_ACCOUNT";
    /// A local-password feature (password change, local MFA enrollment) is not
    /// available while signed in with single sign-on.
    pub const SSO_SESSION: &str = "SSO_SESSION";
    /// An administrator disabled the account (after a correct password).
    pub const ACCOUNT_DISABLED: &str = "ACCOUNT_DISABLED";
    /// The user must choose a new password before anything else.
    pub const PASSWORD_CHANGE_REQUIRED: &str = "PASSWORD_CHANGE_REQUIRED";
    /// An SSO prerequisite is missing (for example WEBAUTHN_RP_ORIGIN for invitations).
    pub const SSO_PRECONDITION: &str = "SSO_PRECONDITION";
    /// Local sign-in is refused because the server allows only single sign-on.
    pub const SSO_REQUIRED: &str = "SSO_REQUIRED";
    /// Removing this provider or administrator link would leave SSO-only sign-in
    /// with no administrator who can sign in.
    pub const SSO_ADMIN_LOCKOUT: &str = "SSO_ADMIN_LOCKOUT";
    /// The SSO invitation link is invalid, expired, used, or revoked.
    pub const INVITATION_INVALID: &str = "INVITATION_INVALID";
    /// Invitations are only for accounts that have never signed in; an
    /// existing user links SSO from Settings → Security.
    pub const INVITATION_EXISTING_ACCOUNT: &str = "INVITATION_EXISTING_ACCOUNT";

    // People outside Rave (files::external, routes/files_external.rs)
    /// A route a person outside Rave cannot use (only Shared with me and
    /// their own account are theirs).
    pub const EXTERNAL_NOT_ALLOWED: &str = "EXTERNAL_NOT_ALLOWED";
    /// People outside Rave are off on this server (FILES_EXTERNAL_USERS).
    pub const EXTERNAL_DISABLED: &str = "FILES_EXTERNAL_DISABLED";
    /// The address belongs to a user of this server: share with them as a user.
    pub const EXTERNAL_IS_USER: &str = "FILES_EXTERNAL_IS_USER";
    /// Not an email address, or no name.
    pub const EXTERNAL_BAD_INPUT: &str = "FILES_EXTERNAL_BAD_INPUT";
    /// A zip of a share's files would hold too many files or bytes
    /// (`routes::files_guest`).
    pub const FILES_ZIP_TOO_LARGE: &str = "FILES_ZIP_TOO_LARGE";
    /// The inviter has invited as many people as one may.
    pub const EXTERNAL_LIMIT: &str = "FILES_EXTERNAL_LIMIT";
    /// No such person among the user's (or, for administrators, any).
    pub const EXTERNAL_NOT_FOUND: &str = "FILES_EXTERNAL_NOT_FOUND";
    /// The account was disabled by an administrator.
    pub const EXTERNAL_ACCOUNT_DISABLED: &str = "FILES_EXTERNAL_ACCOUNT_DISABLED";
    /// The onboarding link is unknown, used, expired or replaced.
    pub const EXTERNAL_INVITE_INVALID: &str = "FILES_EXTERNAL_INVITE_INVALID";
    /// The password is too short or too long.
    pub const EXTERNAL_BAD_PASSWORD: &str = "FILES_EXTERNAL_BAD_PASSWORD";
    /// A browser holds mailbox accounts or one account of a person outside
    /// Rave, never both: sign out (or use a private window) first.
    pub const EXTERNAL_MIXED_BROWSER: &str = "FILES_EXTERNAL_MIXED_BROWSER";
    /// The invitation email could not be sent (account and share are there).
    pub const EXTERNAL_MAIL_FAILED: &str = "FILES_EXTERNAL_MAIL_FAILED";
    /// No way to mail them from the inviter: no server-wide SMTP server, and
    /// neither the login address nor the default identity has a Send
    /// through of its own (account and share are there).
    pub const EXTERNAL_NO_SENDER: &str = "FILES_EXTERNAL_NO_SENDER";
    /// Too many password checks at once on the server: try again shortly
    /// (503 with Retry-After, `files::password_checks`).
    pub const EXTERNAL_BUSY: &str = "FILES_EXTERNAL_BUSY";
    /// The link was sent to that person again too often lately (429).
    pub const EXTERNAL_RESEND_LIMIT: &str = "FILES_EXTERNAL_RESEND_LIMIT";

    // First-run setup (routes/setup.rs)
    /// The first administrator exists (or users do): the page is gone for good.
    pub const SETUP_CLOSED: &str = "SETUP_CLOSED";
    /// The setup code is not the one in the server log.
    pub const SETUP_CODE_INVALID: &str = "SETUP_CODE_INVALID";
    /// RAVE_ADMINS is set and does not name the login.
    pub const SETUP_LOGIN_NOT_ADMIN: &str = "SETUP_LOGIN_NOT_ADMIN";
    /// The first user was made, but the record that makes them administrator
    /// (DATA_DIR/first-admin.json) could not be written (`detail`: the login).
    pub const SETUP_RECORD_FAILED: &str = "SETUP_RECORD_FAILED";
    /// The new password breaks the password rules (PASSWORD_MIN_LENGTH, ...).
    pub const INVALID_NEW_PASSWORD: &str = "INVALID_NEW_PASSWORD";

    // Administration (routes/admin.rs)
    /// Not named in RAVE_ADMINS.
    pub const NOT_ADMIN: &str = "NOT_ADMIN";
    /// No user directory configured, so no administration.
    pub const ADMIN_DISABLED: &str = "ADMIN_DISABLED";
    /// The password (and code) must be entered again first.
    pub const REAUTH_REQUIRED: &str = "REAUTH_REQUIRED";
    /// An administrator without two-step verification (RAVE_ADMIN_REQUIRE_2FA),
    /// or whose session did not go through it.
    pub const ADMIN_2FA_REQUIRED: &str = "ADMIN_2FA_REQUIRED";
    /// Several data directories could belong to the login (or the one found
    /// lacks another's two-step verification): an administrator must look.
    pub const ACCOUNT_NEEDS_ADMIN: &str = "ACCOUNT_NEEDS_ADMIN";
    /// LOGIN_REQUIRE_ADDRESS: the login must be a full email address.
    pub const LOGIN_NOT_ADDRESS: &str = "LOGIN_NOT_ADDRESS";
    /// The authenticator app is set up already: remove it first.
    pub const TOTP_ALREADY_ENROLLED: &str = "TOTP_ALREADY_ENROLLED";
    /// Re-authentication needs the two-step verification code.
    pub const TOTP_REQUIRED: &str = "TOTP_REQUIRED";
    /// Re-authentication needs the second-factor passkey (no TOTP enrolled).
    pub const PASSKEY_REQUIRED: &str = "PASSKEY_REQUIRED";
    /// An administrator cannot do this to themselves or another administrator.
    pub const ADMIN_PROTECTED: &str = "ADMIN_PROTECTED";
    /// The login exists already in the user directory.
    pub const USER_EXISTS: &str = "USER_EXISTS";
    /// No such user in the user directory.
    pub const USER_NOT_FOUND: &str = "USER_NOT_FOUND";
    /// Not a valid login for the user directory.
    pub const INVALID_LOGIN: &str = "INVALID_LOGIN";
    /// The user directory helper failed.
    pub const USER_DIRECTORY_FAILED: &str = "USER_DIRECTORY_FAILED";
    /// Too many user additions, password resets, deletions or exports in a short time.
    pub const RATE_LIMITED: &str = "RATE_LIMITED";
    /// No doveadm API configured: no export or deletion of mail.
    pub const MAIL_ACCESS_UNAVAILABLE: &str = "MAIL_ACCESS_UNAVAILABLE";
    /// The doveadm API failed or could not be reached.
    pub const MAIL_ACCESS_FAILED: &str = "MAIL_ACCESS_FAILED";
    /// The one-time link to a prepared export was used or is too old.
    pub const EXPORT_EXPIRED: &str = "EXPORT_EXPIRED";
    /// A deletion's confirmation was not the user's login.
    pub const CONFIRMATION_MISMATCH: &str = "CONFIRMATION_MISMATCH";
    /// The user is already deleted (waiting for the purge).
    pub const DELETION_PENDING: &str = "DELETION_PENDING";
    /// Restore or purge of a user who is not deleted.
    pub const NOT_PENDING: &str = "NOT_PENDING";

    // Shared mailboxes (`crate::shared_mailbox`)
    /// This server cannot have shared mailboxes (no user directory or
    /// doveadm API, the demo, or a mail server without the shared namespace).
    pub const SHARED_MAILBOX_UNAVAILABLE: &str = "SHARED_MAILBOX_UNAVAILABLE";
    pub const SHARED_MAILBOX_NOT_FOUND: &str = "SHARED_MAILBOX_NOT_FOUND";
    /// The name is empty, too long, or has control characters.
    pub const SHARED_MAILBOX_NAME: &str = "SHARED_MAILBOX_NAME";
    /// A member must be a user of this server (not a shared mailbox, not the
    /// login handed on to another server); `detail` has the login.
    pub const SHARED_MAILBOX_MEMBER: &str = "SHARED_MAILBOX_MEMBER";
    /// A shared mailbox has at most 20 members.
    pub const SHARED_MAILBOX_MEMBER_LIMIT: &str = "SHARED_MAILBOX_MEMBER_LIMIT";
    /// Sending as a shared mailbox the user is no longer a member of.
    pub const SHARED_MAILBOX_NOT_MEMBER: &str = "SHARED_MAILBOX_NOT_MEMBER";
    /// The member may read the shared mailbox but not send as it or change it.
    pub const SHARED_MAILBOX_READ_ONLY: &str = "SHARED_MAILBOX_READ_ONLY";
    /// The shared mailbox has no connected account that sends as this address.
    pub const SHARED_MAILBOX_NO_SEND_ACCOUNT: &str = "SHARED_MAILBOX_NO_SEND_ACCOUNT";
    /// The identity is a shared mailbox's: it goes with the membership.
    pub const IDENTITY_SHARED_MAILBOX: &str = "IDENTITY_SHARED_MAILBOX";
    /// Snooze, mute and follow-up reminders are for the member's own mail,
    /// not a shared mailbox's.
    pub const SHARED_MAILBOX_PERSONAL: &str = "SHARED_MAILBOX_PERSONAL";
    /// The shared mailbox has no Archive or Trash folder to move its mail
    /// to (`detail`: `archive` or `trash`); the member's own are not used.
    pub const SHARED_MAILBOX_NO_FOLDER: &str = "SHARED_MAILBOX_NO_FOLDER";
    /// An AI agent's token does not reach the shared mailbox (not ticked on
    /// the token, or the mailbox does not allow agents), or may not send as it.
    pub const SHARED_MAILBOX_AGENTS: &str = "SHARED_MAILBOX_AGENTS";
    /// Conversations are assigned in a shared mailbox only, and only those
    /// whose messages have a Message-ID.
    pub const SHARED_MAILBOX_ONLY: &str = "SHARED_MAILBOX_ONLY";
    /// A conversation is assigned to a member who can edit the mailbox.
    pub const SHARED_MAILBOX_ASSIGNEE: &str = "SHARED_MAILBOX_ASSIGNEE";

    // Notification actions (`routes::push_actions`)
    /// A quick reply from a notification would go to several recipients, or
    /// to another domain than the original sender's: the user answers in
    /// Rave, where the recipient shows.
    pub const QUICK_REPLY_OPEN_IN_APP: &str = "QUICK_REPLY_OPEN_IN_APP";

    // Connecting to the mail server (see `ConnectError::code`, rave-mail)
    // (and the other `SERVER_*` codes there)
    pub use rave_mail::error::codes::{SERVER_TIMEOUT, SERVER_UNREACHABLE};

    // Sending
    /// The SMTP server did not accept the stored password.
    pub const SMTP_AUTH_FAILED: &str = "SMTP_AUTH_FAILED";
    /// The SMTP server refused the message for good (5xx); `detail` has its reply.
    pub const SEND_REJECTED: &str = "SEND_REJECTED";
    /// Sending failed otherwise; `detail` has the reason.
    pub const SEND_FAILED: &str = "SEND_FAILED";
    /// The server may have sent the message but its answer was lost: not
    /// retried, the user checks the Sent folder.
    pub const SEND_UNCONFIRMED: &str = "SEND_UNCONFIRMED";
    pub const NO_RECIPIENTS: &str = "NO_RECIPIENTS";
    /// A recipient is not an email address; `detail` has it.
    pub const INVALID_RECIPIENT: &str = "INVALID_RECIPIENT";
    pub const EMPTY_MESSAGE: &str = "EMPTY_MESSAGE";
    /// An attachment is over the upload limit; `detail` has the file name.
    pub const ATTACHMENT_TOO_LARGE: &str = "ATTACHMENT_TOO_LARGE";

    // Drafts and storage
    /// The mailbox is over its quota.
    pub const QUOTA_EXCEEDED: &str = "QUOTA_EXCEEDED";
    /// The draft could not be written to the server; `detail` has the reason.
    pub const DRAFT_SAVE_FAILED: &str = "DRAFT_SAVE_FAILED";

    // Folders
    pub const FOLDER_NAME_EMPTY: &str = "FOLDER_NAME_EMPTY";
    pub const FOLDER_NAME_TOO_LONG: &str = "FOLDER_NAME_TOO_LONG";
    pub const FOLDER_NAME_INVALID: &str = "FOLDER_NAME_INVALID";
    /// `shared` at the top: the shared mailboxes' namespace.
    pub const FOLDER_NAME_RESERVED: &str = "FOLDER_NAME_RESERVED";
    /// Inbox, Sent, Drafts, Trash and Junk cannot be renamed or deleted.
    pub const FOLDER_SYSTEM: &str = "FOLDER_SYSTEM";
    pub const FOLDER_EXISTS: &str = "FOLDER_EXISTS";
    /// The IMAP server refused to create/rename/delete; `detail` has its reply.
    pub const FOLDER_CREATE_FAILED: &str = "FOLDER_CREATE_FAILED";
    pub const FOLDER_RENAME_FAILED: &str = "FOLDER_RENAME_FAILED";
    pub const FOLDER_DELETE_FAILED: &str = "FOLDER_DELETE_FAILED";

    // Filters (Sieve)
    /// The Sieve script could not be read (ManageSieve down or refused); `detail` has why.
    pub const SIEVE_UNAVAILABLE: &str = "SIEVE_UNAVAILABLE";
    /// The server did not accept the script; `detail` has its message.
    pub const SIEVE_REJECTED: &str = "SIEVE_REJECTED";
    /// Server-side Sieve is not set up (blocking senders needs it).
    pub const SIEVE_NOT_CONFIGURED: &str = "SIEVE_NOT_CONFIGURED";
    /// The rule cannot be saved as given; `detail` has why.
    pub const FILTER_INVALID: &str = "FILTER_INVALID";
    /// A *Notify a webhook* action names no webhook of the user's that takes
    /// mail from filter rules (`message.filtered`), or webhooks are off.
    pub const FILTER_WEBHOOK_MISSING: &str = "FILTER_WEBHOOK_MISSING";
    /// Server-side Sieve mode: the rule at that place in the script is no
    /// longer the one the client listed (the script changed meanwhile).
    pub const FILTER_CHANGED: &str = "FILTER_CHANGED";

    // Validation of settings and lists
    pub const NAME_REQUIRED: &str = "NAME_REQUIRED";
    pub const NAME_TOO_LONG: &str = "NAME_TOO_LONG";
    pub const EMAIL_REQUIRED: &str = "EMAIL_REQUIRED";
    /// Another identity already has this address (case-insensitive).
    pub const IDENTITY_EMAIL_EXISTS: &str = "IDENTITY_EMAIL_EXISTS";
    /// A connected account's own address: it goes with the account, not on its own.
    pub const IDENTITY_ACCOUNT_ADDRESS: &str = "IDENTITY_ACCOUNT_ADDRESS";
    /// The default identity: another one is made the default before it is deleted.
    pub const IDENTITY_DEFAULT: &str = "IDENTITY_DEFAULT";
    pub const SUBJECT_TOO_LONG: &str = "SUBJECT_TOO_LONG";
    pub const TEMPLATE_TOO_LARGE: &str = "TEMPLATE_TOO_LARGE";
    /// A settings value the server does not accept; `detail` has the field.
    pub const INVALID_SETTING: &str = "INVALID_SETTING";
    /// The uploaded vCard file is missing or unreadable.
    pub const CONTACTS_IMPORT_INVALID: &str = "CONTACTS_IMPORT_INVALID";

    // App tokens (routes/app_tokens.rs)
    /// The user has as many app tokens as allowed.
    pub const TOKEN_LIMIT: &str = "TOKEN_LIMIT";
    /// A token's end date has passed or is too far ahead.
    pub const TOKEN_EXPIRY: &str = "TOKEN_EXPIRY";
    /// An app's OAuth connection has ended and a later date cannot bring it
    /// back (its refresh token is gone): it has to connect again.
    pub const CONNECTION_ENDED: &str = "CONNECTION_ENDED";

    // Tag administration (routes/tag_admin.rs)
    /// Another tag has this name; `detail` has it.
    pub const TAG_EXISTS: &str = "TAG_EXISTS";
    /// A tag job (merge, archive as tags, restore) is running already.
    pub const TAG_JOB_BUSY: &str = "TAG_JOB_BUSY";
    /// "Select all N matching": another job over many messages (a bulk
    /// action or a tag job) is running already.
    pub const BULK_JOB_BUSY: &str = "BULK_JOB_BUSY";
    /// "Select all N matching": deleting for good was not confirmed, or the
    /// messages are not in the trash (they go to the trash first).
    pub const DELETE_NOT_CONFIRMED: &str = "DELETE_NOT_CONFIRMED";
    /// "Select all N matching": the set is not the one the user confirmed
    /// any more (mail came or went); `detail` has the new count.
    pub const BULK_SET_CHANGED: &str = "BULK_SET_CHANGED";
    /// Empty Trash and Junk: the settings were changed since the page loaded them.
    pub const AUTO_EMPTY_CHANGED: &str = "AUTO_EMPTY_CHANGED";
    /// Empty Trash and Junk: a folder turned on or shortened without its preview.
    pub const AUTO_EMPTY_NOT_PREVIEWED: &str = "AUTO_EMPTY_NOT_PREVIEWED";
    /// "Select all N matching" or its Undo: the server renumbered a folder's
    /// messages (UIDVALIDITY changed); `detail` has the folder.
    pub const BULK_FOLDER_RENUMBERED: &str = "BULK_FOLDER_RENUMBERED";
    /// A standard folder (Inbox, Sent, ...) cannot be archived as tags or
    /// restored into; `detail` has the folder.
    pub const FOLDER_NOT_ARCHIVABLE: &str = "FOLDER_NOT_ARCHIVABLE";
    /// There is no archive folder (and it was not to be created).
    pub const ARCHIVE_FOLDER_MISSING: &str = "ARCHIVE_FOLDER_MISSING";
    /// AI agents (MCP) are turned off on this server (`MCP_ENABLED=false`).
    pub const MCP_DISABLED: &str = "MCP_DISABLED";
    /// OAuth for AI agents is off (`MCP_OAUTH_ENABLED=false`, `MCP_ENABLED=false`).
    pub const OAUTH_DISABLED: &str = "OAUTH_DISABLED";
    /// An app's OAuth authorization request is not valid (unknown app, a
    /// redirect URI it did not register, no PKCE); the message says why.
    pub const OAUTH_REQUEST_INVALID: &str = "OAUTH_REQUEST_INVALID";
    /// The user has made as many OAuth clients in Settings (Home Assistant) as allowed.
    pub const OAUTH_CLIENT_LIMIT: &str = "OAUTH_CLIENT_LIMIT";
    /// The Home Assistant address typed in is not an http(s) address of a host.
    pub const HA_ADDRESS_INVALID: &str = "HA_ADDRESS_INVALID";
    /// Webhooks are off on this server (WEBHOOKS_ENABLED=false, DEMO_MODE).
    pub const WEBHOOKS_DISABLED: &str = "WEBHOOKS_DISABLED";
    /// The user has the most webhooks allowed.
    pub const WEBHOOK_LIMIT: &str = "WEBHOOK_LIMIT";
    /// The webhook address is not allowed; `detail`: bad_url | refused | http_not_allowed.
    pub const WEBHOOK_URL_REFUSED: &str = "WEBHOOK_URL_REFUSED";
    /// Filter rules notify the webhook, so it is not deleted; `detail`: their names.
    pub const WEBHOOK_IN_USE: &str = "WEBHOOK_IN_USE";
    /// No Immich server is connected (Settings → Accounts).
    pub const IMMICH_NOT_CONNECTED: &str = "IMMICH_NOT_CONNECTED";
    /// The Immich address is not allowed; `detail`: bad_url | refused | http_not_allowed.
    pub const IMMICH_URL_REFUSED: &str = "IMMICH_URL_REFUSED";
    /// Immich does not know the API key.
    pub const IMMICH_BAD_KEY: &str = "IMMICH_BAD_KEY";
    /// The API key lacks a permission; `detail`: Immich's name for it (`asset.download`).
    pub const IMMICH_PERMISSION: &str = "IMMICH_PERMISSION";
    /// The Immich server could not be reached or failed; `detail`: connect,
    /// timeout, tls, redirect, status <n>.
    pub const IMMICH_UNREACHABLE: &str = "IMMICH_UNREACHABLE";
    /// The address answers, but not as an Immich server.
    pub const IMMICH_NOT_IMMICH: &str = "IMMICH_NOT_IMMICH";
    /// No such photo or album in Immich (or not one the key may see).
    pub const IMMICH_NOT_FOUND: &str = "IMMICH_NOT_FOUND";
    /// An AI agent's own check refused the request (`crate::mcp`: a scope the
    /// token lacks, its send limit). Its message is Rave's, not mail content.
    pub const MCP_REFUSED: &str = "MCP_REFUSED";
    /// AI agents are suspended until the user signs in again: the mail
    /// server rejected the login Rave kept (`crate::mcp::suspend_user`).
    pub const AGENTS_SUSPENDED: &str = "AGENTS_SUSPENDED";
    // Sending to chat with an agent token (`crate::mcp::chat_send`)
    /// Chat is not set up on this server.
    pub const CHAT_NOT_SET_UP: &str = "CHAT_NOT_SET_UP";
    /// The user has not connected chat in Rave yet.
    pub const CHAT_NOT_CONNECTED: &str = "CHAT_NOT_CONNECTED";
    /// No room with this id that the user is in.
    pub const CHAT_ROOM_NOT_FOUND: &str = "CHAT_ROOM_NOT_FOUND";
    /// The chat server did not take the message.
    pub const CHAT_SEND_FAILED: &str = "CHAT_SEND_FAILED";

    // Calendar (routes/calendar.rs)
    /// The repeat rule is refused; `detail` says why (English).
    pub const CALENDAR_RECURRENCE_INVALID: &str = "CALENDAR_RECURRENCE_INVALID";
    /// A meeting someone else organizes (Google, CalDAV), whose guests may not change it.
    pub const CALENDAR_NOT_ORGANIZER: &str = "CALENDAR_NOT_ORGANIZER";
    /// A CalDAV event changed on its server meanwhile; Rave has reloaded it.
    pub const CALENDAR_CONFLICT: &str = "CALENDAR_CONFLICT";
    /// No such calendar among the user's own (or one that was deleted meanwhile).
    pub const CALENDAR_NOT_FOUND: &str = "CALENDAR_NOT_FOUND";
    /// The default calendar (where new events go) cannot be deleted.
    pub const CALENDAR_IS_DEFAULT: &str = "CALENDAR_IS_DEFAULT";
    /// The user has as many calendars as allowed.
    pub const CALENDAR_LIMIT: &str = "CALENDAR_LIMIT";
    /// A calendar needs a name (at most 100 characters).
    pub const CALENDAR_NAME_INVALID: &str = "CALENDAR_NAME_INVALID";
    /// Not a login a calendar can be shared with on this server (unknown,
    /// disabled or being deleted: one answer for all).
    pub const CALENDAR_SHARE_USER_NOT_FOUND: &str = "CALENDAR_SHARE_USER_NOT_FOUND";
    /// Too many logins that could not be shared with; wait a few minutes.
    pub const CALENDAR_SHARE_LOOKUP_LIMIT: &str = "CALENDAR_SHARE_LOOKUP_LIMIT";
    /// A calendar cannot be shared with its owner.
    pub const CALENDAR_SHARE_SELF: &str = "CALENDAR_SHARE_SELF";
    /// The calendar has as many members as allowed, or the member as many
    /// calendars shared with them.
    pub const CALENDAR_SHARE_LIMIT: &str = "CALENDAR_SHARE_LIMIT";
    /// Accounts on another mail server cannot share calendars out.
    pub const CALENDAR_SHARING_CUSTOM_SERVER: &str = "CALENDAR_SHARING_CUSTOM_SERVER";
    /// A CalDAV server refused or failed a change; `detail` is the fetch code
    /// (`auth`, `denied`, `connect`...).
    pub const CALENDAR_SERVER_FAILED: &str = "CALENDAR_SERVER_FAILED";
    /// Invitations were not sent: the user has sent as many as allowed this
    /// hour or day (`ITIP_MAX_PER_HOUR` / `ITIP_MAX_PER_DAY`). The event is saved.
    pub const CALENDAR_INVITES_LIMIT: &str = "CALENDAR_INVITES_LIMIT";
    /// Invitations were not sent: no identity of the user sends as the
    /// meeting's organizer address. The event is saved.
    pub const CALENDAR_INVITES_NO_SENDER: &str = "CALENDAR_INVITES_NO_SENDER";
    /// Invitations are not sent in the demo. The event is saved.
    pub const CALENDAR_INVITES_DEMO: &str = "CALENDAR_INVITES_DEMO";
    /// Invitations from a phone waited for a sign-in (no mail login was
    /// kept to send them with) and were dropped after 14 days.
    pub const CALENDAR_INVITES_EXPIRED: &str = "CALENDAR_INVITES_EXPIRED";
    /// More guests than one event may have (100).
    pub const CALENDAR_TOO_MANY_GUESTS: &str = "CALENDAR_TOO_MANY_GUESTS";
    /// The identity chosen to organize a calendar's meetings is not one of
    /// the user's own addresses.
    pub const CALENDAR_ORGANIZER_INVALID: &str = "CALENDAR_ORGANIZER_INVALID";
    /// A CardDAV contact changed on its server meanwhile; Rave has reloaded it.
    pub const CONTACT_CONFLICT: &str = "CONTACT_CONFLICT";
    /// A contact with nothing to know it by: it needs a name, an address, a
    /// phone number or a company.
    pub const CONTACT_EMPTY: &str = "CONTACT_EMPTY";
    /// Another contact has the address (one of an address book, or for an
    /// AI agent any): the save would remove it, so it is refused.
    pub const CONTACT_ADDRESS_TAKEN: &str = "CONTACT_ADDRESS_TAKEN";
    /// Contacts to merge changed since they were shown (the preview's
    /// token): reviewed again.
    pub const CONTACT_MERGE_STALE: &str = "CONTACT_MERGE_STALE";
    /// A contact of an address book: not merged in Rave (yet).
    pub const CONTACT_MERGE_NOT_OWN: &str = "CONTACT_MERGE_NOT_OWN";
    /// Contacts of one address book that Rave cannot write to (read-only,
    /// or its service not set up here): merged where they are kept.
    pub const CONTACT_MERGE_READ_ONLY: &str = "CONTACT_MERGE_READ_ONLY";
    /// Merging contacts of one address book: the book refused the change of
    /// the contact that stays (`detail`: `conflict`, `read_only`,
    /// `not_kept`, `server:<code>`...). Nothing was deleted or changed.
    pub const CONTACT_MERGE_WRITE: &str = "CONTACT_MERGE_WRITE";
    /// *Merge all likely*: the contacts disagree on a field; left for review.
    pub const CONTACT_MERGE_CONFLICT: &str = "CONTACT_MERGE_CONFLICT";
    /// A merge undone already, or older than the undo window.
    pub const CONTACT_MERGE_GONE: &str = "CONTACT_MERGE_GONE";
    /// The contact that stayed was changed after the merge: keep the
    /// changes or restore it as before (`mode`).
    pub const CONTACT_MERGE_CHANGED: &str = "CONTACT_MERGE_CHANGED";
    /// The contact that stayed was merged again (`detail`: into which) or
    /// deleted: that is undone first.
    pub const CONTACT_MERGE_LATER: &str = "CONTACT_MERGE_LATER";
    /// A later merge or link of the same contacts (`detail`: its log row)
    /// is still in place: that is undone first.
    pub const CONTACT_UNDO_LATER: &str = "CONTACT_UNDO_LATER";
    /// Contacts to link as one person are not of two or more address books
    /// (contacts of one place are merged instead).
    pub const CONTACT_LINK_NOT_LINKABLE: &str = "CONTACT_LINK_NOT_LINKABLE";
    /// Linking with writes to the address books (fill in both, move into
    /// one book), its finish or its undo is already running for the user.
    pub const CONTACT_WRITE_BUSY: &str = "CONTACT_WRITE_BUSY";
    /// An undo of a link's writes could not change every address book back
    /// (`detail`: the contacts, by name); nothing was unlinked. Try again.
    pub const CONTACT_WRITE_PARTIAL: &str = "CONTACT_WRITE_PARTIAL";
    /// A suggested chat link: the person was linked to a contact since.
    pub const CHAT_LINK_LINKED: &str = "CHAT_LINK_LINKED";
    /// Undoing a suggested chat link: the user linked the person to another
    /// contact since.
    pub const CHAT_LINK_CHANGED: &str = "CHAT_LINK_CHANGED";
    // Removing chat messages from Rave, more than one request takes:
    // rave-chat's `routes::actions::CHAT_REMOVE_TOO_MANY`.
    /// Translating messages is off on this server (`TRANSLATE_ENABLED=false`),
    /// or the engine asked for is not the one in use.
    pub const TRANSLATE_DISABLED: &str = "TRANSLATE_DISABLED";
    /// No language model for the pair asked for (Bergamot), or the
    /// LibreTranslate server does not know the language.
    pub const TRANSLATE_NO_MODEL: &str = "TRANSLATE_NO_MODEL";
    /// Mozilla's model registry or files, or the LibreTranslate server, could
    /// not be reached or answered with an error; `detail`: what (`registry`,
    /// `download`, `integrity`, `too_large`, `server`).
    pub const TRANSLATE_UNAVAILABLE: &str = "TRANSLATE_UNAVAILABLE";
}

/// The code for a failed IMAP operation: a connection failure or a full
/// mailbox has its own; anything else gets `otherwise`.
pub fn imap_error_code(e: &rave_mail::imap::error::ImapError, otherwise: &'static str) -> &'static str {
    match e {
        rave_mail::imap::error::ImapError::ConnectionFailed(c) => c.code(),
        other if mentions_quota(&other.to_string()) => codes::QUOTA_EXCEEDED,
        _ => otherwise,
    }
}

/// Structured JSON error envelope returned to clients.
#[derive(Debug, Serialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

/// Body of the error envelope.
#[derive(Debug, Serialize)]
struct ErrorBody {
    code: String,
    message: String,
    status: u16,
    /// Extra text for the translated message (a server's reply, a file name).
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

/// Application-level error type that converts into an Axum response
/// with a structured JSON error envelope.
#[derive(Debug)]
#[allow(dead_code)]
pub enum AppError {
    /// Internal server error (500).
    InternalError(String),
    /// Resource not found (404).
    NotFound(String),
    /// Unauthorized access (401).
    Unauthorized(String),
    /// Bad request (400).
    BadRequest(String),
    /// Service unavailable (503).
    ServiceUnavailable(String),
    /// Any other status, with its own code (413, 415, 422, 502, 504, ...).
    Status {
        status: StatusCode,
        code: &'static str,
        message: String,
    },
    /// `inner` with a specific code (see [`codes`]) in place of its generic
    /// one, and optionally a detail for the translated text. Made with
    /// [`AppError::with_code`]; status and message are `inner`'s.
    Coded {
        code: &'static str,
        detail: Option<String>,
        inner: Box<AppError>,
    },
}

impl AppError {
    /// This error with a specific code (see [`codes`]), keeping its status and message.
    pub fn with_code(self, code: &'static str) -> Self {
        match self {
            AppError::Coded { detail, inner, .. } => AppError::Coded { code, detail, inner },
            other => AppError::Coded { code, detail: None, inner: Box::new(other) },
        }
    }

    /// This error with a detail for the translated text (a server's reply, a
    /// file name). Only sent with a specific code, so call after `with_code`.
    pub fn with_detail(self, detail: impl Into<String>) -> Self {
        match self {
            AppError::Coded { code, inner, .. } => AppError::Coded { code, detail: Some(detail.into()), inner },
            other => other,
        }
    }

    /// The error without its specific code.
    pub fn base(&self) -> &AppError {
        match self {
            AppError::Coded { inner, .. } => inner.base(),
            other => other,
        }
    }

    /// Returns the HTTP status code for this error variant.
    pub fn status_code(&self) -> StatusCode {
        match self {
            AppError::Coded { inner, .. } => inner.status_code(),
            AppError::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            AppError::Status { status, .. } => *status,
        }
    }

    /// Returns the error code string for this error variant.
    pub fn error_code(&self) -> &'static str {
        match self {
            AppError::Coded { code, .. } => code,
            AppError::InternalError(_) => "INTERNAL_ERROR",
            AppError::NotFound(_) => "NOT_FOUND",
            AppError::Unauthorized(_) => "UNAUTHORIZED",
            AppError::BadRequest(_) => "BAD_REQUEST",
            AppError::ServiceUnavailable(_) => "SERVICE_UNAVAILABLE",
            AppError::Status { code, .. } => code,
        }
    }

    /// Returns the human-readable message for this error variant.
    pub fn message(&self) -> &str {
        match self {
            AppError::Coded { inner, .. } => inner.message(),
            AppError::InternalError(msg)
            | AppError::NotFound(msg)
            | AppError::Unauthorized(msg)
            | AppError::BadRequest(msg)
            | AppError::ServiceUnavailable(msg)
            | AppError::Status { message: msg, .. } => msg,
        }
    }
}

/// An error with its status and code, the code also set with `with_code` so a
/// `detail` can be added (Files and the booking pages answer with these).
pub fn status(status: StatusCode, code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Status { status, code, message: message.into() }.with_code(code)
}

/// What the client sees for an internal error: no internal text, a
/// reference that is also in the log entry.
fn internal_message(reference: &str) -> String {
    format!("Something went wrong on the server (reference {reference}). The administrator can find the details in Rave's log.")
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status_code();

        // ServiceUnavailable is returned from many call sites (config checks,
        // pooled IMAP/SMTP errors) that don't log before converting into this
        // type, which left 503s showing up with no trace of why. Log here once,
        // covering every current and future site instead of duplicating a
        // warn! at each one.
        if let AppError::ServiceUnavailable(msg) = self.base() {
            tracing::warn!(message = %msg, code = self.error_code(), "returning 503 Service Unavailable");
        }

        // 500s are logged here too, for the same reason. A plain
        // `InternalError` carries internal text (SQLite, I/O, library errors)
        // that is for the log, not the browser: the client gets a generic
        // message with a reference to find the entry.
        let mut message = self.message().to_string();
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            let reference = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
            tracing::error!(reference = %reference, message = %message, code = self.error_code(), "returning 500 Internal Server Error");
            if matches!(self, AppError::InternalError(_)) {
                message = internal_message(&reference);
            }
        }

        let detail = match &self {
            AppError::Coded { detail, .. } => detail.clone(),
            _ => None,
        };
        let envelope = ErrorEnvelope {
            error: ErrorBody {
                code: self.error_code().to_string(),
                message,
                status: status.as_u16(),
                detail,
            },
        };

        let body = serde_json::to_string(&envelope).unwrap_or_else(|_| {
            r#"{"error":{"code":"INTERNAL_ERROR","message":"Failed to serialize error","status":500}}"#
                .to_string()
        });

        (status, [("content-type", "application/json")], body).into_response()
    }
}

/// A database error's answer (`rave_db::DbError`): a refusal the query
/// function gave on purpose answers with its message (404, 409, 400); any
/// failure (SQLite, the pool, stored data that does not read) is a 500 whose
/// text goes to the log only, as `AppError::InternalError` does.
impl From<rave_db::DbError> for AppError {
    fn from(e: rave_db::DbError) -> Self {
        use rave_db::DbError;
        match e {
            DbError::NotFound(m) => AppError::NotFound(m.into_owned()),
            DbError::Conflict(m) => AppError::Status { status: StatusCode::CONFLICT, code: "CONFLICT", message: m.into_owned() },
            DbError::Invalid(m) => AppError::BadRequest(m.into_owned()),
            failure => AppError::InternalError(format!("Database error: {failure}")),
        }
    }
}

/// A fetch error (other accounts, `rave_mail::fetch`) answers 400 with its
/// code and detail.
impl From<rave_mail::fetch::FetchError> for AppError {
    fn from(e: rave_mail::fetch::FetchError) -> Self {
        let err = AppError::BadRequest(e.to_string()).with_code(e.code);
        match e.detail {
            Some(d) => err.with_detail(d),
            None => err,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.error_code(), self.message())
    }
}

/// A JSON error answer (`{error: {code, message, status}}`) for code that
/// answers with a `Response` rather than an [`AppError`]: the sign-in and
/// admin routes, MCP and its OAuth endpoints.
pub fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        [("content-type", "application/json")],
        serde_json::json!({
            "error": {
                "code": code,
                "message": message,
                "status": status.as_u16()
            }
        })
        .to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    async fn error_to_json(error: AppError) -> (StatusCode, serde_json::Value) {
        let response = error.into_response();
        let status = response.status();
        let body = response.into_body()
            .collect()
            .await
            .expect("body should collect")
            .to_bytes();
        let json: serde_json::Value =
            serde_json::from_slice(&body).expect("body should be valid JSON");
        (status, json)
    }

    #[tokio::test]
    async fn internal_error_returns_500() {
        let (status, json) = error_to_json(AppError::InternalError("Database error: no such table: secret_things".into())).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "INTERNAL_ERROR");
        assert_eq!(json["error"]["status"], 500);
        // The internal text stays in the log; the client gets a reference.
        let message = json["error"]["message"].as_str().unwrap();
        assert!(!message.contains("secret_things") && !message.contains("Database"), "{message}");
        assert!(message.starts_with("Something went wrong on the server (reference "), "{message}");
    }

    #[tokio::test]
    async fn database_errors_answer_as_before() {
        use rave_db::DbError;
        let c = rusqlite::Connection::open_in_memory().unwrap();
        let sql: DbError = c.execute("DELETE FROM secret_things", []).unwrap_err().into();
        let (status, json) = error_to_json(AppError::from(sql.context("Failed to delete"))).await;
        assert_eq!((status, json["error"]["code"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("INTERNAL_ERROR")));
        let message = json["error"]["message"].as_str().unwrap();
        assert!(!message.contains("secret_things") && message.starts_with("Something went wrong"), "{message}");
        let unavailable = AppError::from(DbError::unavailable("This user's data is being removed"));
        assert_eq!(unavailable.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(unavailable.message(), "Database error: This user's data is being removed");
        let (status, json) = error_to_json(AppError::from(DbError::not_found("No such webhook"))).await;
        assert_eq!((status, json["error"]["message"].as_str()), (StatusCode::NOT_FOUND, Some("No such webhook")));
        assert_eq!(AppError::from(DbError::conflict("Taken")).status_code(), StatusCode::CONFLICT);
        let invalid = AppError::from(DbError::invalid("Name too long"));
        assert_eq!((invalid.status_code(), invalid.error_code(), invalid.message()), (StatusCode::BAD_REQUEST, "BAD_REQUEST", "Name too long"));
    }

    #[tokio::test]
    async fn not_found_returns_404() {
        let (status, json) = error_to_json(AppError::NotFound("mailbox missing".into())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(json["error"]["code"], "NOT_FOUND");
        assert_eq!(json["error"]["message"], "mailbox missing");
        assert_eq!(json["error"]["status"], 404);
    }

    #[tokio::test]
    async fn unauthorized_returns_401() {
        let (status, json) = error_to_json(AppError::Unauthorized("bad token".into())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(json["error"]["code"], "UNAUTHORIZED");
        assert_eq!(json["error"]["message"], "bad token");
        assert_eq!(json["error"]["status"], 401);
    }

    #[tokio::test]
    async fn bad_request_returns_400() {
        let (status, json) = error_to_json(AppError::BadRequest("invalid input".into())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(json["error"]["code"], "BAD_REQUEST");
        assert_eq!(json["error"]["message"], "invalid input");
        assert_eq!(json["error"]["status"], 400);
    }

    #[tokio::test]
    async fn service_unavailable_returns_503() {
        let (status, json) =
            error_to_json(AppError::ServiceUnavailable("IMAP down".into())).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json["error"]["code"], "SERVICE_UNAVAILABLE");
        assert_eq!(json["error"]["message"], "IMAP down");
        assert_eq!(json["error"]["status"], 503);
    }

    #[tokio::test]
    async fn coded_error_keeps_status_and_message_with_its_own_code() {
        let err = AppError::BadRequest("Folder name cannot be empty".into()).with_code(codes::FOLDER_NAME_EMPTY);
        let (status, json) = error_to_json(err).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(json["error"]["code"], "FOLDER_NAME_EMPTY");
        assert_eq!(json["error"]["message"], "Folder name cannot be empty");
        assert_eq!(json["error"]["status"], 400);
        assert!(json["error"].get("detail").is_none(), "no detail unless given");
    }

    #[tokio::test]
    async fn coded_error_carries_its_detail() {
        let err = AppError::ServiceUnavailable("Failed to send email: Rejected by server: 554 no".into())
            .with_code(codes::SEND_REJECTED)
            .with_detail("554 no");
        let (status, json) = error_to_json(err).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json["error"]["code"], "SEND_REJECTED");
        assert_eq!(json["error"]["detail"], "554 no");
        assert!(json["error"]["message"].as_str().unwrap().starts_with("Failed to send email"));
    }

    #[test]
    fn detail_without_a_code_is_dropped_and_a_new_code_keeps_the_detail() {
        let plain = AppError::BadRequest("x".into()).with_detail("d");
        assert!(matches!(plain, AppError::BadRequest(_)));
        let recoded = AppError::BadRequest("x".into())
            .with_code(codes::NAME_REQUIRED)
            .with_detail("d")
            .with_code(codes::NAME_TOO_LONG);
        assert_eq!(recoded.error_code(), "NAME_TOO_LONG");
        assert!(matches!(recoded, AppError::Coded { detail: Some(ref d), .. } if d == "d"));
        assert!(matches!(recoded.base(), AppError::BadRequest(_)));
    }

    #[test]
    fn generic_errors_keep_their_generic_codes() {
        assert_eq!(AppError::BadRequest("x".into()).error_code(), "BAD_REQUEST");
        assert_eq!(AppError::ServiceUnavailable("x".into()).error_code(), "SERVICE_UNAVAILABLE");
    }

    #[test]
    fn imap_errors_get_their_codes() {
        use rave_mail::imap::error::ImapError;
        assert_eq!(imap_error_code(&ImapError::ProtocolError("NO [OVERQUOTA] full".into()), "X"), "QUOTA_EXCEEDED");
        assert_eq!(imap_error_code(&ImapError::ConnectionFailed(ConnectError::Timeout), "X"), "SERVER_TIMEOUT");
        assert_eq!(imap_error_code(&ImapError::ProtocolError("NO".into()), "X"), "X");
    }
}
