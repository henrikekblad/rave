//! Reading one message as the reading pane shows it: the body from the
//! cache or the server (then cached and indexed), its conversation, and what
//! the reader needs around it (sender trust, remote images, unsubscribe);
//! moving messages and setting their flags. Here for every caller: the web
//! (`routes::messages`) and AI agents (`crate::mcp`).
//!
//! The mail helpers the routes, agents and other features share are here too:
//! who may read or change a folder and the IMAP login ([`access`]), the cache
//! and search index ([`cache`]), an attachment fetched ([`attachment`]),
//! meeting invitations ([`invite`]) and the API's message types ([`types`]).

use std::sync::Arc;

use crate::auth::session::SessionState;
use crate::db;
use crate::db::messages::CacheMessageBodyParams;
use crate::email_theme;
use crate::error::AppError;
use crate::link_proxy::LinkProxySecret;
use crate::app::AppServices;
use crate::search::engine::IndexableMessage;
use types::{AttachmentMeta, BulkMessageOpResponse, EmailTheme, MessageDetailResponse, ThreadMessage, parse_address_list, parse_flags};

pub(crate) mod access;
pub(crate) mod attachment;
/// Why an attachment may be dangerous (rave-files), at its old path.
pub(crate) use rave_files::attachment_risk;
pub(crate) mod link_hosts;
pub(crate) mod cache;
pub(crate) mod invite;
pub(crate) mod types;

pub(crate) use access::{build_creds, cipher_for, may_change, may_read, may_set_flags, validate_flags};
pub(crate) use attachment::fetch_attachment;
pub(crate) use cache::{PreparedBody, attachment_content_type, prepare_body_for_cache, remove_from_search_index, thread_message, upsert_and_index_headers};

/// Resolved message body, either read from cache or freshly fetched from IMAP.
struct BodyData {
    body_html: Option<String>,
    body_text: Option<String>,
    attachments: Vec<AttachmentMeta>,
    raw_headers: String,
    email_theme: Option<i32>,
    pgp_status: Option<crate::imap::types::PgpMessageStatus>,
    /// Key of the message's inline parts (`""`: none).
    inline_key: String,
}

/// Whether a message with these headers is OpenPGP/MIME (RFC 3156):
/// multipart/encrypted or multipart/signed with the PGP protocol.
fn is_pgp_mime(raw_headers: &str) -> bool {
    use mail_parser::MimeHeaders;
    let raw = format!("{}\r\n\r\n", raw_headers.trim_end());
    let Some(parsed) = mail_parser::MessageParser::default().parse(raw.as_bytes()) else {
        return false;
    };
    let Some(ct) = parsed.content_type() else { return false };
    ct.ctype().eq_ignore_ascii_case("multipart")
        && match (ct.subtype(), ct.attribute("protocol")) {
            (Some(sub), Some(protocol)) => {
                (sub.eq_ignore_ascii_case("encrypted") && protocol.eq_ignore_ascii_case("application/pgp-encrypted"))
                    || (sub.eq_ignore_ascii_case("signed") && protocol.eq_ignore_ascii_case("application/pgp-signature"))
            }
            _ => false,
        }
}

/// Whether the files listed for a message (their content types) are its
/// signature and nothing else. Nothing listed is not: the mark stays.
fn only_signatures<'a>(mut content_types: impl Iterator<Item = &'a str>) -> bool {
    let signature = |ct: &str| {
        let ct = ct.split(';').next().unwrap_or("").trim();
        let (ty, sub) = ct.split_once('/').unwrap_or((ct, ""));
        crate::imap::parse::is_signature_part(ty, sub)
    };
    let Some(first) = content_types.next() else { return false };
    signature(first) && content_types.all(signature)
}

/// Whether a message with these headers is multipart/signed (S/MIME or OpenPGP).
fn is_multipart_signed(raw_headers: &str) -> bool {
    use mail_parser::MimeHeaders;
    let raw = format!("{}\r\n\r\n", raw_headers.trim_end());
    mail_parser::MessageParser::default()
        .parse(raw.as_bytes())
        .and_then(|p| p.content_type().map(|ct| ct.ctype().eq_ignore_ascii_case("multipart") && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("signed"))))
        .unwrap_or(false)
}

/// A parsed Date header as ISO 8601 with its own offset.
fn iso_date(d: &mail_parser::DateTime) -> String {
    let sign = if d.tz_before_gmt { '-' } else { '+' };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}:{:02}",
        d.year, d.month, d.day, d.hour, d.minute, d.second, sign, d.tz_hour, d.tz_minute)
}

/// How far apart the sent and received times must be before the reading
/// pane shows both.
const RECEIVED_SHOWN_AFTER_SECS: i64 = 30 * 60;

