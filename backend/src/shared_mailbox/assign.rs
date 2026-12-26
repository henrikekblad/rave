//! Assigning a shared mailbox's conversations to its members, and who
//! answered them (board #262).
//!
//! - **Where it is kept.** In the server database (V027,
//!   `db::shared_assignments`), keyed by the mailbox and the conversation's
//!   thread key (`messages.thread_id`, the root Message-ID, which every
//!   member's copy computes the same from the headers). Not in a member's
//!   own database (the others would not see it), not in the owner's (a
//!   list would open another user's database), and not as IMAP keywords: a
//!   keyword carries no name unless there is one per member (which other
//!   mail programs then show as tags), it is per message rather than per
//!   conversation, and members who only read may not set any.
//! - **Who may.** Members with *Can edit* assign and unassign, to
//!   themselves or another member with *Can edit* (who can answer); every
//!   member sees the assignments. A member removed from the mailbox loses
//!   theirs.
//! - **In memory too.** The assignments are also held per mailbox in a
//!   process-wide copy (loaded at start with the owners, kept in step by
//!   every change here), so a list's *Assigned to me* / *Unassigned* filter
//!   is decided where the list is read, without the server database.
//! - **Answered by.** A member's reply sent as the mailbox from Rave
//!   (`crate::send`) is recorded with its member, and the message it
//!   answered gets `\Answered` in the shared folder, so other mail programs
//!   show it answered too.
//! - Every change goes to the members over the WebSocket
//!   ([`MailEvent::SharedConversations`]); the member it was assigned to by
//!   someone else gets a notification (their mail notifications' switch and
//!   Do not disturb apply).

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use serde::Serialize;

use crate::auth::session::SessionState;
use crate::db;
use crate::db::messages::ThreadFilter;
use crate::db::shared_assignments::{self as rows, Answer, Assignment};
use crate::db::DbError;
use crate::db::shared_mailboxes::{self as store, Role};
use crate::error::{AppError, codes};
use crate::realtime::events::{EventBus, MailEvent, SharedAssigned};

/// Most conversations one change or one look-up takes.
pub const MAX_THREADS: usize = 500;

/// Who a conversation is assigned to, as the members see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Assigned {
    pub assignee: String,
    pub assigned_by: String,
    pub assigned_at: i64,
}

/// Mailbox id → thread key → its assignment.
static INDEX: LazyLock<RwLock<HashMap<i64, HashMap<String, Assigned>>>> = LazyLock::new(Default::default);

fn put(a: Assignment) {
    let mut index = INDEX.write().unwrap_or_else(|e| e.into_inner());
    index.entry(a.mailbox_id).or_default().insert(a.thread_id, Assigned { assignee: a.assignee, assigned_by: a.assigned_by, assigned_at: a.assigned_at });
}

/// Replace the copy with the server database's (at start).
pub fn load(all: Vec<Assignment>) {
    INDEX.write().unwrap_or_else(|e| e.into_inner()).clear();
    for a in all {
        put(a);
    }
}

/// Read the assignments into memory (`super::start`).
pub async fn load_from(server: &db::server::ServerDb) -> Result<(), String> {
    let all = db::server::with_server_db(server, rows::all).await.map_err(|e: DbError| format!("shared mailboxes: {e}"))?;
    load(all);
    Ok(())
}

/// The mailbox is gone: its assignments too.
pub fn forget_mailbox(mailbox_id: i64) {
    INDEX.write().unwrap_or_else(|e| e.into_inner()).remove(&mailbox_id);
}

/// The assignment of each of `threads` that has one.
pub fn assigned(mailbox_id: i64, threads: &[String]) -> HashMap<String, Assigned> {
    let index = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let Some(m) = index.get(&mailbox_id) else { return HashMap::new() };
    threads.iter().filter_map(|t| m.get(t).map(|a| (t.clone(), a.clone()))).collect()
}

/// What a list of a shared folder is limited to (`assigned=` of its query).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// Assigned to the member who asks.
    Me,
    /// Assigned to nobody.
    Nobody,
}

impl Which {
    pub fn parse(s: &str) -> Option<Which> {
        match s {
            "me" => Some(Which::Me),
            "none" => Some(Which::Nobody),
            _ => None,
        }
    }
}

/// The conversations a list of `folder` shows for `login` with `which`:
/// None for a folder outside the shared mailboxes (the filter means
/// nothing there; the whole folder).
pub fn list_threads(folder: &str, login: &str, which: Which) -> Option<ThreadFilter> {
    let root = super::root_of(folder)?;
    let index = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let m = index.get(&root.mailbox_id);
    let login = login.to_lowercase();
    let keys = |only_mine: bool| -> Vec<String> {
        m.into_iter().flatten().filter(|(_, a)| !only_mine || a.assignee == login).map(|(t, _)| t.clone()).collect()
    };
    Some(match which {
        Which::Me => ThreadFilter::Only(keys(true)),
        Which::Nobody => ThreadFilter::Except(keys(false)),
    })
}

