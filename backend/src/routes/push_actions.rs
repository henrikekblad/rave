//! What a notification's buttons do (#170): the app's and the service
//! worker's Mark as read, Archive and Delete on the mails a push announced,
//! and the app's quick reply to one of them; a task's Done. The push payload
//! names the mails by folder (IMAP name) and UIDs, so these take folder
//! names, not the per-session folder ids of the web's own routes. Chat needs
//! nothing of its own here: the notification calls the routes the web uses
//! (`/chat/rooms/{id}/read`, `/chat/rooms/{id}/messages`). Done is a POST
//! of its own because the app's HTTP client cannot send PATCH.

use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::mcp::reply_identity::{ReplyAccount, extract_header, reply_identity_id};
use crate::routes::AppServices;
use crate::send::SendRequest;
use crate::shared_mailbox::Kind;

/// Most mails one action takes: a push stands for at most 20 new ones, the
/// app's notification lists a few pushes.
const MAX_UIDS: usize = 100;

/// Longest quick reply, in characters.
const MAX_REPLY_CHARS: usize = 10_000;

/// Most of the original quoted below a quick reply, in characters.
const MAX_QUOTE_CHARS: usize = 20_000;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum MailAction {
    /// Mark as read.
    Read,
    /// Move to the archive folder (none: refused).
    Archive,
    /// Move to the trash. Never deletes for good: mail in the trash is
    /// refused.
    Trash,
}

#[derive(Debug, Deserialize)]
pub struct MailActionBody {
    pub action: MailAction,
    pub folder: String,
    pub uids: Vec<u32>,
}

/// `POST /api/push/actions/mail {action, folder, uids}` → `{status, done,
/// failed_uids}`: a mail notification's Mark as read, Archive or Delete.
/// Mail already in the archive (Archive) is left where it is. Mail in a
/// shared mailbox goes to that mailbox's Archive or Trash
/// ([`special_folder`]).
pub async fn mail(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Json(b): Json<MailActionBody>,
) -> Result<Response, AppError> {
    let mut uids = b.uids;
    uids.sort_unstable();
    uids.dedup();
    if uids.is_empty() || uids.len() > MAX_UIDS {
        return Err(AppError::BadRequest(format!("Give 1 to {MAX_UIDS} UIDs")));
    }
    let folder = b.folder;
    let asked = uids.len();
    let answer = match b.action {
        MailAction::Read => crate::messages::set_flags(&session, &services, &folder, uids, vec!["\\Seen".to_string()], true).await?,
        MailAction::Archive => {
            let archive = match special_folder(&session, &services, &folder, Kind::Archive).await? {
                Some(f) => f,
                None => {
                    let (folders, all_mail) = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, |c| {
                        Ok::<_, db::DbError>((db::folders::get_all_folders(c)?, db::folders::all_mail_takes_moves(c)))
                    })
                    .await
                    .map_err(AppError::from)?;
                    crate::tag_jobs::find_archive(&folders, all_mail).ok_or_else(|| AppError::NotFound("There is no archive folder".to_string()))?
                }
            };
            if archive == folder {
                return Ok(Json(serde_json::json!({ "status": "ok", "done": 0, "failed_uids": [] })).into_response());
            }
            crate::messages::move_messages(&session, &services, &folder, &archive, uids).await?
        }
        MailAction::Trash => {
            let trash = match special_folder(&session, &services, &folder, Kind::Trash).await? {
                Some(f) => f,
                None => db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, |c| Ok(crate::filters::trash_folder(c)))
                    .await
                    .map_err(AppError::InternalError)?,
            };
            if trash == folder {
                return Err(AppError::BadRequest("The mail is in the trash already".to_string()));
            }
            crate::messages::move_messages(&session, &services, &folder, &trash, uids).await?
        }
    };
    let done = asked.saturating_sub(answer.failed_uids.len());
    Ok(Json(serde_json::json!({ "status": "ok", "done": done, "failed_uids": answer.failed_uids })).into_response())
}