/// The reading pane's dates (#163): when the message was sent (its Date
/// header in `raw_headers`; the list's date `listed` when it has none or
/// none that parses) and, when the list's time `listed_epoch` (the arrival,
/// `db::messages::effective_date_epoch`) is more than half an hour from it,
/// when it was received, in UTC.
fn sent_and_received(raw_headers: &str, listed: &str, listed_epoch: i64) -> (String, Option<String>) {
    let raw = format!("{}\r\n\r\n", raw_headers.trim_end());
    let sent = mail_parser::MessageParser::default()
        .parse_headers(raw.as_bytes())
        .and_then(|p| p.date().filter(|d| d.is_valid() && d.year >= 1970).map(|d| (iso_date(d), d.to_timestamp())));
    let Some((sent, sent_epoch)) = sent else {
        return (listed.to_string(), None);
    };
    let received = (listed_epoch > 0 && (listed_epoch - sent_epoch).abs() > RECEIVED_SHOWN_AFTER_SECS)
        .then(|| chrono::DateTime::from_timestamp(listed_epoch, 0))
        .flatten()
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    (sent, received)
}

/// Builds a fallback `CachedMessage` by parsing `raw_headers` directly, used
/// when the message header hasn't been synced into the messages table yet
/// (e.g. DB was cleared and sync is still running).
fn build_synthetic_message(uid: u32, folder: &str, raw_headers: &str, attachments_len: usize) -> db::messages::CachedMessage {
    let parsed = mail_parser::MessageParser::default().parse(raw_headers.as_bytes());
    let subject = parsed.as_ref().and_then(|p| p.subject().map(|s| s.to_string())).unwrap_or_default();
    let (from_address, from_name) = parsed.as_ref()
        .and_then(|p| p.from())
        .and_then(|addr| match addr {
            mail_parser::Address::List(addrs) => addrs.first().map(|a| {
                (
                    a.address.as_ref().map(|s| s.to_string()).unwrap_or_default(),
                    a.name.as_ref().map(|s| s.to_string()).unwrap_or_default(),
                )
            }),
            _ => None,
        })
        .unwrap_or_default();
    let date = parsed.as_ref().and_then(|p| p.date()).map(iso_date).unwrap_or_default();

    db::messages::CachedMessage {
        uid,
        folder: folder.to_string(),
        message_id: parsed.as_ref().and_then(|p| p.message_id().map(|s| format!("<{s}>"))),
        in_reply_to: parsed.as_ref().and_then(|p| p.in_reply_to().as_text().map(|s| format!("<{s}>"))),
        references_header: parsed.as_ref().and_then(|p| {
            let val = p.references();
            val.as_text_list()
                .map(|list| list.iter().map(|s| format!("<{s}>")).collect::<Vec<_>>().join(" "))
                .or_else(|| val.as_text().map(|s| format!("<{s}>")))
        }),
        subject,
        from_address,
        from_name,
        to_addresses: String::from("[]"),
        cc_addresses: String::from("[]"),
        // No arrival time here: a far-future Date is listed as now.
        date_epoch: crate::db::messages::effective_date_epoch(crate::db::messages::parse_date_epoch(&date), None, chrono::Utc::now().timestamp()),
        fetched_from: None,
        date,
        flags: String::new(),
        size: 0,
        has_attachments: attachments_len > 0,
        snippet: String::new(),
        reaction: None,
    }
}