/// The data dirs of the mailbox's active members (who is told of changes).
pub async fn member_hashes(server: &db::server::ServerDb, mailbox_id: i64) -> Vec<String> {
    active_members(server, mailbox_id).await.unwrap_or_default().into_iter().map(|(login, _)| db::user_data::hash_email(&login)).collect()
}

/// The mailbox's active members with their roles (none for a deleted mailbox).
pub async fn active_members(server: &db::server::ServerDb, mailbox_id: i64) -> Result<Vec<(String, Role)>, String> {
    db::server::with_server_db(server, move |c| {
        let Some(m) = store::get(c, mailbox_id)? else { return Ok(Vec::new()) };
        if m.disabled_at.is_some() {
            return Ok(Vec::new());
        }
        Ok(store::members(c, mailbox_id)?.into_iter().filter(|m| !m.revoking).map(|m| (m.login, m.role)).collect())
    })
    .await
    .map_err(|e: DbError| format!("shared mailboxes: {e}"))
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Changed {
    pub mailbox_id: i64,
    /// The conversations' keys.
    pub threads: Vec<String>,
    /// Who they are assigned to now (None: nobody).
    pub assignee: Option<String>,
}

fn db_err<E: std::fmt::Display>(e: E) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

/// Assign the conversations of these rows of a shared `folder` to
/// `assignee` (a login), or to nobody: for a member who may change the
/// folder (403 `SHARED_MAILBOX_READ_ONLY` otherwise), to a member with *Can
/// edit* (400 `SHARED_MAILBOX_ASSIGNEE` otherwise). The members are told,
/// and the new assignee notified when someone else assigned it.
pub async fn assign(
    server: &db::server::ServerDb,
    pools: &db::pool::DbPoolManager,
    bus: &EventBus,
    session: &SessionState,
    folder: &str,
    uids: &[u32],
    assignee: Option<&str>,
) -> Result<Changed, AppError> {
    crate::messages::access::may_change(session, folder)?;
    let Some(root) = super::root_of(folder) else {
        return Err(AppError::BadRequest("Conversations are assigned in shared mailboxes only".into()).with_code(codes::SHARED_MAILBOX_ONLY));
    };
    if uids.is_empty() || uids.len() > MAX_THREADS {
        return Err(AppError::BadRequest(format!("Give 1 to {MAX_THREADS} messages")));
    }
    let id = root.mailbox_id;
    let me = session.email.trim().to_lowercase();
    let assignee = assignee.map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty());
    let members = active_members(server, id).await.map_err(db_err)?;
    if !members.iter().any(|(l, r)| *l == me && r.may_send()) {
        // The cache let them through, the database no longer does.
        return Err(super::forbidden(codes::SHARED_MAILBOX_READ_ONLY, "You can read this shared mailbox but not change it"));
    }
    if let Some(who) = &assignee
        && !members.iter().any(|(l, r)| l == who && r.may_send())
    {
        return Err(AppError::BadRequest("Conversations are assigned to members who can edit the mailbox".into()).with_code(codes::SHARED_MAILBOX_ASSIGNEE));
    }

    // Each row's conversation (its first row for the notice).
    let (f, u) = (folder.to_string(), uids.to_vec());
    let found: Vec<(String, String, u32)> = db::pool::with_user_db(pools, &session.user_hash, move |conn| {
        let mut out: Vec<(String, String, u32)> = Vec::new();
        for uid in u {
            if let Some((thread, subject)) = db::mute::thread_of(conn, &f, uid)?
                && !out.iter().any(|(t, _, _)| *t == thread)
            {
                out.push((thread, subject, uid));
            }
        }
        Ok(out)
    })
    .await
    .map_err(db_err::<DbError>)?;
    if found.is_empty() {
        return Err(AppError::BadRequest("These messages cannot be assigned (they have no Message-ID)".into()).with_code(codes::SHARED_MAILBOX_ONLY));
    }
    let threads: Vec<String> = found.iter().map(|(t, _, _)| t.clone()).collect();
    let now = chrono::Utc::now().timestamp();
    {
        let (t, who, by) = (threads.clone(), assignee.clone(), me.clone());
        db::server::with_server_db(server, move |c| rows::set(c, id, &t, who.as_deref(), &by, now)).await.map_err(db_err::<DbError>)?;
    }
    {
        let mut index = INDEX.write().unwrap_or_else(|e| e.into_inner());
        let m = index.entry(id).or_default();
        for t in &threads {
            match &assignee {
                Some(who) => {
                    m.insert(t.clone(), Assigned { assignee: who.clone(), assigned_by: me.clone(), assigned_at: now });
                }
                None => {
                    m.remove(t);
                }
            }
        }
    }

    // The members are told; the new assignee also gets a notice (unless it was them).
    let notice = assignee.as_ref().filter(|who| **who != me).map(|who| {
        let (_, subject, uid) = &found[0];
        (who.clone(), SharedAssigned { by: me.clone(), subject: subject.clone(), folder: folder.to_string(), uid: *uid, count: found.len() as u32 })
    });
    for (login, _) in &members {
        let hash = db::user_data::hash_email(login);
        let assigned = notice.as_ref().filter(|(who, _)| who == login).map(|(_, n)| n.clone());
        bus.publish(&hash, MailEvent::SharedConversations { mailbox_id: id, threads: threads.clone(), assigned }).await;
    }
    if let Some((who, n)) = notice
        && let Some(push) = crate::web_push::global()
    {
        let hash = db::user_data::hash_email(&who);
        tokio::spawn(async move {
            if let Err(e) = push.push_assigned(&hash, &n).await {
                tracing::warn!(error = %e, "Web Push failed (shared mailbox assignment)");
            }
        });
    }
    Ok(Changed { mailbox_id: id, threads, assignee })
}

