//! Whether the certificates of a signature were revoked, from certificate
//! revocation lists (CRLs, RFC 5280): those the signature carries, and those
//! the server fetched from the distribution points the certificates name.
//!
//! Nothing here goes on the network. The server's [`CrlSource`] hands out
//! the lists it has and hears which ones certificates name; it fetches them
//! in the background on its own schedule, never when a message is opened, so
//! an authority does not learn when its certificates' mail is read. A list
//! counts only when its issuer is the certificate's issuer, it is signed with
//! the issuer's key and it is current (a list past its nextUpdate still
//! counts for a revocation, never for "not revoked"). Delta CRLs are not
//! read, and a partitioned list (with an issuingDistributionPoint) only when
//! it came from a distribution point the certificate itself names. OCSP is
//! not asked: a query names the certificate, and so the sender, each time.
//!
//! A revoked certificate makes the signature invalid, whenever it was made:
//! the signing time is the signer's own word, and a stolen key signs with
//! any time it likes.

use super::*;
use foreign_types::ForeignTypeRef;
use openssl::x509::{CrlStatus, ReasonCode, X509Crl};
use openssl_sys as ffi;
use std::sync::Arc;

/// The largest revocation list read (some authorities' lists are some
/// megabytes).
pub const MAX_CRL_BYTES: usize = 32 * 1024 * 1024;
/// Lists read from one signature at most.
const MAX_EMBEDDED_CRLS: usize = 16;
/// Distribution points taken from one certificate at most.
const MAX_POINTS: usize = 4;
/// The longest distribution point URL taken.
pub const MAX_URL_LEN: usize = 2048;
/// How long a list without a nextUpdate counts as current.
const NO_NEXT_UPDATE_SECS: i64 = 7 * 86_400;

/// A certificate revocation list, read.
pub struct Crl {
    crl: X509Crl,
    this_update: i64,
    next_update: Option<i64>,
    /// The issuer keys (DER) its signature was found good with: a list of
    /// some megabytes is hashed once, not on every message.
    verified: std::sync::Mutex<Vec<Vec<u8>>>,
}

impl Crl {
    /// A list as a distribution point serves it: DER, or PEM.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_CRL_BYTES {
            return Err("revocation list too large".into());
        }
        let crl = X509Crl::from_der(data).or_else(|e| if data.starts_with(b"-----") { X509Crl::from_pem(data) } else { Err(e) });
        // Whatever OpenSSL queued on the way is not for the next caller.
        let crl = crl.map_err(|e| first_reason(&e));
        let _ = openssl::error::ErrorStack::get();
        Self::of(crl?)
    }

    fn of(crl: X509Crl) -> Result<Self, String> {
        let this_update = unix(crl.last_update()).ok_or("unreadable thisUpdate")?;
        let next_update = crl.next_update().and_then(unix);
        Ok(Self { crl, this_update, next_update, verified: Default::default() })
    }

    /// When the list was issued (thisUpdate, Unix seconds).
    pub fn this_update(&self) -> i64 {
        self.this_update
    }

    /// When the next list is due (nextUpdate, Unix seconds), if it says.
    pub fn next_update(&self) -> Option<i64> {
        self.next_update
    }

    /// Whether it is current at `now`.
    fn current(&self, now: i64) -> bool {
        now <= self.next_update.unwrap_or(self.this_update.saturating_add(NO_NEXT_UPDATE_SECS))
    }

    /// The list as DER.
    #[cfg(test)]
    pub(crate) fn der(&self) -> Result<Vec<u8>, openssl::error::ErrorStack> {
        self.crl.to_der()
    }

    /// Whether it is signed with `key`.
    fn signed_by(&self, key: &openssl::pkey::PKeyRef<openssl::pkey::Public>) -> bool {
        let Ok(der) = key.public_key_to_der() else { return false };
        let mut verified = self.verified.lock().unwrap_or_else(|e| e.into_inner());
        if verified.contains(&der) {
            return true;
        }
        let good = self.crl.verify(key).unwrap_or(false);
        if good && verified.len() < 4 {
            verified.push(der);
        }
        good
    }

    fn has_extension(&self, nid: libc::c_int) -> bool {
        // SAFETY: the pointer is the list's own; lastpos -1 searches from the start.
        unsafe { ffi::X509_CRL_get_ext_by_NID(self.crl.as_ptr(), nid, -1) >= 0 }
    }
}

