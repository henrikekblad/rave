//! The message a sent reply answers gets `\Answered`, the one a forward
//! forwards `$Forwarded` (board #325), as other mail programs do, so they (and the
//! connected account the mail was fetched from, see below) show it.
//!
//! - Set once the message has gone out ([`super::send_and_keep`], after the
//!   SMTP server took it): a send at once, the Outbox's after the undo delay
//!   or at the time picked with Send later. A send undone in the Outbox, or
//!   one that failed, never got that far.
//! - The original is found in Rave's cache by its Message-ID: a reply's
//!   In-Reply-To, a forward's `SendJob::forwarded` (Compose sends the
//!   original's Message-ID; a forward has no In-Reply-To). Every copy the
//!   user has is marked (the same message in Inbox and in an archive folder
//!   on a server without labels). Not in the cache: nothing.
//! - A send as a shared mailbox marks the copies in that mailbox only; the
//!   user's own sends only the copies in the user's personal folders (a
//!   private reply to a team's message is no answer for the team), see
//!   [`personal`]. At most [`MAX_COPIES`] copies per Message-ID.
//! - Done after the message went out and its Sent copy was kept: the send
//!   route spawns it ([`Pending::spawn`]), the Outbox worker runs it after
//!   telling the client the entry was sent, so neither waits for the STOREs.
//! - The cache is changed with the server, so the flag shows without
//!   waiting for the sync, and the cache is what `fetch::flags` reads:
//!   `\Answered` on fetched mail goes back to the account it came from
//!   (`flags_to_source`; for JMAP as `$answered`). `$Forwarded` is not among
//!   the flags that sync sends.
//! - Best effort: a server that refuses the STORE leaves the send sent.

use std::sync::Arc;

use crate::db;
use crate::imap::client::{ImapClient, ImapCredentials, Namespaces};
use crate::realtime::events::{EventBus, MailEvent};

pub(crate) const ANSWERED: &str = "\\Answered";
pub(crate) const FORWARDED: &str = "$Forwarded";

/// The most copies of one Message-ID marked. A Message-ID is not always one
/// message: senders reuse them (newsletters, broken mailers) and spam forges
/// them, so a reply to one must not mark a pile of others.
pub(crate) const MAX_COPIES: usize = 50;
/// UIDs per STORE.
const STORE_CHUNK: usize = 100;

/// The originals of a sent message: (Message-ID, flag to set). A reply's
/// In-Reply-To gets `\Answered`, a forward's original `$Forwarded`.
pub(crate) fn originals(in_reply_to: Option<&str>, forwarded: Option<&str>) -> Vec<(String, &'static str)> {
    [(in_reply_to, ANSWERED), (forwarded, FORWARDED)]
        .into_iter()
        .filter_map(|(id, flag)| Some((id.map(str::trim).filter(|s| !s.is_empty())?.to_string(), flag)))
        .collect()
}

/// Whether `folder` is one of the user's personal folders, which the user's
/// own sends mark: in the server's personal namespace, not one the server
/// shares with the user (Dovecot's `shared/<user>/...`: Rave's shared
/// mailboxes and ACL shares of owners Rave does not manage; Stalwart's
/// `Shared Folders/...`; a public namespace under any prefix). See
/// [`Namespaces`] for a server without NAMESPACE.
pub(crate) fn personal(folder: &str, ns: &Namespaces) -> bool {
    ns.personal(folder)
}