/// A removed member's assignments go (`super::remove_member`), and the
/// members left are told.
pub async fn forget_assignee(server: &db::server::ServerDb, bus: &EventBus, mailbox_id: i64, login: &str) {
    let l = login.trim().to_lowercase();
    let gone = match db::server::with_server_db(server, move |c| rows::forget_assignee(c, mailbox_id, &l)).await {
        Ok(gone) => gone,
        Err(e) => {
            let e: DbError = e;
            tracing::warn!(error = %e, "Shared mailbox: a removed member's assignments were not cleared");
            return;
        }
    };
    {
        let mut index = INDEX.write().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = index.get_mut(&mailbox_id) {
            for t in &gone {
                m.remove(t);
            }
        }
    }
    let hashes = member_hashes(server, mailbox_id).await;
    if !gone.is_empty() {
        for hash in &hashes {
            bus.publish(hash, MailEvent::SharedConversations { mailbox_id, threads: gone.clone(), assigned: None }).await;
        }
    }
    if let Some(people) = super::presence::forget_member(mailbox_id, login) {
        super::presence::announce(bus, &hashes, mailbox_id, people).await;
    }
}

/// A conversation as the members see it: its assignment and who answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conversation {
    pub thread: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assigned: Option<Assigned>,
    /// Members' replies from Rave, newest first.
    pub answers: Vec<Answer>,
}

/// The assignments and answers of these conversations of the mailbox (only
/// those with either).
pub async fn conversations(server: &db::server::ServerDb, mailbox_id: i64, threads: Vec<String>) -> Result<Vec<Conversation>, AppError> {
    let mut assigned = assigned(mailbox_id, &threads);
    let t = threads.clone();
    let answers = db::server::with_server_db(server, move |c| rows::answers(c, mailbox_id, &t)).await.map_err(db_err::<DbError>)?;
    let mut by_thread: HashMap<String, Vec<Answer>> = HashMap::new();
    for a in answers {
        by_thread.entry(a.thread_id.clone()).or_default().push(a);
    }
    let mut out = Vec::new();
    for thread in threads {
        let a = assigned.remove(&thread);
        let answers = by_thread.remove(&thread).unwrap_or_default();
        if a.is_some() || !answers.is_empty() {
            out.push(Conversation { thread, assigned: a, answers });
        }
    }
    Ok(out)
}

/// The conversation a reply belongs to: its References' root, else what it
/// answers (as `messages.thread_id` is computed).
pub fn reply_thread(in_reply_to: Option<&str>, references: Option<&str>) -> Option<String> {
    let irt = in_reply_to.map(str::trim).filter(|s| !s.is_empty())?;
    db::messages::compute_thread_id(None, Some(irt), references)
}

/// A member's reply sent as the mailbox: who sent it, in reply to what.
pub struct SentReply<'a> {
    /// The member's user hash (their copy of the mailbox).
    pub user_hash: &'a str,
    pub mailbox_id: i64,
    /// The member's login.
    pub member: &'a str,
    pub in_reply_to: Option<&'a str>,
    pub references: Option<&'a str>,
    /// The agent's name when an agent sent it.
    pub agent: Option<&'a str>,
}