/// Where the lists of distribution points come from: the server's cache,
/// filled in the background.
pub trait CrlSource: Send + Sync {
    /// The list last fetched from `url`, if any.
    fn crl(&self, url: &str) -> Option<Arc<Crl>>;
    /// A certificate being judged names `url` as its distribution point:
    /// for the next background fetch, never fetched here.
    fn wanted(&self, url: &str);
}

/// What the revocation check found.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum RevocationState {
    /// The signing certificate is on no current list of its issuer.
    Good,
    /// The signing certificate, or one that issued it, is revoked.
    Revoked,
    /// It could not be told ([`SmimeRevocation::unknown`] says why).
    Unknown,
}

/// Where the list that decided came from.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum RevocationSource {
    /// Fetched by the server from the certificate's distribution point.
    Fetched,
    /// Carried in the signature.
    Signature,
}

/// Why revocation could not be told.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum RevocationUnknown {
    /// The certificate names no list Rave can fetch, and the signature
    /// carries none.
    NoList,
    /// The list has not been fetched yet (the server fetches it in the
    /// background).
    Pending,
    /// The list could not be used: another issuer, a bad signature, a kind
    /// Rave does not read.
    Unusable,
    /// The list is out of date (past its nextUpdate).
    Stale,
}

/// The revocation check of a signature's certificates
/// (`SmimeStatus::revocation`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SmimeRevocation {
    pub state: RevocationState,
    /// Where the deciding list came from (`good`, `revoked`).
    pub source: Option<RevocationSource>,
    /// When the deciding list was issued (Unix seconds).
    pub list_issued: Option<i64>,
    /// When the certificate was revoked (Unix seconds).
    pub revoked_at: Option<i64>,
    /// Why, as RFC 5280 names it in snake case (`key_compromise`,
    /// `superseded`, …), when the list says.
    pub revoked_reason: Option<String>,
    /// A certificate that issued the signer's was revoked, not the signer's own.
    pub issuer_revoked: bool,
    /// Why it could not be told (`unknown`).
    pub unknown: Option<RevocationUnknown>,
}

/// The lists a signature carries (its `crls`), at most [`MAX_EMBEDDED_CRLS`].
pub(crate) fn embedded_pkcs7(p7: &Pkcs7) -> Vec<Crl> {
    let Some(signed) = p7.signed() else { return Vec::new() };
    // SAFETY: the signed-data's stack of lists is its own (or null).
    unsafe { copies((*signed.as_ptr()).crl) }
}

/// Copies of the lists in a stack (through their DER), at most
/// [`MAX_EMBEDDED_CRLS`].
///
/// # Safety
/// `crls` is null or a valid `STACK_OF(X509_CRL)`.
pub(crate) unsafe fn copies(crls: *const ffi::stack_st_X509_CRL) -> Vec<Crl> {
    if crls.is_null() {
        return Vec::new();
    }
    let st = crls.cast::<ffi::OPENSSL_STACK>();
    // SAFETY: as the function's; each entry is checked for null and read
    // only to copy it.
    let ders: Vec<Vec<u8>> = unsafe {
        let n = ffi::OPENSSL_sk_num(st).clamp(0, MAX_EMBEDDED_CRLS as libc::c_int);
        (0..n)
            .filter_map(|i| {
                let c = ffi::OPENSSL_sk_value(st, i).cast::<ffi::X509_CRL>();
                (!c.is_null()).then(|| openssl::x509::X509CrlRef::from_ptr(c).to_der().ok()).flatten()
            })
            .collect()
    };
    ders.iter().filter_map(|der| X509Crl::from_der(der).ok()).filter_map(|c| Crl::of(c).ok()).collect()
}

