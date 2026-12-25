//! Mail in the local cache and the search index: fetched headers stored and
//! indexed, moved or deleted messages taken out of the index, a fetched body
//! in the form it is cached in, and a cached message as a conversation's
//! member. For the web's routes, the sync and the features that change mail.

use std::sync::Arc;

use super::types::{AttachmentMeta, ThreadMessage};
use crate::db;
use crate::db::messages::UpsertMessageParams;
use crate::email_theme;
use crate::search::engine::{IndexableMessage, SearchEngine};

/// Upsert fetched headers into the database and index them for search.
pub(crate) fn upsert_and_index_headers(
    conn: &rusqlite::Connection,
    folder: &str,
    headers: &[crate::imap::types::ImapMessageHeader],
    search_engine: &Arc<SearchEngine>,
    user_hash: &str,
) -> Result<(), String> {
    // One transaction (one commit) for the whole batch; an error rolls it back.
    let direction = db::folders::mail_direction(conn, folder);
    let tx = crate::db::write_tx(conn).map_err(|e| format!("Database error: {e}"))?;
    // Which connected account each message belongs to (`fetch::source`).
    let sources = crate::fetch::source::SourceMatcher::load(conn, folder).unwrap_or_default();
    // What the split inbox's categories need (`inbox_tabs`).
    let senders = crate::inbox_tabs::sender_facts(conn).unwrap_or_default();
    for header in headers {
        let from_address = header.from.first().map(|a| a.address.as_str()).unwrap_or("");
        let from_name = header.from.first().and_then(|a| a.name.as_deref()).unwrap_or("");
        let to_json = serde_json::to_string(&header.to).unwrap_or_else(|_| "[]".to_string());
        let cc_json = serde_json::to_string(&header.cc).unwrap_or_else(|_| "[]".to_string());
        let subject = header.subject.as_deref().unwrap_or("");
        let date = header.date.as_deref().unwrap_or("");
        let flags_csv = header.flags.join(",");

        db::messages::upsert_message(conn, folder, header.uid, UpsertMessageParams { message_id: header.message_id.as_deref(), in_reply_to: header.in_reply_to.as_deref(), references_header: header.references.as_deref(), subject, from_address, from_name, to_json: &to_json, cc_json: &cc_json, date, date_epoch: header.date_epoch, flags_csv: &flags_csv, size: header.size, has_attachments: header.has_attachments, snippet: "", reaction: header.reaction.as_deref() })
        .map_err(|e| format!("Database error: {e}"))?;
        let source = crate::fetch::source::SourceFacts::from_header(header).map(|f| sources.classify(&f));
        db::messages::set_fetched_from(conn, folder, header.uid, source.as_deref())?;
        // Best effort: a row left unclassified is Primary, and the backfill reads it again.
        let _ = crate::inbox_tabs::store_for_header(conn, &senders, folder, header, source.as_deref());

        // Populate denormalized known_addresses table.
        db::contacts::populate_known_addresses(conn, from_address, from_name, &to_json, &cc_json, header.date_epoch, direction)
            .map_err(|e| format!("Known addresses error: {e}"))?;
    }
    tx.commit().map_err(|e| format!("Database error: {e}"))?;

    // Index for search (skip Spam/Junk/Trash).
    if !headers.is_empty()
        && !crate::folder_kind::is_excluded(user_hash, folder)
        && let Ok(user_index) = search_engine.open_user_index(user_hash)
    {
        let indexable: Vec<IndexableMessage> = headers
            .iter()
            .map(|h| {
                let from_address = h.from.first().map(|a| a.address.as_str()).unwrap_or("");
                let from_name = h.from.first().and_then(|a| a.name.as_deref()).unwrap_or("");
                let subject = h.subject.as_deref().unwrap_or("");
                let to_json = serde_json::to_string(&h.to).unwrap_or_else(|_| "[]".to_string());
                IndexableMessage {
                    uid: h.uid,
                    folder: folder.to_string(),
                    subject: subject.to_string(),
                    from_address: from_address.to_string(),
                    from_name: from_name.to_string(),
                    to_addresses: to_json,
                    body_text: String::new(),
                    date_epoch: h.date_epoch,
                    has_attachments: h.has_attachments,
                    attachments: None,
                }
            })
            .collect();
        let _ = user_index.index_messages_batch(&indexable);
    }

    Ok(())
}