/// The message `uid` in `folder` (a name; the caller checked the user may
/// read it) as `GET /api/messages/{folder}/{uid}` answers it. Fetches from
/// IMAP and caches if not already cached: never fetched yet, or dropped by
/// the body cache policy (`crate::body_cache`). Either way the message counts
/// as opened now, which keeps its body cached for a while. With
/// `link_proxy`, the links in its HTML go through the link proxy.
pub(crate) async fn read(
    session: &SessionState,
    services: &AppServices,
    link_proxy: Option<&LinkProxySecret>,
    folder: &str,
    uid: u32,
) -> Result<MessageDetailResponse, AppError> {
    let AppServices { config, imap_client, search_engine, db_pool_manager, .. } = services;
    let folder = folder.to_string();
    let creds = build_creds(session);

    // Check SQLite cache first. If it's usable, resolve fully here (sync-only,
    // no IMAP round-trip needed).
    enum CachedBodyOutcome {
        Ready(Box<BodyData>),
        NeedsFetch,
    }

    let outcome = {
        let folder = folder.clone();
        db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            let cached_body = db::messages::get_cached_body(conn, &folder, uid)?;

            // Treat a cache hit with missing attachments_json as stale (pre-V006
            // cache). Re-fetch from IMAP so attachments and inline images are
            // properly resolved. The same for a cache the deep indexer wrote
            // before it shared `prepare_body_for_cache` (raw attachment data
            // instead of metadata, cid: images unresolved).
            // An OpenPGP/MIME message is fetched each time: its status (the
            // ciphertext, the signed bytes) is not in the cache, and without it
            // an encrypted message showed as an empty one.
            // Opaque signed S/MIME cached as its blob (before `fetch_body`
            // took the content out) is fetched again too.
            let usable_cache = cached_body.filter(|c| {
                c.attachments_json
                    .as_deref()
                    .and_then(|j| serde_json::from_str::<Vec<AttachmentMeta>>(j).ok())
                    .is_some_and(|a| !c.raw_headers.as_deref().is_some_and(|h| crate::smime::cached_before_unwrap(h, &a)))
                    && !c.raw_headers.as_deref().is_some_and(is_pgp_mime)
            });

            let Some(cached) = usable_cache else {
                return Ok(CachedBodyOutcome::NeedsFetch);
            };
            if let Err(e) = crate::body_cache::touch(conn, &folder, uid, crate::body_cache::now()) {
                tracing::debug!(error = %e, "Could not note the message as opened");
            }

            let mut attachments: Vec<AttachmentMeta> = cached
                .attachments_json
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .unwrap_or_default();
            attachments.iter_mut().for_each(AttachmentMeta::fill_risk);
            let mut cached = cached;
            // Cached before V056: inline images are data: URIs in the HTML.
            // Convert once (this runs on a blocking thread, not the runtime).
            // If storing fails the message still shows, from the old HTML.
            if cached.inline_key.is_none() {
                let converted = cached.html.as_deref().and_then(|h| crate::inline_parts::convert_legacy(h, &attachments));
                let (new_html, parts) = converted.map_or((None, Vec::new()), |(h, p)| (Some(h), p));
                let key = crate::inline_parts::key_for(&parts);
                match db::inline_parts::convert_legacy_body(conn, &folder, uid, new_html.as_deref(), &key, &parts) {
                    Ok(()) => {
                        if new_html.is_some() {
                            cached.html = new_html;
                        }
                        cached.inline_key = Some(key);
                    }
                    Err(e) => tracing::warn!(error = %e, "Could not convert cached inline images"),
                }
            }
            let inline_key = cached.inline_key.clone().unwrap_or_default();
            let theme = cached.email_theme;
            let (email_theme, html, text) = if theme.is_none() && let Some(ref html) = cached.html {
                let detected = email_theme::detect_email_theme(html).map(|t| t.as_i32());
                if let Some(t) = detected {
                    let _ = db::messages::update_email_theme(conn, &folder, uid, t);
                }
                (detected, cached.html, cached.text)
            } else {
                (theme, cached.html, cached.text)
            };

            Ok(CachedBodyOutcome::Ready(Box::new(BodyData {
                body_html: html,
                body_text: text,
                attachments,
                raw_headers: cached.raw_headers.unwrap_or_default(),
                email_theme,
                pgp_status: None,
                inline_key,
            })))
        })
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
    };

    // A cached body was indexed when it was fetched (below, or by the sync's
    // deep-index phase), so only a freshly fetched one needs indexing.
    let fetched_body = matches!(outcome, CachedBodyOutcome::NeedsFetch);
    // A fetched message's attachments, for the bookings readers
    // (`crate::bookings::itinerary`) after its bookings are read.
    let mut booking_attachments: Option<Vec<crate::imap::types::ImapAttachment>> = None;
    let BodyData { body_html, body_text, attachments, raw_headers, email_theme, pgp_status, inline_key } = match outcome {
        CachedBodyOutcome::Ready(data) => *data,
        CachedBodyOutcome::NeedsFetch => {
            // Fetch from IMAP.
            let body = imap_client
                .fetch_body(&creds, &folder, uid)
                .await
                .map_err(|e| match e {
                    crate::imap::client::ImapError::MessageNotFound { .. } => AppError::NotFound(format!("Message UID {uid} not found in folder {folder}")),
                    other => AppError::ServiceUnavailable(format!("IMAP error: {other}")),
                });

            let mut body = match body {
                Ok(b) => b,
                // IMAP out of reach: the message is still there. Bodies are
                // fetched on demand now (body cache policy), so this is no
                // reason to forget it.
                Err(app_err @ AppError::ServiceUnavailable(_)) => return Err(app_err),
                Err(app_err) => {
                    // Message exists in local DB but the server no longer has
                    // it (deleted server-side) — remove the stale cache entry,
                    // search index entry, and invalidate the folder so the
                    // list refreshes.
                    let folder2 = folder.clone();
                    let _ = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
                        let _ = db::fetch_accounts::record_vanished(conn, &folder2, &[uid], crate::body_cache::now());
                        let _ = db::messages::delete_message(conn, &folder2, uid);
                        let _ = db::folders::invalidate_folder_freshness(conn, &folder2);
                        Ok::<(), String>(())
                    })
                    .await;
                    if let Ok(user_index) = search_engine.open_user_index(&session.user_hash) {
                        let folder3 = folder.clone();
                        let _ = tokio::task::spawn_blocking(move || user_index.delete_message(uid, &folder3)).await;
                    }
                    return Err(app_err);
                }
            };

            let PreparedBody { html: resolved_html, attachments: attachment_meta, attachments_json: att_json, email_theme: detected_theme, invite_uid, inline_key, inline_parts } =
                prepare_body_for_cache(&body);

            {
                let folder = folder.clone();
                let resolved_html = resolved_html.clone();
                let text_plain = body.text_plain.clone();
                let raw_headers = body.raw_headers.clone();
                let inline_key = inline_key.clone();
                // A calendar answer, update or cancellation (iTIP) the sync
                // did not apply (it does only with deep indexing): applied
                // as the message is opened, once (`itip_log`).
                let itip = invite_uid.as_ref().and_then(|_| crate::calendar::invite::calendar_text(&body));
                let excluded = crate::folder_kind::is_excluded(&session.user_hash, &folder);
                let (login, scheduling) = (session.email.clone(), crate::calendar::scheduling::settings());
                let applied = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
                    let mut applied = None;
                    if let Some(ref ical) = invite_uid {
                        let _ = crate::calendar::invite::record_invite_message(conn, &folder, uid, ical);
                        if let Some(ics) = itip.as_deref().filter(|_| !excluded) {
                            applied = crate::realtime::sync::apply_itip(conn, &folder, uid, &raw_headers, ics, &login, &scheduling.trusted_authserv_ids);
                        }
                    }
                    db::messages::cache_message_body(conn, &folder, uid, CacheMessageBodyParams { html: resolved_html.as_deref(), text: text_plain.as_deref(), attachments_json: att_json.as_deref(), raw_headers: Some(&raw_headers), email_theme: detected_theme, inline_key: Some(&inline_key), inline_parts: &inline_parts, opened_at: Some(crate::body_cache::now()) })?;
                    Ok(applied)
                })
                .await
                .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
                if let Some(a) = applied {
                    crate::realtime::sync::finish_itip(db_pool_manager, &session.user_hash, &session.email, a).await;
                }
            }

            // Kept (not copied) for the bookings readers, who take the
            // attachments they read only if the message is read for them.
            booking_attachments = Some(std::mem::take(&mut body.attachments));
            BodyData {
                body_html: resolved_html,
                body_text: body.text_plain,
                attachments: attachment_meta,
                raw_headers: body.raw_headers,
                email_theme: detected_theme,
                pgp_status: body.pgp_status,
                inline_key,
            }
        }
    };

    // Get the message header from cache (use efficient single-message lookup).
    // If the header hasn't been synced yet (e.g. DB was cleared and sync is
    // still running), fall back to parsing the raw headers we already fetched.
    let (msg, thread_messages, bookings) = {
        let folder = folder.clone();
        let raw_headers_for_fallback = raw_headers.clone();
        let attachments_len = attachments.len();
        let only_signatures = only_signatures(attachments.iter().map(|a| a.content_type.as_str()));
        let signed = is_multipart_signed(&raw_headers);
        // Bookings in the mail (`crate::bookings`), read here once when its
        // body is fetched or first opened: schema.org data in the HTML, the
        // per-sender rules over its text; its attachments after (below).
        let (booking_html, booking_text) = (body_html.clone(), body_text.clone());
        let excluded = crate::folder_kind::is_excluded(&session.user_hash, &folder);
        let (booking_headers, login, admin_ids) = (raw_headers.clone(), session.email.clone(), crate::sender_trust::parse_id_list(&config.trusted_authserv_ids));
        db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            let check = crate::bookings::SenderCheck { raw_headers: &booking_headers, login: &login, admin_ids: &admin_ids };
            let bookings = crate::bookings::scan(conn, &folder, uid, booking_html.as_deref(), booking_text.as_deref(), excluded, &check).unwrap_or_else(|e| {
                tracing::debug!(error = %e, "Reading the bookings in a message failed");
                crate::bookings::Scanned::default()
            });
            let msg = db::messages::get_single_message(conn, &folder, uid)?;
            let mut msg = match msg {
                Some(m) => m,
                None => build_synthetic_message(uid, &folder, &raw_headers_for_fallback, attachments_len),
            };
            // A signed message synced while its signature part still counted
            // as an attachment: nothing but the signature, so the mark goes.
            if signed && msg.has_attachments && only_signatures && db::messages::clear_has_attachments(conn, &folder, uid)? {
                msg.has_attachments = false;
            }
            let thread_messages = if let Some(ref message_id) = msg.message_id {
                db::messages::get_full_thread(conn, message_id, msg.references_header.as_deref()).unwrap_or_default()
            } else {
                vec![]
            };
            Ok((msg, thread_messages, bookings))
        })
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
    };

    // Read now: its attachments too (Wallet passes, barcodes in PDFs and
    // pictures), in the background, the OCR worker doing the decoding. A
    // cached body's attachments are fetched for it; when they held a
    // booking, the open reading pane is told and shows it
    // (`MailEvent::BookingsFound`).
    let shapes: Vec<(String, Option<String>, usize, bool)> =
        attachments.iter().map(|a| (a.content_type.clone(), a.filename.clone(), a.size, a.inline || (a.content_id.is_some() && a.content_type.to_ascii_lowercase().starts_with("image/")))).collect();
    if crate::bookings::wants_attachments(&bookings, &shapes) {
        let (pools, events, imap, creds, user, folder, scanned) = (db_pool_manager.clone(), services.event_bus.clone(), imap_client.clone(), creds.clone(), session.user_hash.clone(), folder.clone(), bookings.clone());
        let fetched = booking_attachments.take();
        tokio::spawn(async move {
            let atts = match fetched {
                Some(a) => crate::bookings::itinerary::into_inputs(a),
                None => {
                    let want = |ct: &str, name: Option<&str>, size: u64| crate::bookings::itinerary::input_of(ct, name, usize::try_from(size).unwrap_or(usize::MAX), false).is_some();
                    match imap.fetch_attachments(&creds, &folder, uid, &want).await {
                        Ok(a) => crate::bookings::itinerary::inputs(&a),
                        Err(e) => {
                            tracing::debug!(error = %e, "Bookings: the attachments could not be fetched");
                            return;
                        }
                    }
                }
            };
            if let Err(e) = crate::bookings::read_attachments(&pools, &events, &user, &folder, uid, &atts, &scanned).await {
                tracing::debug!(error = %e, "Bookings: reading the attachments failed");
            }
        });
    }

    // Re-index message with full body text for search, off the async
    // runtime: an index commit is blocking disk work, and the response
    // doesn't depend on it. Skip indexing for Spam/Junk/Trash folders.
    // Once the index has the body, the deep indexer can pass the message
    // (`indexed`), and the body cache may drop it later. Junk and trash are
    // not indexed: nothing to wait for there.
    if fetched_body {
        let excluded = crate::folder_kind::is_excluded(&session.user_hash, &folder);
        let text = crate::snippet::body_text(body_text.as_deref(), body_html.as_deref());
        let indexable = (!excluded).then(|| IndexableMessage {
            uid: msg.uid,
            folder: msg.folder.clone(),
            subject: msg.subject.clone(),
            from_address: msg.from_address.clone(),
            from_name: msg.from_name.clone(),
            to_addresses: msg.to_addresses.clone(),
            body_text: text,
            date_epoch: msg.date_epoch,
            has_attachments: msg.has_attachments,
            attachments: None,
        });
        let search_engine = Arc::clone(search_engine);
        let db_pool_manager = Arc::clone(db_pool_manager);
        let user_hash = session.user_hash.clone();
        let done = vec![(folder.clone(), uid)];
        tokio::spawn(async move {
            if let Some(indexable) = indexable {
                let uh = user_hash.clone();
                let indexed = tokio::task::spawn_blocking(move || {
                    search_engine.open_user_index(&uh).and_then(|ix| ix.index_message(&indexable))
                })
                .await;
                if !matches!(indexed, Ok(Ok(()))) {
                    return;
                }
            }
            let _ = db::pool::with_user_db(&db_pool_manager, &user_hash, move |conn| db::messages::mark_indexed(conn, &done)).await;
        });
    }

    let resp_cipher = cipher_for(session);
    let thread: Vec<ThreadMessage> = thread_messages
        .into_iter()
        .filter(|m| may_read(session, &m.folder).is_ok())
        .map(|m| thread_message(&resp_cipher, m))
        .collect();

    // If link proxy is enabled, rewrite all http(s) hrefs in the HTML body.
    // We do this at response time (not cache time) so toggling the feature
    // doesn't leave stale proxy or non-proxy links in the cache.
    // Skip rewriting for PGP-encrypted messages: there is no HTML to rewrite,
    // and the decrypted content must never pass through the proxy.
    use crate::imap::types::PgpStatusKind;
    let is_encrypted = pgp_status
        .as_ref()
        .is_some_and(|s| s.kind == PgpStatusKind::Encrypted);
    // Remote images go through the privacy image proxy (and tracking pixels are
    // dropped) when it is enabled; also done at response time, like links.
    // An invitation is answered with Rav's card above the message; Google's
    // own reply buttons in the mail only lead to Google, so leave them out.
    let is_invitation = attachments.iter().any(|a| {
        a.content_type.to_ascii_lowercase().starts_with("text/calendar")
            || a.filename.as_deref().is_some_and(|f| f.to_ascii_lowercase().ends_with(".ics"))
    });
    let body_html = if is_invitation { body_html.map(|h| crate::calendar::invite::strip_google_rsvp(&h)) } else { body_html };

    // The link hosts the reading pane shows with care (international,
    // look-alike), from the links as the mail has them.
    // Off the async threads: a large body takes a while to tokenize.
    let link_hosts = {
        let (html, text) = (body_html.clone(), body_text.clone());
        tokio::task::spawn_blocking(move || link_hosts::scan(html.as_deref(), text.as_deref()))
            .await
            .ok()
            .filter(|h| !h.is_empty())
    };

    // cid: images point at the inline image route (named after the attachment).
    let body_html = body_html.map(|h| {
        let base = config.base_path.as_deref().unwrap_or("");
        crate::inline_parts::link_html(&h, &attachments, &inline_key, base, session.account_id.as_ref())
    });

    let (body_html, blocked_trackers) = match (body_html, crate::image_proxy::global()) {
        (Some(html), Some(proxy)) if !is_encrypted => {
            let base = config.base_path.as_deref().unwrap_or("");
            let rewritten = proxy.rewrite_html(&html, &session.user_hash, base);
            if !rewritten.trackers.is_empty() {
                tracing::debug!(uid = msg.uid, trackers = rewritten.trackers.len(), "Removed tracking pixels");
            }
            (Some(rewritten.html), Some(rewritten.trackers).filter(|t| !t.is_empty()))
        }
        (html, _) => (html, None),
    };

    let body_html = match (body_html, link_proxy) {
        (Some(html), Some(secret)) if !is_encrypted => {
            let base = config.base_path.as_deref().unwrap_or("");
            // The whole body: cutting it at a size dropped the end of long mail.
            Some(crate::link_proxy::rewrite_html_links(&html, &secret.0, &session.user_hash, base))
        }
        (html, _) => html,
    };

    // The user's remote image setting for this sender. A failure blocks them
    // (the safe side); "Show images" still loads them.
    let remote_images = if crate::folder_kind::is_excluded(&session.user_hash, &msg.folder) {
        // Junk and deleted mail never loads images by itself, whatever the
        // setting: "Show images" still does.
        crate::remote_images::RemoteImages::Ask
    } else {
        let from = msg.from_address.clone();
        let proxy_on = crate::image_proxy::global().is_some();
        db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| crate::remote_images::decide(conn, &from, proxy_on))
            .await
            .unwrap_or(crate::remote_images::RemoteImages::Ask)
    };

    // Sender trust (DKIM/SPF/DMARC from a trusted server, look-alike
    // warnings). Worked out each time from the cached headers; a failure
    // leaves the mark out rather than failing the message.
    let sender_trust = {
        let admin_ids = crate::sender_trust::parse_id_list(&config.trusted_authserv_ids);
        let login = session.email.clone();
        let raw = raw_headers.clone();
        let (name, address, message_id, fetched_from, folder) =
            (msg.from_name.clone(), msg.from_address.clone(), msg.message_id.clone(), msg.fetched_from.clone(), msg.folder.clone());
        db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
            let facts = crate::sender_trust::MessageFacts {
                folder: &folder,
                raw_headers: &raw,
                from_name: &name,
                from_address: &address,
                message_id: message_id.as_deref(),
                fetched_from: fetched_from.as_deref(),
            };
            crate::sender_trust::for_message(conn, &admin_ids, &login, &facts)
        })
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(error = %e, "Could not work out the sender trust");
            None
        })
    };

    // S/MIME: the signature checked each time it is opened (`crate::smime`).
    let keep = crate::smime::Keep { db: db_pool_manager, user_hash: &session.user_hash };
    let smime_status = crate::smime::status(imap_client, &creds, &folder, uid, &raw_headers, &msg.from_address, keep).await;
    let mut sender_trust = sender_trust;
    if let Some(trust) = sender_trust.as_mut() {
        crate::sender_trust::with_smime(trust, smime_status.as_ref(), &msg.from_address);
    }

    // Not offered for junk or deleted mail: unsubscribing confirms the address.
    let unsubscribe = if crate::folder_kind::is_excluded(&session.user_hash, &msg.folder) {
        None
    } else {
        crate::unsubscribe::parse(&raw_headers)
    };

    let (date, received) = sent_and_received(&raw_headers, &msg.date, msg.date_epoch);
    Ok(MessageDetailResponse {
        uid: msg.uid,
        folder_id: resp_cipher.encrypt(&msg.folder),
        folder_name: msg.folder.clone(),
        subject: msg.subject,
        from_address: msg.from_address,
        from_name: msg.from_name,
        to_addresses: parse_address_list(&msg.to_addresses),
        cc_addresses: parse_address_list(&msg.cc_addresses),
        date,
        received,
        flags: parse_flags(&msg.flags),
        has_attachments: msg.has_attachments,
        html: body_html,
        text: body_text,
        raw_headers,
        unsubscribe,
        attachments,
        thread,
        email_theme: email_theme.map(|t| match t {
            0 => EmailTheme::Light,
            1 => EmailTheme::Dark,
            2 => EmailTheme::Transparent,
            3 => EmailTheme::Adaptive,
            _ => EmailTheme::Light,
        }),
        pgp_status,
        remote_images: Some(remote_images),
        fetched_from: msg.fetched_from,
        sender_trust,
        smime_status,
        bookings: u32::try_from(bookings.found).ok().filter(|&n| n > 0),
        link_hosts,
        blocked_trackers,
    })
}