/// Frees a stack of lists the caller owns (a `get1`), with its lists.
///
/// # Safety
/// `crls` is null or a `STACK_OF(X509_CRL)` the caller owns.
pub(crate) unsafe fn free_crls(crls: *mut ffi::stack_st_X509_CRL) {
    unsafe extern "C" fn free(c: *mut libc::c_void) {
        // SAFETY: an entry of the stack, freed once.
        unsafe { ffi::X509_CRL_free(c.cast()) }
    }
    if !crls.is_null() {
        // SAFETY: as the function's.
        unsafe { ffi::OPENSSL_sk_pop_free(crls.cast(), Some(free)) }
    }
}

/// The http(s) distribution points a certificate names.
pub fn distribution_points(cert: &X509Ref) -> Vec<String> {
    let mut out = Vec::new();
    let Some(points) = cert.crl_distribution_points() else { return out };
    for point in &points {
        let Some(names) = point.distpoint().and_then(|d| d.fullname()) else { continue };
        for name in names {
            let Some(uri) = name.uri() else { continue };
            let lower = uri.get(..8).unwrap_or(uri).to_ascii_lowercase();
            let web = lower.starts_with("http://") || lower.starts_with("https://");
            if web && uri.len() <= MAX_URL_LEN && !uri.chars().any(char::is_control) && !out.iter().any(|u| u == uri) {
                out.push(uri.to_string());
            }
            if out.len() >= MAX_POINTS {
                return out;
            }
        }
    }
    out
}

/// One certificate's finding.
enum Finding {
    Good { source: RevocationSource, issued: i64 },
    Revoked { source: RevocationSource, issued: i64, at: Option<i64>, reason: Option<String> },
    Unknown(RevocationUnknown),
}

/// The revocation of a verified `chain` (the signer first, the trust anchor
/// last) at `now`, from the lists `embedded` in the signature and those of
/// `source`. `None`: nothing to check with (no source and no list in the
/// signature, or only the anchor).
pub(crate) fn check(chain: &[X509], embedded: &[Crl], source: Option<&dyn CrlSource>, now: i64) -> Option<SmimeRevocation> {
    if chain.len() < 2 || (source.is_none() && embedded.is_empty()) {
        return None;
    }
    let none = SmimeRevocation { state: RevocationState::Unknown, source: None, list_issued: None, revoked_at: None, revoked_reason: None, issuer_revoked: false, unknown: None };
    // Every certificate's points noted first (for the background fetch),
    // then the first revocation found, the signer's own first.
    let findings: Vec<Finding> = chain.windows(2).map(|pair| check_one(&pair[0], &pair[1], embedded, source, now)).collect();
    let mut leaf = none.clone();
    for (i, finding) in findings.into_iter().enumerate() {
        match finding {
            Finding::Revoked { source, issued, at, reason } => {
                return Some(SmimeRevocation {
                    state: RevocationState::Revoked,
                    source: Some(source),
                    list_issued: Some(issued),
                    revoked_at: at,
                    revoked_reason: reason,
                    issuer_revoked: i > 0,
                    unknown: None,
                });
            }
            // The signer's own decides; its issuers' count only when revoked.
            _ if i > 0 => {}
            Finding::Good { source, issued } => {
                leaf = SmimeRevocation { state: RevocationState::Good, source: Some(source), list_issued: Some(issued), ..none.clone() };
            }
            Finding::Unknown(why) => leaf = SmimeRevocation { unknown: Some(why), ..none.clone() },
        }
    }
    Some(leaf)
}