/// A cached message as a member of a conversation.
pub(crate) fn thread_message(cipher: &crate::folder_cipher::FolderCipher, m: db::messages::CachedMessage) -> ThreadMessage {
    ThreadMessage {
        uid: m.uid,
        folder_id: cipher.encrypt(&m.folder),
        folder_name: m.folder,
        message_id: m.message_id,
        in_reply_to: m.in_reply_to,
        subject: m.subject,
        from_address: m.from_address,
        from_name: m.from_name,
        to_addresses: m.to_addresses,
        cc_addresses: m.cc_addresses,
        date: m.date,
        flags: m.flags,
        size: m.size,
        has_attachments: m.has_attachments,
        snippet: m.snippet,
    }
}


/// Remove messages that were moved or deleted from the search index.
///
/// Their cache rows are gone, so search already drops these hits, but nothing
/// else would ever remove them: they would stay in the index for good and
/// take up places in the ranked results that real matches should get. The
/// destination copy of a moved message is indexed when that folder syncs.
///
/// Best-effort: the IMAP change already succeeded, so a failure here is only
/// logged.
pub(crate) async fn remove_from_search_index(
    search_engine: &Arc<SearchEngine>,
    user_hash: &str,
    folder: &str,
    uids: Vec<u32>,
) {
    if uids.is_empty() || crate::folder_kind::is_excluded(user_hash, folder) {
        return;
    }
    let search_engine = Arc::clone(search_engine);
    let user_hash = user_hash.to_string();
    let folder = folder.to_string();
    let result = tokio::task::spawn_blocking(move || {
        search_engine.open_user_index(&user_hash)?.delete_messages(&folder, &uids)
    })
    .await;
    if !matches!(result, Ok(Ok(()))) {
        tracing::warn!(?result, "Failed to remove messages from search index");
    }
}


/// A fetched body in the form it is cached in: the HTML with its cid:
/// references, the inline parts they point at (stored apart, see
/// `crate::inline_parts`), attachment metadata (not data), and the detected
/// email theme.
pub(crate) struct PreparedBody {
    pub(crate) html: Option<String>,
    pub(crate) attachments: Vec<AttachmentMeta>,
    pub(crate) attachments_json: Option<String>,
    pub(crate) email_theme: Option<i32>,
    /// UID of the meeting invitation the message carries, if any.
    pub(crate) invite_uid: Option<String>,
    /// Key of `inline_parts` (`""` when there are none).
    pub(crate) inline_key: String,
    pub(crate) inline_parts: Vec<db::inline_parts::InlinePart>,
}

/// Prepare a fetched body for the cache and the client. Used both when a message
/// is opened and by the sync's deep indexer, so both cache the same thing.
pub(crate) fn prepare_body_for_cache(body: &crate::imap::client::ImapMessageBody) -> PreparedBody {
    let cids = body.text_html.as_deref().map(crate::inline_parts::referenced_cids).unwrap_or_default();
    let attachments: Vec<AttachmentMeta> = body
        .attachments
        .iter()
        .enumerate()
        .map(|(i, a)| AttachmentMeta {
            id: i.to_string(),
            filename: a.filename.clone(),
            content_type: attachment_content_type(&a.content_type, a.filename.as_deref(), &a.data),
            size: a.size,
            content_id: a.content_id.clone(),
            inline: a.content_id.as_deref().is_some_and(|cid| cids.contains(cid)),
            risk: Some(super::attachment_risk::assess(a.filename.as_deref(), &a.content_type, Some(&a.data))),
        })
        .collect();

    // The parts the HTML shows inline. The HTML keeps its cid: references; the
    // message response points them at the inline image route.
    let inline_parts: Vec<db::inline_parts::InlinePart> = body
        .attachments
        .iter()
        .zip(&attachments)
        .filter(|(_, meta)| meta.inline)
        .map(|(a, meta)| db::inline_parts::InlinePart {
            part: meta.id.parse().unwrap_or_default(),
            content_id: a.content_id.clone().unwrap_or_default(),
            content_type: a.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase(),
            filename: a.filename.clone(),
            data: a.data.clone(),
        })
        .collect();
    let inline_key = crate::inline_parts::key_for(&inline_parts);

    let html = body.text_html.clone();
    let attachments_json = serde_json::to_string(&attachments).ok();
    let email_theme = html
        .as_ref()
        .and_then(|h| email_theme::detect_email_theme(h))
        .map(|t| t.as_i32());

    let invite_uid = crate::calendar::invite::invite_uid(body);
    PreparedBody { html, attachments, attachments_json, email_theme, invite_uid, inline_key, inline_parts }
}