/// The marking a sent message still has to do, done after it went out.
pub(crate) struct Pending {
    user_hash: String,
    creds: ImapCredentials,
    /// Sent as this shared mailbox.
    shared: Option<i64>,
    originals: Vec<(String, &'static str)>,
}

impl Pending {
    pub(crate) fn new(user_hash: &str, creds: ImapCredentials, shared: Option<i64>, originals: Vec<(String, &'static str)>) -> Self {
        Pending { user_hash: user_hash.to_string(), creds, shared, originals }
    }

    /// Mark (see the module) and announce the folders whose flags changed.
    pub(crate) async fn run(self, imap: &dyn ImapClient, pools: &db::pool::DbPoolManager, bus: &EventBus) {
        let user_hash = self.user_hash.clone();
        for folder in mark(imap, pools, &user_hash, &self.creds, self.shared, self.originals).await {
            bus.publish(&user_hash, MailEvent::FlagsChanged { folder }).await;
        }
    }

    /// [`Self::run`] in a task of its own, so the send's answer does not wait.
    pub(crate) fn spawn(self, imap: Arc<dyn ImapClient>, pools: Arc<db::pool::DbPoolManager>, bus: Arc<EventBus>) {
        if self.originals.is_empty() {
            return;
        }
        tokio::spawn(async move { self.run(imap.as_ref(), &pools, &bus).await });
    }
}

/// Mark the originals (see the module), in the shared mailbox `shared` for
/// a send as it, else in the [`personal`] folders. Returns the folders
/// whose cached flags changed.
pub(crate) async fn mark(
    imap: &dyn ImapClient,
    pools: &db::pool::DbPoolManager,
    user_hash: &str,
    creds: &ImapCredentials,
    shared: Option<i64>,
    originals: Vec<(String, &'static str)>,
) -> Vec<String> {
    let mut changed: Vec<String> = Vec::new();
    if originals.is_empty() {
        return changed;
    }
    let root = match shared {
        Some(id) => match crate::shared_mailbox::names::root_by_id(id) {
            Some(root) => Some(root),
            // Not a mailbox Rave knows (now): nowhere to mark.
            None => return changed,
        },
        None => None,
    };
    // The user's own folders by the server's namespaces, as stored with the
    // folder list (`routes::folders`; the name guess until then, see
    // [`Namespaces`]), so a send does not ask the server. A send as a shared
    // mailbox marks in that mailbox and needs none.
    let ns = if root.is_some() {
        Namespaces::default()
    } else {
        db::pool::with_user_db(pools, user_hash, |conn| Ok::<_, db::DbError>(db::folders::namespaces_json(conn)))
            .await
            .map(|json| Namespaces::from_stored(json.as_deref()))
            .unwrap_or_else(|_| Namespaces::guessed())
    };
    let ns = Arc::new(ns);
    for (message_id, flag) in originals {
        let root = root.clone();
        let ns = ns.clone();
        let mid = message_id.clone();
        let copies = db::pool::with_user_db(pools, user_hash, move |conn| {
            db::messages::copies_by_message_id(conn, &mid, |f| match &root {
                Some(r) => r.contains(f),
                None => personal(f, &ns),
            })
        })
        .await;
        let copies = match copies {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!(error = %e, "Could not look up the message a send answered or forwarded");
                continue;
            }
        };
        // Per folder, the copies without the flag yet.
        let mut by_folder: Vec<(String, Vec<u32>)> = Vec::new();
        for (folder, uid, flags) in copies.into_iter().take(MAX_COPIES) {
            if flags.split(',').any(|f| f == flag) {
                continue;
            }
            match by_folder.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, uids)) => uids.push(uid),
                None => by_folder.push((folder, vec![uid])),
            }
        }
        for (folder, uids) in by_folder {
            let mut stored: Vec<u32> = Vec::new();
            for chunk in uids.chunks(STORE_CHUNK) {
                match imap.add_flags_bulk(creds, &folder, chunk, &[flag]).await {
                    Ok(()) => stored.extend_from_slice(chunk),
                    Err(e) => tracing::debug!(error = %e, flag, "The message a send answered or forwarded was not marked"),
                }
            }
            if stored.is_empty() {
                continue;
            }
            let f = folder.clone();
            let saved = db::pool::with_user_db(pools, user_hash, move |conn| {
                for uid in stored {
                    let Some(m) = db::messages::get_single_message(conn, &f, uid)? else { continue };
                    let mut flags: Vec<&str> = m.flags.split(',').filter(|s| !s.is_empty()).collect();
                    if !flags.contains(&flag) {
                        flags.push(flag);
                        db::messages::update_message_flags(conn, &f, uid, &flags.join(","))?;
                    }
                }
                Ok::<_, db::DbError>(())
            })
            .await;
            if let Err(e) = saved {
                tracing::debug!(error = %e, "The answered or forwarded flag was set but not cached");
            }
            if !changed.contains(&folder) {
                changed.push(folder);
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_answers_and_a_forward_forwards() {
        assert_eq!(originals(Some(" <a@example.com> "), None), vec![("<a@example.com>".to_string(), ANSWERED)]);
        assert_eq!(originals(None, Some("<b@example.com>")), vec![("<b@example.com>".to_string(), FORWARDED)]);
        assert!(originals(Some(""), None).is_empty(), "a new message");
        assert!(originals(None, None).is_empty());
    }

    #[test]
    fn only_personal_folders_are_the_users_own() {
        use crate::imap::namespace::Namespace;
        // A server without NAMESPACE: Dovecot's and Stalwart's prefixes, as before.
        let guessed = Namespaces::or_guessed(None);
        for f in ["INBOX", "Archive/2026", "Shared", "Shared Folders Old", "sharedstuff", "Public/Sales"] {
            assert!(personal(f, &guessed), "{f}");
        }
        for f in ["shared/team@example.com", "shared/bob@example.com/Archive", "Shared Folders", "Shared Folders/family@example.com/INBOX"] {
            assert!(!personal(f, &guessed), "{f}");
        }
        // The server's: a public namespace under its own prefix, and no
        // guessing from names it does not use.
        let ns = Namespaces {
            personal: vec![Namespace::new("", Some("/"))],
            other_users: vec![Namespace::new("Other Users/", Some("/"))],
            shared: vec![Namespace::new("Public/", Some("/"))],
        };
        for f in ["INBOX", "shared/team@example.com", "Shared Folders/family@example.com/INBOX"] {
            assert!(personal(f, &ns), "{f}");
        }
        for f in ["Public/Sales", "Other Users/bob@example.com/INBOX"] {
            assert!(!personal(f, &ns), "{f}");
        }
    }
}
