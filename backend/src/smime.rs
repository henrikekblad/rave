//! S/MIME status of an opened message (`MessageDetailResponse::smime_status`):
//! the signature checked by `rave_smime` against the system's roots. Worked
//! out each time the message is opened, never cached: certificates expire
//! and roots change. The body itself needs nothing here: `fetch_body` takes
//! the content out of opaque signed mail (`rave_smime::opaque_content`).

use std::sync::{Arc, OnceLock};

use crate::imap::client::{ImapClient, ImapCredentials};
use rave_smime::{Shape, SmimeStatus, TrustStore};

/// The system's roots, loaded once. `None` when OpenSSL could not load
/// them (signatures then show as not checked).
fn roots() -> Option<&'static TrustStore> {
    static ROOTS: OnceLock<Option<TrustStore>> = OnceLock::new();
    ROOTS
        .get_or_init(|| {
            TrustStore::system()
                .inspect_err(|e| tracing::warn!(error = %e, "Could not load the roots for S/MIME signatures"))
                .ok()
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

/// The S/MIME status of message `uid` in `folder` with these headers, sent
/// from `from`: `None` when it is not S/MIME. A signed message is read whole
/// from the server to check it (the exact bytes signed are not cached).
pub(crate) async fn status(
    imap_client: &Arc<dyn ImapClient>,
    creds: &ImapCredentials,
    folder: &str,
    uid: u32,
    raw_headers: &str,
    from: &str,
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
    match checked {
        Ok(Some(found)) => found,
        _ => Some(rave_smime::not_checked(shape)),
    }
}