/// For mail in a shared mailbox, that mailbox's own Archive or Trash (as
/// the member names it), never the member's own: its mail stays in it.
/// Likewise the Trash of a tree the mail server shares (a Stalwart group,
/// `imap::namespace`; its Archive stays the user's, as in the web app).
/// None for a personal folder. A shared mailbox or tree without the folder
/// is refused (404 `SHARED_MAILBOX_NO_FOLDER`).
async fn special_folder(session: &SessionState, services: &AppServices, folder: &str, kind: Kind) -> Result<Option<String>, AppError> {
    let Some(root) = crate::shared_mailbox::names::root_of(folder) else {
        if kind != Kind::Trash {
            return Ok(None);
        }
        let f = folder.to_string();
        let tree = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
            let ns = crate::imap::namespace::Namespaces::from_stored(db::folders::namespaces_json(c).as_deref());
            if ns.tree_of(&f).is_none() {
                return Ok::<_, db::DbError>(None);
            }
            let list: Vec<(String, String)> = db::folders::get_all_folders(c)?.into_iter().map(|f| (f.name, f.flags)).collect();
            Ok(Some(ns.tree_special(&list, &f, kind)))
        })
        .await
        .map_err(AppError::from)?;
        return match tree {
            None => Ok(None),
            Some(Some(trash)) => Ok(Some(trash)),
            Some(None) => Err(AppError::NotFound("The shared folders have no trash folder".to_string())
                .with_code(crate::error::codes::SHARED_MAILBOX_NO_FOLDER)
                .with_detail(kind.as_str())),
        };
    };
    let wanted = root.special(kind);
    let folders = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, db::folders::get_all_folders)
        .await
        .map_err(AppError::from)?;
    if !folders.iter().any(|f| f.name == wanted) {
        return Err(AppError::NotFound(format!("The shared mailbox has no {} folder", kind.folder()))
            .with_code(crate::error::codes::SHARED_MAILBOX_NO_FOLDER)
            .with_detail(kind.as_str()));
    }
    Ok(Some(wanted))
}

#[derive(Debug, Deserialize)]
pub struct ReplyBody {
    pub folder: String,
    pub uid: u32,
    pub text: String,
}

/// `POST /api/push/actions/reply {folder, uid, text}` → the Outbox entry
/// (`{id, send_after, …}`): a plain-text reply from the app's notification,
/// as the web's Reply would write it (`useReplyToOpenMessage`): to the
/// Reply-To or the sender, "Re: " subject, In-Reply-To and References, the
/// original quoted below "On <date>, <sender> wrote:" in the user's
/// language, from the identity the web would pick
/// ([`crate::mcp::reply_identity`]). It goes through the Outbox, after the
/// user's undo-send delay, as the web's sends do. Not for mail in a shared
/// mailbox (the web answers it from the mailbox's address): refused. The
/// notification does not show the recipient, so a reply that would go to
/// several, or to another domain than the original From's (a Reply-To
/// elsewhere), is refused too (400 `QUICK_REPLY_OPEN_IN_APP`): the app
/// says it could not, and the user answers in Rave, where they see it.
pub async fn reply(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Json(b): Json<ReplyBody>,
) -> Result<Response, AppError> {
    let text = b.text.trim_end();
    if text.trim().is_empty() {
        return Err(AppError::BadRequest("The reply is empty".to_string()));
    }
    if text.chars().count() > MAX_REPLY_CHARS {
        return Err(AppError::BadRequest("The reply is too long".to_string()));
    }
    if crate::shared_mailbox::is_shared(&b.folder) {
        return Err(AppError::BadRequest("Reply to a shared mailbox's mail in Rave".to_string()));
    }
    crate::messages::may_read(&session, &b.folder)?;
    let detail = crate::messages::read(&session, &services, None, &b.folder, b.uid).await?;
    let pool = &services.db_pool_manager;
    let (identities, accounts, tz) = db::pool::with_user_db(pool, &session.user_hash, |c| {
        Ok((db::identities::list_identities(c)?, db::fetch_accounts::list_accounts(c)?, db::calendar::saved_time_zone(c)))
    })
    .await
    .map_err(AppError::InternalError)?;
    let lang = crate::push_text::lang_for(pool, Some(&services.server_db), &session.user_hash).await;
    let tx = crate::push_text::Texts::new(lang);

    let mine: Vec<String> = identities.iter().map(|i| i.email.trim().to_lowercase()).chain([session.email.trim().to_lowercase()]).collect();
    let to = reply_to(&detail, &mine);
    if to.is_empty() {
        return Err(AppError::BadRequest("The message has no sender to reply to".to_string()));
    }
    // The notification does not show who the reply goes to: only to the
    // one sender's own domain, so that a forged From with someone else's
    // Reply-To cannot draw a reply from the lock screen.
    if let Err(why) = safe_recipient(&to, &detail.from_address) {
        return Err(AppError::BadRequest(format!("Open the message in Rave to reply: {why}"))
            .with_code(crate::error::codes::QUICK_REPLY_OPEN_IN_APP));
    }
    let to: Vec<String> = to.into_iter().map(|(_, m)| m).collect();
    let raw = detail.raw_headers.as_str();
    let message_id = extract_header(raw, "Message-ID");
    let refs = extract_header(raw, "References");
    // A line break or other control character would start a header of the
    // sender's choosing.
    if [&message_id, &refs].iter().any(|h| h.as_deref().is_some_and(|v| v.chars().any(char::is_control) || v.len() > 8000)) {
        return Err(AppError::BadRequest("The message's Message-ID or References header is malformed".to_string()));
    }
    let references = match (refs, &message_id) {
        (Some(refs), Some(id)) => Some(format!("{refs} {id}")),
        (None, Some(id)) => Some(id.clone()),
        (refs, None) => refs,
    };
    let recipients: Vec<String> = detail.to_addresses.iter().chain(&detail.cc_addresses).map(|a| a.address.clone()).collect();
    let accounts: Vec<ReplyAccount> = accounts.into_iter().map(|a| ReplyAccount { id: a.id, name: a.name, username: a.username }).collect();
    let identity = reply_identity_id(&recipients, Some(raw), detail.fetched_from.as_deref(), &identities, &accounts);

    let wrote = tx.get("reply.wrote", &[("date", &quote_date(&detail.date, tz.as_deref())), ("from", &detail.from_address)]);
    let original = crate::snippet::body_text(detail.text.as_deref(), detail.html.as_deref());
    let body = format!("{text}\n\n{}", quote(&wrote, &original));

    let req = SendRequest {
        to,
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: reply_subject(&detail.subject),
        text_body: Some(body),
        html_body: None,
        in_reply_to: message_id,
        references,
        forwarded: None,
        draft_id: None,
        from_identity_id: identity,
        pgp: None,
        send_at: None,
        follow_up_days: None,
    };
    let queued = crate::outbox::enqueue(&session, &services.config, &services.outbox_worker_manager, &services.event_bus, pool, req).await?;
    Ok(Json(queued).into_response())
}