/// Whether `cert`, issued by `issuer`, is on a list.
fn check_one(cert: &X509, issuer: &X509Ref, embedded: &[Crl], source: Option<&dyn CrlSource>, now: i64) -> Finding {
    let points = distribution_points(cert);
    let mut fetched: Vec<Arc<Crl>> = Vec::new();
    if let Some(source) = source {
        for url in &points {
            source.wanted(url);
            if let Some(crl) = source.crl(url) {
                fetched.push(crl);
            }
        }
    }
    let candidates = embedded
        .iter()
        .filter(|c| same_name(c.crl.issuer_name(), cert.issuer_name()))
        .map(|c| (c, RevocationSource::Signature))
        .chain(fetched.iter().map(|c| (&**c, RevocationSource::Fetched)));
    let Ok(key) = issuer.public_key() else { return Finding::Unknown(RevocationUnknown::Unusable) };
    let mut good: Option<(RevocationSource, i64)> = None;
    let mut worst: Option<RevocationUnknown> = None;
    let mut seen = false;
    for (crl, from) in candidates {
        seen = true;
        match look_up(crl, cert, &key, from == RevocationSource::Fetched, now) {
            Ok(Some(revoked)) => return Finding::Revoked { source: from, issued: crl.this_update, at: revoked.0, reason: revoked.1 },
            Ok(None) => {
                if good.is_none_or(|(_, issued)| crl.this_update > issued) {
                    good = Some((from, crl.this_update));
                }
            }
            Err(why) => worst = worst.max(Some(why)),
        }
    }
    let _ = openssl::error::ErrorStack::get();
    if let Some((source, issued)) = good {
        return Finding::Good { source, issued };
    }
    Finding::Unknown(match worst {
        Some(why) => why,
        None if seen => RevocationUnknown::Unusable,
        None if source.is_some() && !points.is_empty() => RevocationUnknown::Pending,
        None => RevocationUnknown::NoList,
    })
}

/// A revoked entry: when, and why.
type Revoked = (Option<i64>, Option<String>);

/// `cert` looked up in `crl`: `Ok(Some)` revoked, `Ok(None)` not on a
/// current list, `Err` why the list does not tell.
fn look_up(crl: &Crl, cert: &X509, issuer_key: &openssl::pkey::PKeyRef<openssl::pkey::Public>, from_point: bool, now: i64) -> Result<Option<Revoked>, RevocationUnknown> {
    if !same_name(crl.crl.issuer_name(), cert.issuer_name()) {
        return Err(RevocationUnknown::Unusable);
    }
    if !crl.signed_by(issuer_key) {
        return Err(RevocationUnknown::Unusable);
    }
    // A delta list says only what changed since a base list; a partitioned
    // one covers only some certificates: counted only when the certificate
    // names it itself.
    if crl.has_extension(ffi::NID_delta_crl) || (crl.has_extension(ffi::NID_issuing_distribution_point) && !from_point) {
        return Err(RevocationUnknown::Unusable);
    }
    if crl.this_update > now.saturating_add(CLOCK_SKEW_SECS) {
        return Err(RevocationUnknown::Unusable);
    }
    let current = crl.current(now);
    match crl.crl.get_by_cert(cert) {
        CrlStatus::Revoked(entry) => {
            let reason = entry.extension::<ReasonCode>().ok().flatten().and_then(|(_, r)| r.get_i64().ok());
            // A certificate on hold may have been released since an old list.
            if reason == Some(i64::from(ffi::CRL_REASON_CERTIFICATE_HOLD)) && !current {
                return Err(RevocationUnknown::Stale);
            }
            Ok(Some((unix(entry.revocation_date()), reason.and_then(reason_name).map(str::to_string))))
        }
        CrlStatus::NotRevoked | CrlStatus::RemoveFromCrl(_) if current => Ok(None),
        _ => Err(RevocationUnknown::Stale),
    }
}

fn same_name(a: &openssl::x509::X509NameRef, b: &openssl::x509::X509NameRef) -> bool {
    a.try_cmp(b).is_ok_and(|o| o == std::cmp::Ordering::Equal)
}

/// RFC 5280's CRLReason, in snake case.
fn reason_name(code: i64) -> Option<&'static str> {
    Some(match code {
        0 => "unspecified",
        1 => "key_compromise",
        2 => "ca_compromise",
        3 => "affiliation_changed",
        4 => "superseded",
        5 => "cessation_of_operation",
        6 => "certificate_hold",
        9 => "privilege_withdrawn",
        10 => "aa_compromise",
        _ => return None,
    })
}

impl std::fmt::Debug for Crl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crl").field("this_update", &self.this_update).field("next_update", &self.next_update).finish()
    }
}
