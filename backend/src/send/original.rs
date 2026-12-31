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
//!   user's own sends only the copies outside the shared mailboxes (a
//!   private reply to a team's message is no answer for the team).
//! - The cache is changed with the server, so the flag shows without
//!   waiting for the sync, and the cache is what `fetch::flags` reads:
//!   `\Answered` on fetched mail goes back to the account it came from
//!   (`flags_to_source`; for JMAP as `$answered`). `$Forwarded` is not among
//!   the flags that sync sends.
//! - Best effort: a server that refuses the STORE leaves the send sent.

use crate::db;
use crate::imap::client::{ImapClient, ImapCredentials};

pub(crate) const ANSWERED: &str = "\\Answered";
pub(crate) const FORWARDED: &str = "$Forwarded";

/// The originals of a sent message: (Message-ID, flag to set). A reply's
/// In-Reply-To gets `\Answered`, a forward's original `$Forwarded`.
pub(crate) fn originals(in_reply_to: Option<&str>, forwarded: Option<&str>) -> Vec<(String, &'static str)> {
    [(in_reply_to, ANSWERED), (forwarded, FORWARDED)]
        .into_iter()
        .filter_map(|(id, flag)| Some((id.map(str::trim).filter(|s| !s.is_empty())?.to_string(), flag)))
        .collect()
}

/// Mark the originals (see the module), in the shared mailbox `shared` for
/// a send as it, else outside the shared mailboxes. Returns the folders
/// whose cached flags changed, for the caller to announce.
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
            // No longer a mailbox Rave knows: nowhere to mark.
            None => return changed,
        },
        None => None,
    };
    for (message_id, flag) in originals {
        let root = root.clone();
        let mid = message_id.clone();
        let copies = db::pool::with_user_db(pools, user_hash, move |conn| {
            db::messages::copies_by_message_id(conn, &mid, |f| match &root {
                Some(r) => r.contains(f),
                None => !crate::shared_mailbox::is_shared(f),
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
        for (folder, uid, flags) in copies {
            if flags.split(',').any(|f| f == flag) {
                continue;
            }
            match by_folder.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, uids)) => uids.push(uid),
                None => by_folder.push((folder, vec![uid])),
            }
        }
        for (folder, uids) in by_folder {
            if let Err(e) = imap.add_flags_bulk(creds, &folder, &uids, &[flag]).await {
                tracing::debug!(error = %e, flag, "The message a send answered or forwarded was not marked");
                continue;
            }
            let f = folder.clone();
            let saved = db::pool::with_user_db(pools, user_hash, move |conn| {
                for uid in uids {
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
}