/// A member's reply sent as the mailbox (`crate::send`): recorded as
/// answered by them, and the message it answered marked `\Answered` in the
/// mailbox (best effort; with the member's own login, which may change the
/// folder). Not a reply (no In-Reply-To): nothing.
pub async fn record_answer(
    server: &db::server::ServerDb,
    pools: &db::pool::DbPoolManager,
    bus: &EventBus,
    imap: &dyn crate::imap::client::ImapClient,
    creds: &crate::imap::client::ImapCredentials,
    reply: SentReply<'_>,
) {
    let SentReply { user_hash, mailbox_id, member, in_reply_to, references, agent } = reply;
    let Some(thread) = reply_thread(in_reply_to, references) else { return };
    let irt = in_reply_to.unwrap_or_default().trim().to_string();
    let now = chrono::Utc::now().timestamp();
    let (t, i, m, a) = (thread.clone(), irt.clone(), member.to_lowercase(), agent.map(str::to_string));
    if let Err(e) = db::server::with_server_db(server, move |c| rows::record_answer(c, mailbox_id, &t, &i, &m, a.as_deref(), now)).await {
        let e: DbError = e;
        tracing::warn!(error = %e, "Shared mailbox: an answer was not recorded");
        return;
    }
    // The answered message in the member's copy of the mailbox, by its Message-ID.
    if let Some(root) = super::names::root_by_id(mailbox_id) {
        let found = db::pool::with_user_db(pools, user_hash, move |conn| db::messages::find_by_message_id_in(conn, &irt, |f| root.contains(f))).await;
        match found {
            Ok(Some((folder, uid))) => {
                if let Err(e) = imap.add_flags(creds, &folder, uid, &["\\Answered"]).await {
                    tracing::debug!(error = %e, "Shared mailbox: the answered message was not marked \\Answered");
                }
            }
            Ok(None) => {}
            Err(e) => tracing::debug!(error = %e, "Shared mailbox: could not look up the answered message"),
        }
    }
    for hash in member_hashes(server, mailbox_id).await {
        bus.publish(&hash, MailEvent::SharedConversations { mailbox_id, threads: vec![thread.clone()], assigned: None }).await;
    }
}

/// [`record_answer`] with the services the shared mailboxes were started
/// with (`crate::send`, which has no server database at hand).
pub async fn record_answer_now(
    pools: &db::pool::DbPoolManager,
    imap: &dyn crate::imap::client::ImapClient,
    creds: &crate::imap::client::ImapCredentials,
    reply: SentReply<'_>,
) {
    if let Some(ctx) = super::global() {
        record_answer(&ctx.users.server_db, pools, &ctx.users.event_bus, imap, creds, reply).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_follows_the_copy() {
        let owner = "assign-filter@example.com";
        let id = 9_262_101;
        super::super::names::note_owner(owner, id, "Team");
        let a = |t: &str, who: &str| Assignment { mailbox_id: id, thread_id: t.into(), assignee: who.into(), assigned_by: "bob@example.com".into(), assigned_at: 1 };
        put(a("<a@example.com>", "alice@example.com"));
        put(a("<b@example.com>", "bob@example.com"));
        let folder = format!("shared/{owner}");
        assert_eq!(list_threads(&folder, "Alice@example.com", Which::Me), Some(ThreadFilter::Only(vec!["<a@example.com>".into()])));
        let Some(ThreadFilter::Except(mut all)) = list_threads(&format!("{folder}/Archive"), "alice@example.com", Which::Nobody) else { panic!() };
        all.sort();
        assert_eq!(all, ["<a@example.com>", "<b@example.com>"]);
        assert_eq!(list_threads("INBOX", "alice@example.com", Which::Me), None, "not a shared folder");
        let got = assigned(id, &["<b@example.com>".into(), "<c@example.com>".into()]);
        assert_eq!(got.len(), 1);
        assert_eq!(got["<b@example.com>"].assignee, "bob@example.com");
        forget_mailbox(id);
        assert_eq!(list_threads(&folder, "alice@example.com", Which::Me), Some(ThreadFilter::Only(vec![])));
        super::super::names::forget_owner(owner);
    }

    #[test]
    fn a_reply_names_its_conversation() {
        assert_eq!(reply_thread(Some("<b@example.com>"), Some("<a@example.com> <b@example.com>")).as_deref(), Some("<a@example.com>"));
        assert_eq!(reply_thread(Some(" <b@example.com> "), None).as_deref(), Some("<b@example.com>"));
        assert_eq!(reply_thread(None, Some("<a@example.com>")), None, "not a reply");
        assert_eq!(reply_thread(Some(""), None), None);
        assert_eq!(Which::parse("me"), Some(Which::Me));
        assert_eq!(Which::parse("none"), Some(Which::Nobody));
        assert_eq!(Which::parse("all"), None);
    }
}
