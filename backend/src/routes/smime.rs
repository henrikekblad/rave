//! S/MIME for the browser (board card #258, phase 2: decrypting).
//!
//! - `GET/POST /api/smime/identities`, `GET/DELETE /api/smime/identities/{id}`:
//!   the user's own certificates, imported from a PKCS#12 file in the
//!   browser. The browser sends the certificate, its issuers and the private
//!   key sealed under the user's passphrase (`private_key_enc`, opaque here,
//!   as PGP's); the server reads the certificate itself for the details.
//! - `GET /api/messages/{folder}/{uid}/smime-envelope`: an encrypted
//!   message's enveloped-data as DER, for the browser to decrypt.
//! - `POST /api/messages/{folder}/{uid}/smime-signature`: the signature
//!   inside a message the browser decrypted, checked without the message:
//!   the browser sends the signature without its content and the digest of
//!   what was signed (`crate::smime::inner_signature`). The server never
//!   sees the decrypted message.

use std::sync::Arc;

use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::{ImapClient, ImapError};
use crate::routes::messages::{build_creds, folder_for};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The most issuing certificates kept with an own certificate.
const MAX_CHAIN: usize = 10;
/// The largest certificate read (DER).
const MAX_CERT_BYTES: usize = 64 * 1024;
/// The largest sealed private key: an RSA 16384-bit key is some 10 KB.
const MAX_SEALED_KEY_BYTES: usize = 64 * 1024;
/// The largest request to check an inner signature: the signature (as
/// large as `rave_smime` reads one) in base64, with room for the rest.
pub(crate) const MAX_SIGNATURE_REQUEST_BYTES: usize = rave_smime::MAX_SIGNATURE_BYTES / 3 * 4 + 4096;

/// One of the user's own certificates (`GET /api/smime/identities`).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SmimeIdentity {
    /// A UUID the browser made.
    pub id: String,
    /// The sending identity it is for; `None`: any of its addresses.
    pub identity_id: Option<i64>,
    /// SHA-256 of the certificate, `AB:CD:…`.
    pub fingerprint: String,
    pub emails: Vec<String>,
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: i64,
    pub not_after: i64,
    pub created_at: i64,
}

/// An own certificate with what the browser needs to use it
/// (`GET /api/smime/identities/{id}`).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SmimeIdentityRecord {
    #[serde(flatten)]
    pub identity: SmimeIdentity,
    /// The certificate (DER, base64).
    pub certificate: String,
    /// The issuing certificates from the file (DER, base64 each).
    pub chain: Vec<String>,
    /// The private key as the browser sealed it.
    pub private_key_enc: String,
}

