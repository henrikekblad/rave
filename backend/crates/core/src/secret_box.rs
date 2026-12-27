//! Encryption of stored secrets (other accounts' passwords and OAuth refresh
//! tokens, identity SMTP passwords, OAuth sign-in states) with one key per
//! purpose, and each ciphertext bound to what it belongs to.
//!
//! - Every purpose gets its own AES-256-GCM key, derived with HKDF-SHA256
//!   from a server key file (`data_dir/<name>.key`), so a value sealed for one
//!   purpose (e.g. an OAuth `state` that travels through the browser) can never
//!   be opened as another (a stored password).
//! - The associated data names the purpose, the user and the row (account or
//!   identity id): a ciphertext copied to another row or user does not open.
//! - Format: `0x02 || nonce (12) || ciphertext`. Values stored before (nonce ||
//!   ciphertext under the file key itself, no associated data) still open with
//!   `open`, which says so, so the caller can store them again in the new form.
//!   At startup every stored secret is re-sealed (`migrate_secrets` in
//!   `fetch` and `smtp::identity`); once none is left in the old form,
//!   `retire_legacy` turns the fallback off.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use hkdf::Hkdf;
use rand::RngCore;
use sha2_10::Sha256;

const VERSION: u8 = 2;

#[derive(Clone)]
pub struct SecretBox {
    key: Aes256Gcm,
    /// The file key itself, for values from before (only where some exist).
    legacy: Option<Aes256Gcm>,
    /// Off once every stored value is in the new form (shared by clones).
    legacy_on: Arc<AtomicBool>,
}

impl SecretBox {
    /// The key for `purpose` from a key file's 32 bytes. With `legacy`, values
    /// sealed directly with the file key still open.
    pub fn derive(file_key: &[u8], purpose: &str, legacy: bool) -> Self {
        let mut key = [0u8; 32];
        Hkdf::<Sha256>::new(Some(b"rave secret box v2"), file_key)
            .expand(purpose.as_bytes(), &mut key)
            .expect("32 bytes is a valid HKDF length");
        SecretBox {
            key: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key)),
            legacy: legacy.then(|| Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(file_key))),
            legacy_on: Arc::new(AtomicBool::new(legacy)),
        }
    }

    /// No value is stored in the old form any more: stop reading it.
    pub fn retire_legacy(&self) {
        self.legacy_on.store(false, Ordering::Relaxed);
    }

    /// Seal `plain`, bound to `aad` (purpose, user, row).
    pub fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        rand::rng().fill_bytes(&mut nonce);
        let ct = self
            .key
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: plain, aad: aad.as_bytes() })
            .expect("AES-GCM encrypt");
        let mut out = Vec::with_capacity(1 + 12 + ct.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend(ct);
        out
    }

    /// Open a sealed value: the plaintext, and whether it was in the old form
    /// (then store it again with `seal`).
    pub fn open(&self, aad: &str, data: &[u8]) -> Option<(Vec<u8>, bool)> {
        if data.len() > 13 && data[0] == VERSION {
            let (nonce, ct) = data[1..].split_at(12);
            if let Ok(plain) = self.key.decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad: aad.as_bytes() }) {
                return Some((plain, false));
            }
        }
        // Old form: a random nonce may well start with 0x02 too.
        let legacy = self.legacy.as_ref().filter(|_| self.legacy_on.load(Ordering::Relaxed))?;
        if data.len() < 12 {
            return None;
        }
        let (nonce, ct) = data.split_at(12);
        legacy.decrypt(Nonce::from_slice(nonce), ct).ok().map(|p| (p, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_KEY: [u8; 32] = [5u8; 32];

    #[test]
    fn sealed_values_are_bound_to_purpose_and_row() {
        let accounts = SecretBox::derive(&FILE_KEY, "fetch-account", true);
        let states = SecretBox::derive(&FILE_KEY, "oauth-state", false);
        let sealed = accounts.seal("fetch-account|ab12|7", b"app-password");
        assert_eq!(sealed[0], 2);
        assert!(!sealed.windows(12).any(|w| w == b"app-password"));
        assert_eq!(accounts.open("fetch-account|ab12|7", &sealed), Some((b"app-password".to_vec(), false)));
        assert!(accounts.open("fetch-account|ab12|8", &sealed).is_none(), "another account");
        assert!(accounts.open("fetch-account|cd34|7", &sealed).is_none(), "another user");
        assert!(states.open("fetch-account|ab12|7", &sealed).is_none(), "another purpose's key");
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(accounts.open("fetch-account|ab12|7", &tampered).is_none());
    }

    #[test]
    fn values_from_before_still_open_and_say_so() {
        let file = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&FILE_KEY));
        let nonce = [2u8; 12]; // starts like the new format
        let mut old = nonce.to_vec();
        old.extend(file.encrypt(Nonce::from_slice(&nonce), &b"old-password"[..]).unwrap());
        let accounts = SecretBox::derive(&FILE_KEY, "fetch-account", true);
        assert_eq!(accounts.open("fetch-account|ab12|7", &old), Some((b"old-password".to_vec(), true)));
        // Where there never was an old form, it does not open.
        assert!(SecretBox::derive(&FILE_KEY, "oauth-state", false).open("x", &old).is_none());
        // Retired (after the startup migration): the old form no longer opens.
        let clone = accounts.clone();
        accounts.retire_legacy();
        assert!(clone.open("fetch-account|ab12|7", &old).is_none());
    }
}