/// Who the reply goes to, as the web's `replyRecipients` (Reply, not Reply
/// all): the Reply-To when there is one, else the sender; for the user's
/// own message (`mine`: their addresses, lower case) its To without their
/// addresses, else its Reply-To without them, else the sender. Each as
/// (address, `Name <address>`).
fn reply_to(detail: &crate::messages::types::MessageDetailResponse, mine: &[String]) -> Vec<(String, String)> {
    let is_mine = |a: &str| mine.contains(&a.trim().to_lowercase());
    let reply_to = header_mailboxes(&detail.raw_headers);
    let from = mailbox(Some(detail.from_name.as_str()), &detail.from_address).map(|m| (detail.from_address.trim().to_string(), m));
    if !is_mine(&detail.from_address) {
        return if reply_to.is_empty() { from.into_iter().collect() } else { reply_to };
    }
    let others: Vec<(String, String)> =
        detail.to_addresses.iter().filter(|a| !is_mine(&a.address)).filter_map(|a| Some((a.address.trim().to_string(), mailbox(a.name.as_deref(), &a.address)?))).collect();
    if !others.is_empty() {
        return others;
    }
    let others: Vec<(String, String)> = reply_to.into_iter().filter(|(a, _)| !is_mine(a)).collect();
    if !others.is_empty() {
        return others;
    }
    from.into_iter().collect()
}

/// Whether a quick reply may go to `to` without the user seeing it: one
/// recipient, at the domain of the original's From. Else why not.
fn safe_recipient(to: &[(String, String)], from: &str) -> Result<(), &'static str> {
    let [(address, _)] = to else { return Err("it would go to several recipients") };
    let domain = |a: &str| a.trim().rsplit_once('@').map(|(_, d)| d.trim_end_matches('.').to_ascii_lowercase()).filter(|d| !d.is_empty());
    match (domain(address), domain(from)) {
        (Some(a), Some(f)) if a == f => Ok(()),
        _ => Err("it would go to another domain than the sender's"),
    }
}

/// The Reply-To header's mailboxes: (address, `Name <address>`).
fn header_mailboxes(raw_headers: &str) -> Vec<(String, String)> {
    let Some(parsed) = mail_parser::MessageParser::default().parse_headers(raw_headers.as_bytes()) else { return Vec::new() };
    let Some(list) = parsed.reply_to() else { return Vec::new() };
    list.iter()
        .filter_map(|a| {
            let address = a.address()?.trim().to_string();
            let m = mailbox(a.name(), &address)?;
            Some((address, m))
        })
        .collect()
}

