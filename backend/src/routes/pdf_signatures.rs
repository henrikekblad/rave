//! Signatures kept for signing PDFs (#265): the web app stamps a drawn or
//! typed signature, initials and the date onto a PDF's pages in the browser
//! (a visual signature, not a cryptographic one) and keeps the signatures
//! here to use them again (`db::pdf_signatures`).
//!
//! - `GET /api/pdf-signatures`: `{"signatures": [...]}`, the newest first.
//! - `POST /api/pdf-signatures?kind=signature|initials&source=drawn|typed`
//!   with the PNG as the body (transparent background, at most
//!   [`MAX_PNG_BYTES`] and [`MAX_SIDE`] pixels a side): the new entry.
//! - `GET /api/pdf-signatures/{id}/image`: the PNG, for the user only
//!   (`nosniff`, a sandboxing CSP; the id is never reused, so it is cached).
//! - `DELETE /api/pdf-signatures/{id}`: the signatures left, as the list.

use std::io::Cursor;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::db::pdf_signatures::{self as store, PdfSignature, PdfSignatureError};
use crate::error::AppError;

/// Largest PNG kept (a signature drawn on a phone is some 20 KB).
pub const MAX_PNG_BYTES: usize = 512 * 1024;
/// Widest and tallest a kept PNG may be, in pixels.
pub const MAX_SIDE: u32 = 4000;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Deserialize)]
pub struct NewSignatureQuery {
    kind: Option<String>,
    source: Option<String>,
}

#[derive(Serialize)]
pub struct SignaturesResponse {
    signatures: Vec<PdfSignature>,
}

/// The PNG's size in pixels, when `bytes` is a PNG within the limits.
fn png_size(bytes: &[u8]) -> Result<(u32, u32), AppError> {
    if bytes.len() > MAX_PNG_BYTES {
        return Err(AppError::BadRequest(format!("The picture is larger than {} KB", MAX_PNG_BYTES / 1024)));
    }
    if !bytes.starts_with(PNG_MAGIC) {
        return Err(AppError::BadRequest("The picture is not a PNG".into()));
    }
    let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
        .into_dimensions()
        .map_err(|_| AppError::BadRequest("The picture is not a PNG".into()))?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(AppError::BadRequest(format!("The picture is at most {MAX_SIDE} pixels a side")));
    }
    Ok((w, h))
}

fn one_of(value: Option<&str>, allowed: &[&'static str], what: &str) -> Result<&'static str, AppError> {
    let v = value.unwrap_or("").trim();
    allowed.iter().copied().find(|a| *a == v).ok_or_else(|| AppError::BadRequest(format!("{what} is {}", allowed.join(" or "))))
}

/// `GET /api/pdf-signatures`
pub async fn list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let signatures = db::pool::with_user_db(&pool, &session.user_hash, |conn| store::list(conn).map_err(|e| e.to_string()))
        .await
        .map_err(AppError::InternalError)?;
    Ok(Json(SignaturesResponse { signatures }).into_response())
}

/// `POST /api/pdf-signatures?kind=&source=` with the PNG as the body.
pub async fn create(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Query(q): Query<NewSignatureQuery>,
    body: Bytes,
) -> Result<Response, AppError> {
    let kind = one_of(q.kind.as_deref(), &["signature", "initials"], "kind")?;
    let source = one_of(q.source.as_deref(), &["drawn", "typed"], "source")?;
    let (width, height) = png_size(&body)?;
    let saved = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
        Ok(store::insert(conn, kind, source, &body, width, height))
    })
    .await
    .map_err(AppError::InternalError)?;
    match saved {
        Ok(s) => Ok((StatusCode::CREATED, Json(s)).into_response()),
        Err(e @ PdfSignatureError::Limit) => Err(AppError::BadRequest(format!("{e}: remove one first"))),
        Err(e) => Err(AppError::InternalError(e.to_string())),
    }
}

/// `GET /api/pdf-signatures/{id}/image`
pub async fn image(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let png = db::pool::with_user_db(&pool, &session.user_hash, move |conn| store::image(conn, id).map_err(|e| e.to_string()))
        .await
        .map_err(AppError::InternalError)?
        .ok_or_else(|| AppError::NotFound("No such signature".into()))?;
    let mut res = Response::new(axum::body::Body::from(png));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    // An id is never given again (AUTOINCREMENT): its picture never changes.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    Ok(res)
}

/// `DELETE /api/pdf-signatures/{id}`
pub async fn delete(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let left = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
        let gone = store::delete(conn, id).map_err(|e| e.to_string())?;
        if !gone {
            return Ok(None);
        }
        store::list(conn).map(Some).map_err(|e| e.to_string())
    })
    .await
    .map_err(AppError::InternalError)?;
    let signatures = left.ok_or_else(|| AppError::NotFound("No such signature".into()))?;
    Ok(Json(SignaturesResponse { signatures }).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{delete as delete_r, get};

    Routes::new()
        .route("/pdf-signatures", get(list).post(create))
        .demo_capped(Method::POST, Demo::Write, "pdf_signatures", 10)
        .route("/pdf-signatures/{id}", delete_r(delete))
        .demo(Method::DELETE, Demo::Write)
        .route("/pdf-signatures/{id}/image", get(image))
        .authed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 PNG.
    const PNG_2X1: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
        0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf4, 0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x0f, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63,
        0x60, 0x00, 0x02, 0x01, 0x05, 0x83, 0xff, 0x00, 0x02, 0x08, 0x01, 0x60, 0x55, 0x83, 0xe3, 0x2b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
        0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn png_size_reads_the_header_and_refuses_the_rest() {
        assert_eq!(png_size(PNG_2X1).unwrap(), (2, 1));
        assert!(png_size(b"GIF89a....").is_err());
        assert!(png_size(&PNG_2X1[..12]).is_err(), "cut before the header");
        assert!(png_size(&vec![0u8; MAX_PNG_BYTES + 1]).is_err());
    }

    #[test]
    fn kinds_and_sources() {
        assert_eq!(one_of(Some("initials"), &["signature", "initials"], "kind").unwrap(), "initials");
        assert!(one_of(Some("stamp"), &["signature", "initials"], "kind").is_err());
        assert!(one_of(None, &["drawn", "typed"], "source").is_err());
    }
}
