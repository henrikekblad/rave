//! The previews' answers, shared by mail attachments, Files, chat and notes:
//! an office document as PDF for pdf.js ([`converted_pdf`], through the
//! Office converter and its cache) and a HEIC/HEIF, PSD or JPEG 2000
//! picture as JPEG ([`heic_jpeg`], by the OCR worker process), with the
//! errors the web app shows its download fallback for.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::ocr::{OcrError, render};
use crate::office_preview::{ConvertError, OfficePreview};

/// An error with its HTTP status and code (`PREVIEW_*`).
pub fn status(status: StatusCode, code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Status { status, code, message: message.into() }
}

/// 429 (this user) or 503 (everyone) with `Retry-After`.
pub fn busy(code: StatusCode, message: &str, retry_after: &'static str) -> Response {
    let mut res = status(code, "PREVIEW_BUSY", message).into_response();
    res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static(retry_after));
    res
}

/// The file name's stem, safe in a `Content-Disposition` header.
pub fn pdf_stem(filename: &str) -> String {
    filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename)
        .chars()
        .filter(|c| !c.is_ascii_control() && *c != '"' && *c != '\\')
        .collect()
}

/// `data` (an office file of type `ext`, checked) converted to PDF for
/// pdf.js, or the error the client shows its download fallback for. Shared
/// by mail attachments, Files (`/api/files/{id}/preview.pdf`), chat and notes.
pub async fn converted_pdf(
    user_hash: &str,
    db_pool_manager: &crate::db::pool::DbPoolManager,
    converter: &OfficePreview,
    ext: &'static str,
    data: &[u8],
    stem: &str,
) -> Result<Response, AppError> {
    let gate = db_pool_manager.gate().clone();
    let owner = user_hash.to_string();
    let converted = converter
        .pdf(user_hash, ext, data, || crate::db::pool::valid_user_hash(&owner) && !gate.is_deleted(&owner))
        .await;
    let pdf = match converted {
        Ok(pdf) => pdf,
        Err(e) => {
            // The details (converter URLs, its messages) stay in the log.
            if !matches!(e, ConvertError::NotCached | ConvertError::Unsupported) {
                tracing::warn!(error = %e, ext, size = data.len(), "Office preview failed");
            }
            return match e {
                ConvertError::Busy => Ok(busy(StatusCode::SERVICE_UNAVAILABLE, "The office converter is busy", "10")),
                ConvertError::Timeout => Err(status(StatusCode::GATEWAY_TIMEOUT, "PREVIEW_TIMEOUT", "The conversion took too long")),
                ConvertError::Unreadable(_) => Err(status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The document cannot be converted")),
                ConvertError::Down(_) => Err(AppError::ServiceUnavailable("The office converter is not reachable".into())),
                ConvertError::Failed(_) => Err(status(StatusCode::BAD_GATEWAY, "PREVIEW_FAILED", "The document could not be converted")),
                // Cache-only previews (OFFICE_PREVIEW_CACHE_ONLY) and none
                // cached: the client shows its download fallback.
                ConvertError::NotCached => Err(status(StatusCode::NOT_FOUND, "PREVIEW_NOT_CACHED", "No preview of this document")),
                ConvertError::Unsupported => Err(status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document")),
            };
        }
    };

    let mut res = Response::builder()
        // Only ever a PDF (checked), for pdf.js; never HTML.
        .header("content-type", "application/pdf")
        // RFC 5987: a name with å, ä or ö is not a valid header value as is.
        .header("content-disposition", rave_files::disposition("inline", &format!("{stem}.pdf")))
        .header("cache-control", "private, no-cache")
        .body(axum::body::Body::from(pdf))
        .map_err(|e| AppError::InternalError(format!("Failed to build response: {e}")))?;
    rave_files::untrusted::harden(res.headers_mut());
    Ok(res)
}

/// `data` (a HEIC/HEIF picture, PSD/PSB or JPEG 2000 file, checked by its first bytes) as a JPEG
/// response named `stem.jpg`, or the error the client shows its download
/// fallback for. `etag`: sent along, with `no-cache` (Files); without one the
/// answer is kept for an hour. One conversion at a time per `user` (the
/// user hash). Shared with Files (`/api/files/{id}/preview.jpg`).
pub async fn heic_jpeg(user: &str, data: &[u8], stem: &str, etag: Option<HeaderValue>) -> Result<Response, AppError> {
    // A Photoshop file: only its composite goes to the worker.
    let flat;
    let data = if render::is_psd(data) {
        flat = crate::files::thumbs::without_layers(crate::files::thumbs::Source::Bytes(data))
            .await
            .map_err(|_| status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The picture cannot be read"))?
            .ok_or_else(|| status(StatusCode::PAYLOAD_TOO_LARGE, "PREVIEW_TOO_LARGE", "The picture is too large to preview"))?;
        &flat[..]
    } else {
        data
    };
    if !render::converts(data) {
        if render::is_heif(data) {
            return Err(AppError::NotFound("HEIC previews are not in this build".into()));
        }
        return Err(status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not a HEIC, PSD or JPEG 2000 picture"));
    }
    if data.len() as u64 > render::MAX_BYTES {
        return Err(status(StatusCode::PAYLOAD_TOO_LARGE, "PREVIEW_TOO_LARGE", "The picture is too large to preview"));
    }
    let jpeg = match render::picture_to_jpeg(user, data, render::PREVIEW_SIDE, render::PREVIEW_QUALITY).await {
        Ok(jpeg) => jpeg,
        Err(e) => {
            if !matches!(e, OcrError::Unreadable(_)) {
                tracing::warn!(error = %e, size = data.len(), "HEIC/PSD/JPEG 2000 preview failed");
            }
            return match e {
                OcrError::Unreadable(_) => Err(status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The picture cannot be read")),
                OcrError::Timeout => Err(status(StatusCode::GATEWAY_TIMEOUT, "PREVIEW_TIMEOUT", "The conversion took too long")),
                OcrError::Busy => Ok(busy(StatusCode::SERVICE_UNAVAILABLE, "Other pictures are being converted", "5")),
                OcrError::Failed(_) => Err(status(StatusCode::BAD_GATEWAY, "PREVIEW_FAILED", "The picture could not be converted")),
            };
        }
    };
    let mut res = Response::builder()
        // Only ever a JPEG (the worker's output is checked).
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(header::CONTENT_DISPOSITION, rave_files::disposition("inline", &format!("{stem}.jpg")))
        .header(header::CACHE_CONTROL, if etag.is_some() { "private, no-cache" } else { "private, max-age=3600" })
        .body(axum::body::Body::from(jpeg))
        .map_err(|e| AppError::InternalError(format!("Failed to build response: {e}")))?;
    if let Some(e) = etag {
        res.headers_mut().insert(header::ETAG, e);
    }
    rave_files::untrusted::harden(res.headers_mut());
    Ok(res)
}
