//! S/MIME status of an opened message (`MessageDetailResponse::smime_status`):
//! the signature checked by `rave_smime` against the system's roots and the
//! bundled Mozilla email roots. Worked out each time the message is opened,
//! never cached: certificates expire and roots change. The body itself needs
//! nothing here: `fetch_body` takes the content out of opaque signed mail
//! (`rave_smime::opaque_content`).
//!
//! A valid signature's certificate is kept (`smime_certs`, V163), to encrypt
//! to its owner later: S/MIME has no key lookup, the certificate comes with
//! the sender's signed mail. Only from messages opened; mail opened before
//! V163 adds its certificate when it is opened again (a backfill would have
//! to read every signed message whole from the IMAP server).

use std::sync::{Arc, OnceLock};

use crate::db;
use crate::imap::client::{ImapClient, ImapCredentials};
use rave_smime::{Shape, SmimeStatus, SmimeVerdict, TrustStore};

/// The system's roots, loaded once, with the revocation lists when the
/// server fetches them. `None` when OpenSSL could not load them (signatures
/// then show as not checked).
fn roots() -> Option<&'static TrustStore> {
    static ROOTS: OnceLock<Option<TrustStore>> = OnceLock::new();
    ROOTS
        .get_or_init(|| {
            TrustStore::system()
                .inspect_err(|e| tracing::warn!(error = %e, "Could not load the roots for S/MIME signatures"))
                .ok()
                // Revocation from the lists fetched in the background (SMIME_CRL_FETCH).
                .map(|roots| match crate::smime_crl::store() {
                    Some(crls) => roots.with_crls(crls),
                    None => roots,
                })
        })
        .as_ref()
}

/// Whether a cached body of a message with these headers was cached before
/// opaque signed mail was taken apart: it lists the `smime.p7m` blob as its
/// attachment, and is fetched again.
pub(crate) fn cached_before_unwrap(raw_headers: &str, attachments: &[crate::messages::types::AttachmentMeta]) -> bool {
    matches!(rave_smime::shape_of_headers(raw_headers), Some(Shape::Opaque | Shape::Pkcs7Mime))
        && attachments.iter().any(|a| {
            let ct = a.content_type.to_ascii_lowercase();
            ct.starts_with("application/pkcs7-mime") || ct.starts_with("application/x-pkcs7-mime")
        })
}

/// Where a checked signature's certificate is kept: the user's database.
pub(crate) struct Keep<'a> {
    pub db: &'a Arc<db::pool::DbPoolManager>,
    pub user_hash: &'a str,
}

/// The S/MIME status of message `uid` in `folder` with these headers, sent
/// from `from`: `None` when it is not S/MIME. A signed message is read whole
/// from the server to check it (the exact bytes signed are not cached); a
/// valid signature's certificate is kept in `keep`.
pub(crate) async fn status(
    imap_client: &Arc<dyn ImapClient>,
    creds: &ImapCredentials,
    folder: &str,
    uid: u32,
    raw_headers: &str,
    from: &str,
    keep: Keep<'_>,
) -> Option<SmimeStatus> {
    let shape = rave_smime::shape_of_headers(raw_headers)?;
    if shape == Shape::Encrypted {
        return Some(rave_smime::encrypted());
    }
    let raw = match imap_client.fetch_raw_bytes(creds, folder, uid).await {
        Ok(raw) => raw,
        Err(e) => {
            tracing::debug!(error = %e, "Could not read the S/MIME message to check it");
            return Some(rave_smime::not_checked(shape));
        }
    };
    let from = from.to_string();
    let checked = tokio::task::spawn_blocking(move || roots().map(|r| rave_smime::verify(&raw, &from, r))).await;
    let found = match checked {
        Ok(Some(found)) => found,
        _ => return Some(rave_smime::not_checked(shape)),
    };
    if let Some(status) = &found {
        keep_certificate(status, &keep).await;
    }
    found
}

/// What the browser sends to have the signature inside a message it
/// decrypted checked: never the message itself.
pub(crate) struct InnerSignature {
    /// The signed-data without its content (the detached form).
    pub p7: Vec<u8>,
    /// The digest algorithm the signature names (OID, dotted).
    pub algorithm: String,
    /// The digest of what was signed, made by the browser.
    pub digest: Vec<u8>,
    /// Signed as one opaque blob (the browser took the content out).
    pub opaque: bool,
}

