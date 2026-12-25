//! Internal stats: the usage counters per user. The counters, their keys
//! and their table are in rave-db (`db::internal_stats`, as the database pool
//! holds them); here what needs the server's types.

pub use crate::db::internal_stats::*;

/// [`Counters::mail_sent`] for a message as it was sent: about its size
/// (bodies, attachments, a signed or encrypted body), its attachments
/// (not inline images), a reply when it has In-Reply-To, a forward when
/// its subject starts with `Fwd:`/`Fw:` or it carries a message.
pub fn sent_message(counters: &Counters, user: &str, m: &crate::smtp::types::SendableMessage) {
    let pgp = m.pgp.as_ref().map_or(0, |p| {
        p.ciphertext.as_ref().map_or(0, String::len) + p.signature.as_ref().map_or(0, String::len) + p.signed_part.as_ref().map_or(0, String::len)
    });
    let bytes = m.text_body.len() + m.html_body.as_ref().map_or(0, String::len) + m.attachments.iter().map(|a| a.data.len()).sum::<usize>() + pgp;
    let attachments = m.attachments.iter().filter(|a| a.content_id.is_none()).count() as u64;
    let reply = m.in_reply_to.as_deref().is_some_and(|r| !r.trim().is_empty());
    let subject = m.subject.trim_start().to_ascii_lowercase();
    let forward = !reply
        && (subject.starts_with("fwd:") || subject.starts_with("fw:") || m.attachments.iter().any(|a| a.content_type.eq_ignore_ascii_case("message/rfc822")));
    counters.mail_sent(user, bytes as u64, attachments, reply, forward);
}

#[cfg(test)]
#[path = "internal_stats_tests.rs"]
mod tests;