/// The media type to present an attachment as.
///
/// Some mail programs send PDFs as `application/octet-stream`, or spell the
/// type in another case; those are reported as `application/pdf` so they can
/// be previewed. The filename alone is not trusted: the data must start with
/// the PDF signature.
pub(crate) fn attachment_content_type(content_type: &str, filename: Option<&str>, data: &[u8]) -> String {
    let is_pdf = content_type.eq_ignore_ascii_case("application/pdf")
        || (content_type.eq_ignore_ascii_case("application/octet-stream")
            && filename.is_some_and(|name| name.to_ascii_lowercase().ends_with(".pdf"))
            && data.starts_with(b"%PDF-"));
    if is_pdf { "application/pdf".to_string() } else { content_type.to_string() }
}

#[cfg(test)]
mod attachment_content_type_tests {
    #[test]
    fn prepared_body_keeps_cid_references_and_only_metadata() {
        use crate::imap::types::{ImapAttachment, ImapMessageBody};
        let body = ImapMessageBody {
            uid: 1,
            text_plain: None,
            text_html: Some(r#"<p>See:</p><img src="cid:ii_abc">"#.to_string()),
            attachments: vec![ImapAttachment {
                filename: Some("shot.png".to_string()),
                content_type: "image/png".to_string(),
                size: 3,
                data: vec![1, 2, 3],
                content_id: Some("ii_abc".to_string()),
            }],
            raw_headers: String::new(),
            pgp_status: None,
        };
        let p = super::prepare_body_for_cache(&body);
        // The HTML is cached as it came; the bytes go to inline_parts.
        assert_eq!(p.html.as_deref(), Some(r#"<p>See:</p><img src="cid:ii_abc">"#));
        assert_eq!(p.inline_parts.len(), 1);
        assert_eq!(p.inline_parts[0].data, vec![1, 2, 3]);
        assert_eq!(p.inline_parts[0].filename.as_deref(), Some("shot.png"));
        assert_eq!(p.inline_key, crate::inline_parts::key_for(&p.inline_parts));
        let json = p.attachments_json.unwrap();
        assert!(!json.contains("\"data\""), "attachment bytes must not be cached: {json}");
        let back: Vec<super::AttachmentMeta> = serde_json::from_str(&json).unwrap();
        assert_eq!(back[0].id, "0");
        assert_eq!(back[0].content_id.as_deref(), Some("ii_abc"));
        assert!(back[0].inline);
    }

    use super::attachment_content_type;

    #[test]
    fn normalizes_pdf_types() {
        assert_eq!(attachment_content_type("Application/PDF", None, b""), "application/pdf");
        assert_eq!(attachment_content_type("application/octet-stream", Some("Invoice.PDF"), b"%PDF-1.7"), "application/pdf");
    }

    #[test]
    fn does_not_trust_the_filename_alone() {
        assert_eq!(attachment_content_type("application/octet-stream", Some("invoice.pdf"), b"MZ\x90\0"), "application/octet-stream");
        assert_eq!(attachment_content_type("application/octet-stream", Some("notes.txt"), b"%PDF-1.7"), "application/octet-stream");
        assert_eq!(attachment_content_type("application/octet-stream", None, b"%PDF-1.7"), "application/octet-stream");
    }

    #[test]
    fn leaves_other_types_alone() {
        assert_eq!(attachment_content_type("image/png", Some("a.pdf"), b"%PDF-"), "image/png");
    }
}