/// Add `flags` to messages in `folder` (UIDs), or remove them, in one IMAP
/// command and one database transaction, as `PATCH
/// /api/messages/{folder}/flags/bulk` does for the web and `set_flags` for
/// AI agents. In a shared mailbox `\Seen` alone needs only reading it.
/// `failed_uids`: those not in the cache.
pub(crate) async fn set_flags(
    session: &SessionState,
    services: &AppServices,
    folder: &str,
    uids: Vec<u32>,
    flags: Vec<String>,
    add: bool,
) -> Result<BulkMessageOpResponse, AppError> {
    let AppServices { imap_client, db_pool_manager, .. } = services;
    validate_flags(&flags)?;
    may_set_flags(session, folder, &flags)?;

    if uids.is_empty() {
        return Ok(BulkMessageOpResponse { failed_uids: vec![], filter_suggestion: None, moved: None });
    }

    let creds = build_creds(session);
    let flag_refs: Vec<&str> = flags.iter().map(|s| s.as_str()).collect();

    // IMAP UID commands silently skip UIDs that don't exist in the mailbox,
    // so it's safe to send the full (possibly-bogus) UID set in one command.
    if add {
        imap_client
            .add_flags_bulk(&creds, folder, &uids, &flag_refs)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    } else {
        imap_client
            .remove_flags_bulk(&creds, folder, &uids, &flag_refs)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    }

    let folder = folder.to_string();
    let failed_uids = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
        let tx = crate::db::write_tx(conn).map_err(|e| format!("Transaction error: {e}"))?;

        let found = db::messages::filter_existing_uids(&tx, &folder, &uids)?;
        let mut failed_uids: Vec<u32> = uids.iter().copied().filter(|u| !found.contains(u)).collect();
        failed_uids.sort_unstable();

        for uid in uids.iter().filter(|u| found.contains(u)) {
            let current_flags_csv: String = tx
                .query_row(
                    "SELECT flags FROM messages WHERE folder = ?1 AND uid = ?2",
                    rusqlite::params![&folder, uid],
                    |row| row.get(0),
                )
                .unwrap_or_default();

            let mut current_flags: Vec<String> = if current_flags_csv.is_empty() {
                vec![]
            } else {
                current_flags_csv.split(',').map(|s| s.to_string()).collect()
            };

            if add {
                for flag in &flags {
                    if !current_flags.contains(flag) {
                        current_flags.push(flag.clone());
                    }
                }
            } else {
                current_flags.retain(|f| !flags.contains(f));
            }

            let new_flags_csv = current_flags.join(",");
            db::messages::update_message_flags(&tx, &folder, *uid, &new_flags_csv)?;
        }

        db::folders::refresh_unread_count(&tx, &folder)?;

        tx.commit()
            .map_err(|e| format!("Transaction commit error: {e}"))?;
        Ok(failed_uids)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(BulkMessageOpResponse { failed_uids, filter_suggestion: None, moved: None })
}

