//! Reading a file's QR codes for its payment details: the file's bytes go
//! to the OCR worker process (`ocr-worker --kind qr`, `crate::ocr::render`,
//! its limits and its per-user slot), never decoded in the server process.
//! Pictures (JPEG, PNG, TIFF, WebP) and PDFs (their first pages, rendered,
//! so a QR code drawn as vector paths is read too).

use std::sync::Arc;

use crate::config::AppConfig;
use crate::db::pool::DbPoolManager;

/// What a file is to the QR reader: `Some(true)` a PDF, `Some(false)` a
/// picture it reads, `None` neither.
pub fn qr_input(content_type: &str) -> Option<bool> {
    match content_type {
        "application/pdf" => Some(true),
        "image/jpeg" | "image/jpg" | "image/pjpeg" | "image/png" | "image/tiff" | "image/tif" | "image/webp" => Some(false),
        _ => None,
    }
}

/// The texts of the QR codes in file `id` (its current version), none when
/// it is not a PDF or picture, too large, or cannot be read.
pub async fn qr_codes(config: &AppConfig, pools: &Arc<DbPoolManager>, user: &str, id: i64) -> Vec<String> {
    let found: Result<_, String> = crate::db::pool::with_user_db(pools, user, move |c| {
        let f = crate::files::db::get_live(c, id).map_err(|e| format!("{e:?}"))?;
        let Some(vid) = f.current_version_id.filter(|_| !f.is_folder()) else { return Ok(None) };
        let v = crate::files::db::version(c, id, vid).map_err(|e| format!("{e:?}"))?;
        Ok(Some((crate::search::mime::effective_type(&f.mime, Some(&f.name)), v.sha256, v.size)))
    })
    .await;
    let Ok(Some((ct, sha, size))) = found else { return Vec::new() };
    let Some(pdf) = qr_input(&ct) else { return Vec::new() };
    if size <= 0 || size as u64 > crate::ocr::render::MAX_BYTES {
        return Vec::new();
    }
    let Some(store) = crate::files::store::Store::of(config, user) else { return Vec::new() };
    let data = match tokio::fs::read(store.blob_path(&sha)).await {
        Ok(d) => d,
        Err(e) => {
            tracing::debug!(error = %e, "Files: an invoice's content could not be read for its QR codes");
            return Vec::new();
        }
    };
    let slot = match crate::ocr::render::slot(user).await {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    match crate::ocr::render::qr_codes_in(&slot, &data, pdf).await {
        Ok(codes) => codes,
        Err(e) => {
            tracing::debug!(error = %e, "Files: the QR codes of an invoice could not be read");
            Vec::new()
        }
    }
}

/// File `id`'s payment QR codes: `known` (kept for its content), else read
/// now (none when it is not a PDF or picture).
async fn codes_for(config: &AppConfig, pools: &Arc<DbPoolManager>, user: &str, id: i64, known: Option<Vec<String>>, today: chrono::NaiveDate) -> Vec<String> {
    match known {
        Some(k) => k,
        None => super::found::payment_codes(qr_codes(config, pools, user, id).await, today),
    }
}

/// Read file `id`'s QR codes (unless known for its content) and keep what
/// they and its `text` give (`super::found`); write it to the fields
/// (`super::apply::apply`) when `force` (an invoice, or a rule said so) or
/// when it is strong (`super::Found::strong`). The fields set; 0 when it
/// has no payment QR code (what the text gave stays).
pub async fn with_qr_codes(config: &AppConfig, pools: &Arc<DbPoolManager>, user: &str, id: i64, text: &str, lang: &'static str, force: bool) -> Result<usize, String> {
    let today = chrono::Utc::now().date_naive();
    let known = crate::db::pool::with_user_db(pools, user, move |c| {
        let Some(sha) = super::found::current_sha(c, id).map_err(|e| format!("{e:?}"))? else { return Ok::<_, String>(None) };
        let known = super::found::known_codes(c, id, &sha).map_err(|e| format!("{e:?}"))?;
        let receipt = super::found::receipt_typed(c, id).map_err(|e| format!("{e:?}"))?;
        Ok(Some((sha, known, receipt)))
    })
    .await?;
    let Some((sha, known, receipt)) = known else { return Ok(0) };
    let codes = codes_for(config, pools, user, id, known, today).await;
    let found = super::read_as(text, &codes, today, receipt);
    let now = chrono::Utc::now().timestamp();
    let text = text.to_string();
    crate::db::pool::with_user_db(pools, user, move |c| {
        let tx = crate::db::write_tx(c).map_err(|e| e.to_string())?;
        // Changed meanwhile: what its new content gives is read when it comes.
        if super::found::current_sha(&tx, id).ok().flatten().as_deref() != Some(sha.as_str()) {
            return Ok(0);
        }
        super::found::store(&tx, id, &sha, &text, Some(codes.clone()), &found).map_err(|e| format!("{e:?}"))?;
        let n = if !codes.is_empty() && (force || found.strong()) {
            super::apply::apply(&tx, id, &found.details, lang, false, now).map_err(|e| format!("{e:?}"))?
        } else {
            0
        };
        tx.commit().map_err(|e| e.to_string())?;
        Ok(n)
    })
    .await
}

/// What was found in file `id` whose text is `text`, for its details: kept
/// from before when its content and text are the same, else read now (its
/// QR codes too, once per content) and kept. Nothing is written to the
/// fields. `None`: a folder, or an empty file.
pub async fn details(config: &AppConfig, pools: &Arc<DbPoolManager>, user: &str, id: i64, text: String) -> Result<Option<super::found::PaymentDetails>, crate::files::docs::store::DocError> {
    use crate::files::docs::store::DocError;
    let db = DocError::Db;
    let cached = crate::db::pool::with_user_db(pools, user, move |c| Ok(known(c, id)))
    .await
    .map_err(db)??;
    let Some((sha, ct, receipt, cached)) = cached else { return Ok(None) };
    let key = super::found::text_key(&text, receipt);
    let pictured = qr_input(&ct).is_some();
    if let Some(c) = &cached
        && c.sha == sha
        && c.text == key
        && (c.qr.is_some() || !pictured)
    {
        let (items, strong, kind) = (c.items.clone(), c.strong, c.kind.clone());
        return crate::db::pool::with_user_db(pools, user, move |conn| Ok(super::found::view(conn, id, items, strong, kind)))
            .await
            .map_err(db)?
            .map(Some);
    }
    let today = chrono::Utc::now().date_naive();
    let known = cached.filter(|c| c.sha == sha).and_then(|c| c.qr).or_else(|| (!pictured).then(Vec::new));
    let codes = codes_for(config, pools, user, id, known, today).await;
    let found = super::read_as(&text, &codes, today, receipt);
    crate::db::pool::with_user_db(pools, user, move |conn| {
        // Not kept (a read-only database): shown all the same.
        if let Err(e) = super::found::store(conn, id, &sha, &text, Some(codes), &found) {
            tracing::debug!(error = ?e, "Files: the payment details found in a file could not be kept");
        }
        Ok(super::found::view(conn, id, super::found::items_of(&found), found.strong(), found.kind.key().map(str::to_string)))
    })
    .await
    .map_err(db)?
    .map(Some)
}

/// File `id`'s content (sha-256), its type, whether its document type is
/// a receipt's and what is kept for it; `None` for a folder or an empty
/// file.
#[allow(clippy::type_complexity)]
fn known(c: &rusqlite::Connection, id: i64) -> crate::files::docs::store::R<Option<(String, String, bool, Option<super::found::Cached>)>> {
    let Some(sha) = super::found::current_sha(c, id)? else { return Ok(None) };
    let f = crate::files::db::get_live(c, id)?;
    let ct = crate::search::mime::effective_type(&f.mime, Some(&f.name));
    Ok(Some((sha, ct, super::found::receipt_typed(c, id)?, super::found::cached(c, id)?)))
}