impl From<db::smime::IdentitySummary> for SmimeIdentity {
    fn from(s: db::smime::IdentitySummary) -> Self {
        Self {
            id: s.id,
            identity_id: s.identity_id,
            fingerprint: s.fingerprint,
            emails: s.emails,
            subject: s.subject,
            issuer: s.issuer,
            serial: s.serial,
            not_before: s.not_before,
            not_after: s.not_after,
            created_at: s.created_at,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct StoreIdentityRequest {
    pub id: String,
    #[serde(default)]
    pub identity_id: Option<i64>,
    /// The certificate (DER, base64).
    pub certificate: String,
    /// The issuing certificates (DER, base64 each).
    #[serde(default)]
    pub chain: Vec<String>,
    /// The private key as the browser sealed it.
    pub private_key_enc: String,
}

/// The signature inside a message the browser decrypted
/// (`POST …/smime-signature`): never the message itself.
#[derive(Debug, Deserialize)]
pub struct InnerSignatureRequest {
    /// The CMS signed-data without its content (DER or BER, base64): the
    /// `smime.p7s`, or an opaque signature with its content taken out.
    pub signature: String,
    /// The digest algorithm the signature names (OID, dotted).
    pub digest_algorithm: String,
    /// The digest of what was signed (base64): the signed part in canonical
    /// form (CRLF line ends), or an opaque signature's content.
    pub digest: String,
    /// Signed as one opaque blob.
    #[serde(default)]
    pub opaque: bool,
}

fn bad(msg: &str) -> AppError {
    AppError::BadRequest(msg.to_string())
}

/// A base64 DER certificate, read.
fn certificate(b64: &str) -> Result<(Vec<u8>, rave_smime::SmimeSigner), AppError> {
    let der = B64.decode(b64.trim()).map_err(|_| bad("The certificate is not base64"))?;
    if der.len() > MAX_CERT_BYTES {
        return Err(bad("The certificate is too large"));
    }
    let details = rave_smime::certificate(&der).ok_or_else(|| bad("The certificate cannot be read"))?;
    Ok((der, details))
}

/// Whether `enc` is a key the browser sealed (a JSON object with the
/// envelope's fields), not a key in clear sent by mistake.
fn sealed(enc: &str) -> bool {
    if enc.len() > MAX_SEALED_KEY_BYTES || enc.contains("PRIVATE KEY") {
        return false;
    }
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(enc) else { return false };
    ["v", "kdf", "salt", "iv", "ct"].iter().all(|k| o.contains_key(*k))
}

/// The certificates of a chain kept one after another (DER), apart again.
fn split_der(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while data.len() >= 2 && data[0] == 0x30 {
        let (len, head): (usize, usize) = match data[1] {
            l if l < 0x80 => (usize::from(l), 2),
            0x81 if data.len() >= 3 => (usize::from(data[2]), 3),
            0x82 if data.len() >= 4 => ((usize::from(data[2]) << 8) | usize::from(data[3]), 4),
            0x83 if data.len() >= 5 => ((usize::from(data[2]) << 16) | (usize::from(data[3]) << 8) | usize::from(data[4]), 5),
            _ => break,
        };
        let Some(end) = head.checked_add(len).filter(|&e| e <= data.len()) else { break };
        out.push(data[..end].to_vec());
        data = &data[end..];
    }
    out
}

fn record_json(r: db::smime::IdentityRecord) -> SmimeIdentityRecord {
    SmimeIdentityRecord {
        certificate: B64.encode(&r.cert_der),
        chain: r.chain_der.as_deref().map(split_der).unwrap_or_default().iter().map(|c| B64.encode(c)).collect(),
        private_key_enc: r.private_key_enc,
        identity: r.summary.into(),
    }
}

/// `GET /api/smime/identities`: the user's own certificates, without keys.
pub async fn list_identities(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Json<Vec<SmimeIdentity>>, AppError> {
    let list = db::pool::with_user_db(&db_pool_manager, &session.user_hash, db::smime::list_identities)
        .await
        .map_err(AppError::InternalError)?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

/// `POST /api/smime/identities`: stores an own certificate with its sealed key.
pub async fn store_identity(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(req): Json<StoreIdentityRequest>,
) -> Result<Response, AppError> {
    let id = req.id.trim().to_string();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(bad("A key id is required"));
    }
    if !sealed(&req.private_key_enc) {
        return Err(bad("The private key must be sealed with a passphrase in the browser"));
    }
    let (der, details) = certificate(&req.certificate)?;
    if details.emails.is_empty() {
        return Err(bad("The certificate has no email address"));
    }
    if req.chain.len() > MAX_CHAIN {
        return Err(bad("Too many certificates in the chain"));
    }
    let mut chain = Vec::new();
    for c in &req.chain {
        chain.extend(certificate(c)?.0);
    }
    let cert = db::smime::CertFacts {
        fingerprint: details.fingerprint,
        emails: details.emails,
        der,
        subject: details.subject,
        issuer: details.issuer,
        serial: details.serial,
        not_before: details.not_before,
        not_after: details.not_after,
    };
    let (identity_id, key) = (req.identity_id, req.private_key_enc);
    let stored = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let chain = (!chain.is_empty()).then_some(chain);
        db::smime::store_identity(conn, &id, identity_id, &cert, chain.as_deref(), &key)?;
        db::smime::get_identity(conn, &id)?.ok_or_else(|| "Failed to read back the certificate".to_string())
    })
    .await
    .map_err(AppError::InternalError)?;
    Ok((StatusCode::CREATED, Json(SmimeIdentity::from(stored.summary))).into_response())
}

/// `GET /api/smime/identities/{id}`: an own certificate with its sealed key.
pub async fn get_identity(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Json<SmimeIdentityRecord>, AppError> {
    let found = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| db::smime::get_identity(conn, &id))
        .await
        .map_err(AppError::InternalError)?;
    found.map(|r| Json(record_json(r))).ok_or_else(|| AppError::NotFound("S/MIME certificate not found".into()))
}

/// `DELETE /api/smime/identities/{id}`.
pub async fn delete_identity(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let deleted = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| db::smime::delete_identity(conn, &id))
        .await
        .map_err(AppError::InternalError)?;
    if deleted {
        Ok(Json(serde_json::json!({ "status": "deleted" })))
    } else {
        Err(AppError::NotFound("S/MIME certificate not found".into()))
    }
}

/// `GET /api/messages/{folder}/{uid}/smime-envelope`: the enveloped-data of
/// an encrypted message (DER), read from the mail server when asked (the
/// browser asks when the user decrypts).
pub async fn envelope(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
) -> Result<Response, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    let raw = imap_client.fetch_raw_bytes(&build_creds(&session), &folder, uid).await.map_err(|e| match e {
        ImapError::MessageNotFound { .. } => AppError::NotFound(format!("Message UID {uid} not found in folder {folder}")),
        other => AppError::ServiceUnavailable(format!("IMAP error: {other}")),
    })?;
    let der = tokio::task::spawn_blocking(move || rave_smime::envelope(&raw))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?
        .map_err(|e| AppError::Status { status: StatusCode::UNPROCESSABLE_ENTITY, code: "NOT_SMIME_ENCRYPTED", message: format!("No S/MIME envelope: {e}") })?;
    let mut res = axum::body::Body::from(der).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/pkcs7-mime"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    crate::routes::untrusted::harden(h);
    Ok(res)
}