/// `Name <address>` (quoted as needed), or the bare address; None for
/// something that is not an address.
fn mailbox(name: Option<&str>, address: &str) -> Option<String> {
    let address = address.trim();
    let parsed = address.parse::<lettre::Address>().ok()?;
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    Some(match name {
        Some(n) => lettre::message::Mailbox::new(Some(n.to_string()), parsed).to_string(),
        None => address.to_string(),
    })
}

/// "Re: " unless it starts with one (the web's `buildReplySubject`).
fn reply_subject(subject: &str) -> String {
    let lower = subject.to_lowercase();
    if lower.starts_with("re:") && subject[3..].starts_with(char::is_whitespace) { subject.to_string() } else { format!("Re: {subject}") }
}

/// The original below its "wrote" line, each line quoted with "> " (the
/// web's `buildReplyQuoteText`), cut at [`MAX_QUOTE_CHARS`].
fn quote(wrote: &str, text: &str) -> String {
    let (text, cut) = match text.char_indices().nth(MAX_QUOTE_CHARS) {
        Some((i, _)) => (&text[..i], true),
        None => (text, false),
    };
    let mut out = format!("{wrote}\n");
    for line in text.trim_end().split('\n') {
        out.push_str("> ");
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
        out.push('\n');
    }
    if cut {
        out.push_str("> […]\n");
    }
    out
}

/// When the original was sent, in the user's zone (the calendar's), as
/// `2026-12-23 14:05`; else as the message has it.
fn quote_date(date: &str, tz: Option<&str>) -> String {
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(date).or_else(|_| chrono::DateTime::parse_from_rfc2822(date)) else {
        return date.to_string();
    };
    match tz.and_then(|t| t.parse::<chrono_tz::Tz>().ok()) {
        Some(tz) => at.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string(),
        None => at.format("%Y-%m-%d %H:%M").to_string(),
    }
}

#[derive(Debug, Deserialize)]
pub struct TaskBody {
    pub id: String,
}

/// `POST /api/push/actions/task {id}` → the task: a reminder's or card's
/// Done, as `PATCH /api/tasks/{id} {completed: true}`.
pub async fn task_done(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Json(b): Json<TaskBody>,
) -> Result<Response, AppError> {
    let done: crate::tasks::ops::TaskBody = serde_json::from_value(serde_json::json!({ "completed": true })).map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(crate::tasks::ops::update(&services.db_pool_manager, &session, &b.id, done).await?).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::post;

    Routes::new()
        .route("/push/actions/mail", post(mail))
        .demo_hidden()
        .route("/push/actions/reply", post(reply))
        .demo_hidden()
        .route("/push/actions/task", post(task_done))
        .demo_hidden()
        .authed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_quote_the_original_under_its_wrote_line() {
        assert_eq!(quote("On 2026-12-01 10:00, bob@example.com wrote:", "Hi\r\nthere\n"), "On 2026-12-01 10:00, bob@example.com wrote:\n> Hi\n> there\n");
        let long = "x".repeat(MAX_QUOTE_CHARS + 5);
        assert!(quote("w", &long).ends_with("> […]\n"));
    }

    #[test]
    fn reply_subjects_get_one_re() {
        assert_eq!(reply_subject("Lunch"), "Re: Lunch");
        assert_eq!(reply_subject("RE: Lunch"), "RE: Lunch");
        assert_eq!(reply_subject("Re:Lunch"), "Re: Re:Lunch");
    }

    #[test]
    fn quick_replies_go_to_one_address_at_the_senders_domain() {
        let one = |a: &str| vec![(a.to_string(), a.to_string())];
        assert!(safe_recipient(&one("desk@Example.com"), "bob@example.com.").is_ok());
        assert!(safe_recipient(&one("desk@example.net"), "bob@example.com").is_err());
        assert!(safe_recipient(&one("desk@mail.example.com"), "bob@example.com").is_err(), "a subdomain is another domain");
        assert!(safe_recipient(&one("desk@example.com"), "not an address").is_err());
        let two = [one("a@example.com"), one("b@example.com")].concat();
        assert!(safe_recipient(&two, "a@example.com").is_err());
        assert!(safe_recipient(&[], "a@example.com").is_err());
    }

    #[test]
    fn quote_dates_are_in_the_users_zone() {
        assert_eq!(quote_date("2026-12-01T09:00:00Z", Some("Europe/Stockholm")), "2026-12-01 10:00");
        assert_eq!(quote_date("2026-12-01T09:00:00Z", None), "2026-12-01 09:00");
        assert_eq!(quote_date("Tue, 1 Dec 2026 09:00:00 +0000", Some("UTC")), "2026-12-01 09:00");
        assert_eq!(quote_date("yesterday", None), "yesterday");
    }
}