/// Move messages (UIDs in `from_folder`) to `to_folder` in one IMAP command
/// and one database transaction, as `POST /api/messages/move/bulk` does for
/// the web and `move`/`archive` for AI agents. Both folders must be ones the
/// user may change; the user's own moves count towards filter suggestions
/// (#89). `failed_uids`: those not in the cache or that the
/// server says it did not move.
pub(crate) async fn move_messages(
    session: &SessionState,
    services: &AppServices,
    from_folder: &str,
    to_folder: &str,
    uids: Vec<u32>,
) -> Result<BulkMessageOpResponse, AppError> {
    may_change(session, from_folder)?;
    may_change(session, to_folder)?;
    let AppServices { config, imap_client, db_pool_manager, search_engine, .. } = services;
    let (from_folder, to_folder) = (from_folder.to_string(), to_folder.to_string());

    if uids.is_empty() {
        return Ok(BulkMessageOpResponse { failed_uids: vec![], filter_suggestion: None, moved: None });
    }

    let creds = build_creds(session);

    // Filed by hand: counted for filter suggestions (#89), read before the
    // move drops the rows.
    let senders = if from_folder == to_folder {
        Vec::new()
    } else {
        let messages = uids.iter().map(|uid| (*uid, from_folder.clone())).collect();
        crate::filter_suggest::senders_of(session, db_pool_manager, messages, None).await
    };
    let filed_into = to_folder.clone();

    // Move on IMAP server. IMAP UID commands silently skip UIDs that don't
    // exist in the mailbox, so it's safe to send the full (possibly-bogus)
    // UID set in one command.
    let pairs = imap_client
        .move_message_bulk(&creds, &from_folder, &uids, &to_folder)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
    // What the server moved, when it says (UIDPLUS COPYUID): a UID the cache
    // still had but the server did not is gone already; its stale row is
    // dropped below and it is reported as not found, not as moved.
    let moved: Option<std::collections::HashSet<u32>> =
        (!pairs.is_empty()).then(|| pairs.iter().map(|(uid, _)| *uid).collect());
    let new_uids = pairs.clone();

    remove_from_search_index(search_engine, &session.user_hash, &from_folder, uids.clone()).await;

    let user = session.user_hash.clone();
    let stats = db_pool_manager.stats().clone();
    let failed_uids = db::pool::with_user_db(db_pool_manager, &session.user_hash, move |conn| {
        // Moved into the inbox by hand: a muted conversation leaves it there.
        crate::mute::note_move(conn, &user, &from_folder, &uids, &to_folder);
        let tx = crate::db::write_tx(conn).map_err(|e| format!("Transaction error: {e}"))?;

        let found = db::messages::filter_existing_uids(&tx, &from_folder, &uids)?;
        let was_moved = |u: &u32| moved.as_ref().is_none_or(|m| m.contains(u));
        let mut failed_uids: Vec<u32> = uids.iter().copied().filter(|u| !found.contains(u) || !was_moved(u)).collect();
        let moved_count = found.iter().filter(|u| was_moved(u)).count() as u64;
        stats.removed(&tx, &user, &from_folder, Some(&to_folder), moved_count);
        failed_uids.sort_unstable();
        failed_uids.dedup();

        // Moved out of the Snoozed folder by hand: no longer snoozed.
        db::snooze::cancel_for_uids(&tx, &from_folder, &uids)?;

        let mut unread_moved = 0i32;
        for uid in uids.iter().filter(|u| found.contains(u)) {
            let was_unread = db::messages::get_single_message(&tx, &from_folder, *uid)?
                .map(|m| !m.flags.contains("\\Seen"))
                .unwrap_or(false);
            if was_unread && was_moved(uid) {
                unread_moved += 1;
            }

            // Delete from source folder cache. We don't keep the row in the
            // destination because the UID changes after an IMAP MOVE, and a
            // stale UID would cause 404s when trying to fetch the message body.
            db::messages::delete_message(&tx, &from_folder, *uid)?;
        }

        // Refresh source folder unread count (now accurate since the rows are gone).
        db::folders::refresh_unread_count(&tx, &from_folder)?;

        // Bump destination folder unread count by however many moved messages were unread.
        if unread_moved > 0 {
            db::folders::adjust_unread_count(&tx, &to_folder, unread_moved)?;
        }

        // Invalidate destination folder cache so the next list request forces
        // an IMAP resync and picks up the moved messages with their new UIDs.
        db::folders::invalidate_folder_freshness(&tx, &to_folder)?;

        tx.commit()
            .map_err(|e| format!("Transaction commit error: {e}"))?;
        Ok(failed_uids)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;

    let filter_suggestion = crate::filter_suggest::after_user_action(
        session,
        config,
        db_pool_manager,
        senders,
        crate::filter_suggest::Kind::Folder,
        filed_into,
    )
    .await;
    // Where each message went (for Undo): those the server moved and the cache had.
    let moved = (!new_uids.is_empty()).then(|| {
        new_uids
            .into_iter()
            .filter(|(uid, _)| failed_uids.binary_search(uid).is_err())
            .map(|(uid, new_uid)| types::MovedUid { uid, new_uid })
            .collect()
    });
    Ok(BulkMessageOpResponse { failed_uids, filter_suggestion, moved })
}

#[cfg(test)]
mod pgp_mime_cache_tests {
    use super::is_pgp_mime;

    #[test]
    fn openpgp_mime_is_known_by_its_headers() {
        assert!(is_pgp_mime(
            "From: anna@provider.example\r\nContent-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\";\r\n boundary=\"b\""
        ));
        assert!(is_pgp_mime(
            "Subject: Hi\r\nContent-Type: multipart/signed; micalg=pgp-sha512; protocol=\"application/pgp-signature\"; boundary=\"b\"\r\n"
        ));
    }

    #[test]
    fn other_messages_are_not() {
        assert!(!is_pgp_mime("Subject: Hi\r\nContent-Type: multipart/mixed; boundary=\"b\""));
        assert!(!is_pgp_mime("Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=\"b\""));
        assert!(!is_pgp_mime("Subject: Hi"));
        assert!(!is_pgp_mime(""));
    }
}

#[cfg(test)]
mod only_signatures_tests {
    use super::only_signatures;

    #[test]
    fn only_a_signature_listed_is_only_signatures() {
        assert!(only_signatures(["application/pkcs7-signature; name=smime.p7s"].into_iter()));
        assert!(only_signatures(["application/pgp-signature"].into_iter()));
        assert!(!only_signatures(["application/pkcs7-signature", "application/pdf"].into_iter()));
        assert!(!only_signatures(std::iter::empty()), "nothing listed keeps the mark");
    }
}

#[cfg(test)]
mod reading_pane_date_tests {
    use super::sent_and_received;

    const HEADERS: &str = "From: carol@example.com\r\nDate: Tue, 8 Dec 2026 15:02:00 +0100\r\nSubject: Hi\r\n";

    /// Held up on the way (#163): the reading pane shows when it was sent
    /// and, apart from that, when it arrived (the time the list shows).
    #[test]
    fn a_delayed_message_shows_sent_and_received() {
        let arrived = chrono::DateTime::parse_from_rfc3339("2026-12-09T01:31:00Z").unwrap().timestamp();
        let (sent, received) = sent_and_received(HEADERS, "Wed, 9 Dec 2026 01:31:00 +0000", arrived);
        assert_eq!(sent, "2026-12-08T15:02:00+01:00");
        assert_eq!(received.as_deref(), Some("2026-12-09T01:31:00Z"));
    }

    #[test]
    fn a_prompt_message_shows_only_when_it_was_sent() {
        let sent_at = chrono::DateTime::parse_from_rfc3339("2026-12-08T14:02:00Z").unwrap().timestamp();
        let (sent, received) = sent_and_received(HEADERS, "Tue, 8 Dec 2026 14:12:00 +0000", sent_at + 10 * 60);
        assert_eq!(sent, "2026-12-08T15:02:00+01:00");
        assert_eq!(received, None, "ten minutes apart");
        // Within half an hour either way (a sender's clock ahead).
        assert_eq!(sent_and_received(HEADERS, "", sent_at - 30 * 60).1, None);
        assert!(sent_and_received(HEADERS, "", sent_at - 30 * 60 - 1).1.is_some());
    }

    /// No Date header, or none that parses: the list's date, nothing more.
    #[test]
    fn without_a_date_header_the_list_date() {
        let listed = "Wed, 9 Dec 2026 01:31:00 +0000";
        assert_eq!(sent_and_received("From: carol@example.com\r\n", listed, 1), (listed.to_string(), None));
        assert_eq!(sent_and_received("Date: whenever\r\n", listed, 1), (listed.to_string(), None));
        assert_eq!(sent_and_received("", listed, 1), (listed.to_string(), None));
    }
}