/// Checks of inner signatures each user may make: a burst of
/// [`SIGNATURE_BURST`] (a folder of encrypted mail opened one after another),
/// then [`SIGNATURE_PER_SECOND`] a second.
static SIGNATURE_CHECKS: std::sync::LazyLock<governor::DefaultKeyedRateLimiter<String>> = std::sync::LazyLock::new(|| {
    let rate = std::num::NonZeroU32::new(SIGNATURE_PER_SECOND).expect("not zero");
    let burst = std::num::NonZeroU32::new(SIGNATURE_BURST).expect("not zero");
    governor::RateLimiter::keyed(governor::Quota::per_second(rate).allow_burst(burst))
});
const SIGNATURE_BURST: u32 = 30;
const SIGNATURE_PER_SECOND: u32 = 2;

fn signature_turn(session: &SessionState) -> Result<(), AppError> {
    if SIGNATURE_CHECKS.len() > 10_000 {
        SIGNATURE_CHECKS.retain_recent();
    }
    SIGNATURE_CHECKS.check_key(&session.user_hash).map_err(|_| AppError::Status {
        status: StatusCode::TOO_MANY_REQUESTS,
        code: crate::error::codes::RATE_LIMITED,
        message: "Too many signatures checked at once; wait a moment".into(),
    })
}

/// `POST /api/messages/{folder}/{uid}/smime-signature`: the signature inside
/// this message, which the browser decrypted, checked against the digest it
/// made of the content and the message's From and Date (from the cache, not
/// from the browser). A signature that carries its content is refused: the
/// server is not to see the decrypted message.
pub async fn inner_signature(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
    Json(req): Json<InnerSignatureRequest>,
) -> Result<Json<rave_smime::SmimeStatus>, AppError> {
    let folder = folder_for(&session, &folder_id)?;
    signature_turn(&session)?;
    let p7 = B64.decode(req.signature.trim()).map_err(|_| bad("The signature is not base64"))?;
    let digest = B64.decode(req.digest.trim()).map_err(|_| bad("The digest is not base64"))?;
    if req.digest_algorithm.len() > 64 || digest.len() > 64 {
        return Err(bad("Not a digest"));
    }
    let cached = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| db::messages::get_single_message(conn, &folder, uid))
        .await
        .map_err(AppError::InternalError)?
        .ok_or_else(|| AppError::NotFound(format!("Message UID {uid} not found")))?;
    let keep = crate::smime::Keep { db: &db_pool_manager, user_hash: &session.user_hash };
    let sig = crate::smime::InnerSignature { p7, algorithm: req.digest_algorithm, digest, opaque: req.opaque };
    let date = (cached.date_epoch > 0).then_some(cached.date_epoch);
    match crate::smime::inner_signature(sig, &cached.from_address, date, keep).await.map_err(AppError::InternalError)? {
        Ok(status) => Ok(Json(status)),
        Err(rave_smime::DigestRefusal::Attached) => Err(bad("The signature is to come without the message")),
        Err(rave_smime::DigestRefusal::TooLarge) => {
            Err(AppError::Status { status: StatusCode::PAYLOAD_TOO_LARGE, code: "SIGNATURE_TOO_LARGE", message: "Signature too large".into() })
        }
    }
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/smime/identities", get(list_identities).post(store_identity))
        .route("/smime/identities/{id}", get(get_identity).delete(delete_identity))
        .route("/messages/{folder}/{uid}/smime-envelope", get(envelope))
        .route(
            "/messages/{folder}/{uid}/smime-signature",
            post(inner_signature).layer(axum::extract::DefaultBodyLimit::max(MAX_SIGNATURE_REQUEST_BYTES)),
        )
        .authed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sealed_key_is_taken() {
        let ok = r#"{"v":1,"kdf":"PBKDF2-SHA-256","iter":600000,"salt":"AA==","iv":"AA==","ct":"AA=="}"#;
        assert!(sealed(ok));
        assert!(!sealed("-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----"));
        assert!(!sealed(r#"{"v":1,"ct":"AA=="}"#));
        assert!(!sealed("MIIEvQIBADANBgkqhkiG9w0BAQEFAASC"));
        assert!(!sealed(&format!(r#"{{"v":1,"kdf":"x","salt":"","iv":"","ct":"{}"}}"#, "A".repeat(MAX_SEALED_KEY_BYTES))));
    }

    #[test]
    fn a_kept_chain_comes_apart_again() {
        let short = vec![0x30, 0x03, 1, 2, 3];
        let long: Vec<u8> = [vec![0x30, 0x82, 0x01, 0x00], vec![7; 256]].concat();
        let mid: Vec<u8> = [vec![0x30, 0x81, 0x90], vec![9; 0x90]].concat();
        let all = [short.clone(), long.clone(), mid.clone()].concat();
        assert_eq!(split_der(&all), vec![short, long, mid]);
        assert!(split_der(&[0x30, 0x82, 0xff]).is_empty(), "cut short");
        assert!(split_der(&[]).is_empty());
    }
}