/// The signature inside a message the browser decrypted, sent from `from`
/// on `date`: checked as [`status`] checks an outer one, against the digest
/// the browser made of the content (`rave_smime::verify_digest`). `Ok(Err)`
/// when the request is refused (the content came along). Nothing is stored
/// but a valid signature's certificate.
pub(crate) async fn inner_signature(
    sig: InnerSignature,
    from: &str,
    date: Option<i64>,
    keep: Keep<'_>,
) -> Result<Result<SmimeStatus, rave_smime::DigestRefusal>, String> {
    let from = from.to_string();
    let checked = tokio::task::spawn_blocking(move || {
        let roots = roots().ok_or("the roots for S/MIME signatures could not be loaded")?;
        Ok::<_, String>(rave_smime::verify_digest(&sig.p7, &sig.algorithm, &sig.digest, &from, roots, sig.opaque, date))
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(status) = &checked {
        keep_certificate(status, &keep).await;
    }
    Ok(checked)
}

/// Keeps a valid signature's certificate ([`keepable`]); a failure is only logged.
async fn keep_certificate(status: &SmimeStatus, keep: &Keep<'_>) {
    let Some(cert) = keepable(status) else { return };
    let caps = status.capabilities.clone();
    let now = chrono::Utc::now().timestamp();
    let kept = db::pool::with_user_db(keep.db, keep.user_hash, move |conn| db::smime::record_seen(conn, &cert, caps.as_deref(), now)).await;
    if let Err(e) = kept {
        tracing::debug!(error = %e, "Could not keep the S/MIME certificate");
    }
}

/// The certificate of a signature to keep: only a valid one (signed by the
/// sender, unchanged, chained to a trusted root, made out to From).
pub(crate) fn keepable(status: &SmimeStatus) -> Option<db::smime::CertFacts> {
    if status.verdict != Some(SmimeVerdict::Valid) {
        return None;
    }
    let der = status.signer_der.clone()?;
    let signer = rave_smime::certificate(&der)?;
    Some(db::smime::CertFacts {
        fingerprint: signer.fingerprint,
        emails: signer.emails,
        der,
        subject: signer.subject,
        issuer: signer.issuer,
        serial: signer.serial,
        not_before: signer.not_before,
        not_after: signer.not_after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETACHED: &[u8] = include_bytes!("../testdata/smime/detached.eml");

    /// The test message's own (self-signed) certificate as the only root:
    /// its signature is valid.
    fn trusting_alice() -> TrustStore {
        let first = rave_smime::verify(DETACHED, "alice@example.com", &TrustStore::from_certs(&[]).unwrap()).unwrap();
        TrustStore::from_certs(&[&first.signer_der.unwrap()]).unwrap()
    }

    #[test]
    fn only_a_valid_signature_is_kept() {
        let valid = rave_smime::verify(DETACHED, "alice@example.com", &trusting_alice()).unwrap();
        assert_eq!(valid.verdict, Some(SmimeVerdict::Valid), "{valid:?}");
        let cert = keepable(&valid).expect("kept");
        assert_eq!(cert.emails, ["alice@example.com"]);
        assert_eq!(cert.fingerprint, valid.signer.as_ref().unwrap().fingerprint);
        assert!(cert.subject.starts_with("CN=Alice Example"));
        assert!(cert.not_after > cert.not_before);

        let conn = db::pool::open_test_db();
        db::smime::record_seen(&conn, &cert, valid.capabilities.as_deref(), 1_000).unwrap();
        let kept = db::smime::certs_for(&conn, "alice@example.com", chrono::Utc::now().timestamp()).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].der, valid.signer_der.unwrap());

        // Self-signed with no root (unknown_issuer), another From, changed: not kept.
        let unknown = rave_smime::verify(DETACHED, "alice@example.com", &TrustStore::from_certs(&[]).unwrap()).unwrap();
        assert_eq!(unknown.verdict, Some(SmimeVerdict::UnknownIssuer));
        assert!(keepable(&unknown).is_none());
        let mismatch = rave_smime::verify(DETACHED, "bob@example.com", &trusting_alice()).unwrap();
        assert!(keepable(&mismatch).is_none());
        let changed = String::from_utf8_lossy(DETACHED).replace("Hello Bob", "Hello Eve").into_bytes();
        assert!(keepable(&rave_smime::verify(&changed, "alice@example.com", &trusting_alice()).unwrap()).is_none());
    }
}
