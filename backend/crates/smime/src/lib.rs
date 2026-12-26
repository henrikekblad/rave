//! S/MIME in received mail (RFC 8551), split out of the server crate
//! (rav-email-server): which messages are S/MIME, their signatures checked
//! (over the exact bytes signed, the signer's certificate chained to a
//! trusted root, its dates, its addresses against From), and the content of
//! opaque signed mail (`application/pkcs7-mime; smime-type=signed-data`)
//! taken out so it reads as a normal message.
//!
//! Checked on the server: it needs no private key, and the web, the Android
//! app, search and AI agents all see the same result. Decrypting, signing
//! and encrypting (later) need the user's private key and are the browser's.
//!
//! OpenSSL's PKCS#7 does the work: it reads the BER (indefinite lengths)
//! several clients send, which a DER-only reader refuses, and builds the
//! certificate chain with the S/MIME signing purpose. Input is hostile: the
//! signature and the opaque blob have size limits, and anything OpenSSL
//! cannot read is an invalid signature, never a panic.

use mail_parser::{MessageParser, MimeHeaders, PartType};
use openssl::cms::CmsContentInfo;
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkcs7::{Pkcs7, Pkcs7Flags};
use openssl::stack::Stack;
use openssl::x509::store::{X509Store, X509StoreBuilder};
use openssl::x509::verify::X509VerifyParam;
use openssl::x509::{X509, X509NameRef, X509PurposeId, X509Ref, X509StoreContext};
use serde::Serialize;

mod digest;
pub use digest::{DigestRefusal, verify_digest};
mod revocation;
pub use revocation::{Crl, CrlSource, MAX_CRL_BYTES, MAX_URL_LEN as MAX_CRL_URL_LEN, RevocationSource, RevocationState, RevocationUnknown, SmimeRevocation, distribution_points};

#[cfg(test)]
mod tests;

/// The largest detached signature read (`smime.p7s`): a signature with a
/// long certificate chain is some kilobytes.
pub const MAX_SIGNATURE_BYTES: usize = 1024 * 1024;

/// The largest opaque signed or encrypted blob read: as large as a message
/// may be.
pub const MAX_OPAQUE_BYTES: usize = 64 * 1024 * 1024;

/// Signed or encrypted.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum SmimeKind {
    Signed,
    Encrypted,
}

/// What the signature check found, worst first.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "snake_case")]
pub enum SmimeVerdict {
    /// The signature does not match the message (changed on the way), or
    /// it could not be read.
    Invalid,
    /// The signature matches, but its certificate does not lead to a
    /// trusted root (self-signed, or a CA this server does not know).
    UnknownIssuer,
    /// The signature matches, but a certificate in its chain has expired
    /// (or is not valid yet).
    Expired,
    /// The signature matches and the certificate is trusted, but it is
    /// made out to another address than the message's From.
    AddressMismatch,
    /// Signed by the sender, unchanged, with a trusted certificate.
    Valid,
    /// Not checked: the message could not be read from the server, or the
    /// signature inside a decrypted message could not be checked without
    /// the message itself (no signed attributes, a digest the browser
    /// cannot make).
    NotChecked,
}

/// The certificate that signed the message, as the details show it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SmimeSigner {
    /// The subject, most specific first (`CN=Alice, O=Example Ltd, C=SE`).
    pub subject: String,
    /// The issuer, the same way.
    pub issuer: String,
    /// The addresses the certificate is made out to (rfc822Name, emailAddress), lower case.
    pub emails: Vec<String>,
    /// Valid from (Unix seconds).
    pub not_before: i64,
    /// Valid until (Unix seconds).
    pub not_after: i64,
    /// SHA-256 of the certificate, hex pairs separated by colons.
    pub fingerprint: String,
    /// Serial number, hex.
    pub serial: String,
}

/// A received message's S/MIME status (`MessageDetailResponse::smime_status`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SmimeStatus {
    pub kind: SmimeKind,
    /// For a signed message: what the check found. `None` when encrypted.
    pub verdict: Option<SmimeVerdict>,
    /// The signing certificate, when the signature carries it.
    pub signer: Option<SmimeSigner>,
    /// Signed as one opaque blob (`smime.p7m`) rather than as a readable
    /// part with a separate signature (`smime.p7s`).
    pub opaque: bool,
    /// Why a check failed, as OpenSSL says it (English), for the details.
    pub reason: Option<String>,
    /// When it was signed (Unix seconds), the time the certificates were
    /// judged at: the signature's own signingTime, or without one the Date
    /// header, when that falls within the certificate's validity and is not
    /// in the future. `None`: judged now.
    pub signed_at: Option<i64>,
    /// When a certificate of the chain expired (Unix seconds), for a
    /// signature made while it was still valid: the verdict holds, and the
    /// details say it has expired since.
    pub expired_on: Option<i64>,
    /// Whether the certificates were revoked, from the lists the signature
    /// carries and those the server fetched (`SMIME_CRL_FETCH`). `None`:
    /// not checked (no lists to check with, or a verdict the check would
    /// not change).
    pub revocation: Option<SmimeRevocation>,
    /// The signing certificate (DER), to keep for encrypting to its owner
    /// later. Never sent to the client.
    #[serde(skip)]
    pub signer_der: Option<Vec<u8>>,
    /// The signature's SMIMECapabilities attribute (DER): the ciphers the
    /// sender's program reads, kept with the certificate. Never sent.
    #[serde(skip)]
    pub capabilities: Option<Vec<u8>>,
}

/// What a message's top-level Content-Type says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `multipart/signed` with the PKCS#7 protocol.
    Detached,
    /// `application/pkcs7-mime; smime-type=signed-data`.
    Opaque,
    /// `application/pkcs7-mime; smime-type=enveloped-data` (or authEnveloped).
    Encrypted,
    /// `application/pkcs7-mime` without (or with an unknown) smime-type: the
    /// blob says what it is.
    Pkcs7Mime,
}

/// The roots Mozilla trusts for email (the email-protection trust bit in
/// NSS's certdata.txt), made by `roots/generate.py` from a pinned NSS
/// release. MPL 2.0, as certdata.txt.
pub const MOZILLA_EMAIL_ROOTS: &[u8] = include_bytes!("../roots/mozilla-email.pem");

/// The roots signatures are checked against. A store is made for each
/// check, at the time the message was signed (OpenSSL keeps the time in the
/// store); the system's roots are read from disk as the chain needs them.
pub struct TrustStore {
    system: bool,
    certs: Vec<X509>,
    /// The revocation lists fetched from distribution points, if the server fetches them.
    crls: Option<std::sync::Arc<dyn CrlSource>>,
}

impl TrustStore {
    /// The operating system's roots (OpenSSL's default paths, which follow
    /// `SSL_CERT_FILE` and `SSL_CERT_DIR`) and [`MOZILLA_EMAIL_ROOTS`]: the
    /// system's bundle holds the roots trusted for TLS, and some authorities
    /// that issue only mail certificates are trusted for email alone.
    pub fn system() -> Result<Self, String> {
        let certs = X509::stack_from_pem(MOZILLA_EMAIL_ROOTS).map_err(|e| e.to_string())?;
        let roots = Self { system: true, certs, crls: None };
        roots.store_at(None).map_err(|e| e.to_string())?;
        Ok(roots)
    }

    /// How many roots come with Rave (not counting the system's).
    pub fn bundled(&self) -> usize {
        if self.system { self.certs.len() } else { 0 }
    }

    /// Only these roots (PEM or DER certificates).
    pub fn from_certs(certs: &[&[u8]]) -> Result<Self, String> {
        let certs = certs
            .iter()
            .map(|c| X509::from_pem(c).or_else(|_| X509::from_der(c)).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { system: false, certs, crls: None })
    }

    /// The same roots, with revocation checked against `crls` too (and the
    /// lists signatures carry, which are checked anyway).
    pub fn with_crls(mut self, crls: std::sync::Arc<dyn CrlSource>) -> Self {
        self.crls = Some(crls);
        self
    }

    /// A store for S/MIME signing that judges dates at `time` (now: `None`).
    fn store_at(&self, time: Option<i64>) -> Result<X509Store, openssl::error::ErrorStack> {
        let mut b = X509StoreBuilder::new()?;
        if self.system {
            b.set_default_paths()?;
        }
        for c in &self.certs {
            b.add_cert(c.clone())?;
        }
        b.set_purpose(X509PurposeId::SMIME_SIGN)?;
        if let Some(t) = time {
            let mut param = X509VerifyParam::new()?;
            param.set_purpose(X509PurposeId::SMIME_SIGN)?;
            // time_t is i64 on the platforms Rave builds for.
            #[allow(clippy::unnecessary_cast)]
            param.set_time(t as libc::time_t);
            b.set_param(&param)?;
        }
        Ok(b.build())
    }
}

/// The shape of a message from its top-level Content-Type, `None` when it
/// is not S/MIME. Takes a whole message or only its header.
pub fn shape(raw: &[u8]) -> Option<Shape> {
    let parsed = MessageParser::default().parse_headers(raw)?;
    shape_of(parsed.content_type()?)
}

/// [`shape`] of a header block as the cache keeps it (no blank line after).
pub fn shape_of_headers(raw_headers: &str) -> Option<Shape> {
    let raw = format!("{}\r\n\r\n", raw_headers.trim_end());
    shape(raw.as_bytes())
}

fn shape_of(ct: &mail_parser::ContentType<'_>) -> Option<Shape> {
    let ctype = ct.ctype().to_ascii_lowercase();
    let sub = ct.subtype().unwrap_or("").to_ascii_lowercase();
    match (ctype.as_str(), sub.as_str()) {
        ("multipart", "signed") => {
            let protocol = ct.attribute("protocol").unwrap_or("").to_ascii_lowercase();
            matches!(protocol.as_str(), "application/pkcs7-signature" | "application/x-pkcs7-signature")
                .then_some(Shape::Detached)
        }
        ("application", "pkcs7-mime" | "x-pkcs7-mime") => {
            let kind = ct.attribute("smime-type").unwrap_or("").to_ascii_lowercase();
            Some(match kind.as_str() {
                "signed-data" => Shape::Opaque,
                "enveloped-data" | "authenveloped-data" => Shape::Encrypted,
                // certs-only carries certificates, nothing to show or check.
                "certs-only" => return None,
                _ => Shape::Pkcs7Mime,
            })
        }
        _ => None,
    }
}

/// The pieces of a signed message to check.
struct Signed<'a> {
    /// The PKCS#7 signed-data (DER or BER).
    p7: Vec<u8>,
    /// The bytes signed, for a detached signature: the first part of the
    /// multipart/signed, its header included.
    content: Option<&'a [u8]>,
    /// A multipart/signed with more than its two parts: what lies beside
    /// the signed part is not covered by the signature.
    outside: bool,
}

enum Found<'a> {
    Signed(Signed<'a>),
    Encrypted,
}

/// What the message is, with the pieces to check. `Err` for an S/MIME
/// message whose pieces could not be found.
fn find(raw: &[u8]) -> Option<Result<Found<'_>, String>> {
    let parsed = MessageParser::default().parse(raw)?;
    let shape = shape_of(parsed.content_type()?)?;
    Some(match shape {
        Shape::Detached => detached_parts(&parsed, raw).map(Found::Signed),
        Shape::Encrypted => Ok(Found::Encrypted),
        Shape::Opaque | Shape::Pkcs7Mime => {
            let blob = parsed.parts.first().map(|p| p.contents()).unwrap_or_default();
            if blob.len() > MAX_OPAQUE_BYTES {
                return Some(Err("too large".into()));
            }
            match Pkcs7::from_der(blob) {
                Ok(p7) if p7.signed().is_some() => Ok(Found::Signed(Signed { p7: blob.to_vec(), content: None, outside: false })),
                Ok(p7) if p7.type_().is_some_and(|t| t.nid() == Nid::PKCS7_ENVELOPED) => Ok(Found::Encrypted),
                // authEnveloped-data (AES-GCM) is not PKCS#7: the header said so.
                _ if shape == Shape::Encrypted => Ok(Found::Encrypted),
                Ok(_) => return None,
                Err(_) if shape == Shape::Pkcs7Mime => return None,
                Err(e) => Err(first_reason(&e)),
            }
        }
    })
}

/// The signed part (raw, header included) and the signature of a
/// multipart/signed message.
fn detached_parts<'a>(parsed: &mail_parser::Message<'_>, raw: &'a [u8]) -> Result<Signed<'a>, String> {
    let PartType::Multipart(children) = &parsed.parts.first().ok_or("no parts")?.body else {
        return Err("not multipart".into());
    };
    let (Some(&first), Some(&second)) = (children.first(), children.get(1)) else {
        return Err("no signature part".into());
    };
    let signed = parsed.parts.get(first as usize).ok_or("no signed part")?;
    let signature = parsed.parts.get(second as usize).ok_or("no signature part")?;
    let content = raw.get(signed.offset_header as usize..signed.offset_end as usize).ok_or("bad offsets")?;
    let p7 = signature.contents();
    if p7.len() > MAX_SIGNATURE_BYTES {
        return Err("signature too large".into());
    }
    Ok(Signed { p7: p7.to_vec(), content: Some(content), outside: children.len() > 2 })
}

/// The signed part of a multipart/signed S/MIME message (raw, its header
/// included): what the reader shows of it, its text and its files. Parts
/// beside it are not covered by the signature and are not shown; the
/// signature part is child 1 ([`signature_part`]). `None` when `raw` is not
/// detached-signed S/MIME or has no such part.
pub fn signed_part(raw: &[u8]) -> Option<&[u8]> {
    if shape(raw)? != Shape::Detached {
        return None;
    }
    let parsed = MessageParser::default().parse(raw)?;
    let PartType::Multipart(children) = &parsed.parts.first()?.body else { return None };
    // Without a second part there is no signature: shown as it came.
    children.get(1)?;
    let part = parsed.parts.get(*children.first()? as usize)?;
    raw.get(part.offset_header as usize..part.offset_end as usize)
}

/// The signature part of a multipart/signed S/MIME message (raw, its
/// header included), child 1 of the top level, when it is
/// `application/(x-)pkcs7-signature`. `None` otherwise.
pub fn signature_part(raw: &[u8]) -> Option<&[u8]> {
    if shape(raw)? != Shape::Detached {
        return None;
    }
    let parsed = MessageParser::default().parse(raw)?;
    let PartType::Multipart(children) = &parsed.parts.first()?.body else { return None };
    let part = parsed.parts.get(*children.get(1)? as usize)?;
    let ct = part.content_type()?;
    let sub = ct.subtype().unwrap_or("");
    let is_signature = ct.ctype().eq_ignore_ascii_case("application")
        && (sub.eq_ignore_ascii_case("pkcs7-signature") || sub.eq_ignore_ascii_case("x-pkcs7-signature"));
    if !is_signature {
        return None;
    }
    raw.get(part.offset_header as usize..part.offset_end as usize)
}

/// A signature over only some of the message ([`Signed::outside`]): never
/// valid, whatever the signed part's check found. The certificate's
/// details stay; it is not kept for later.
fn outside_signature(mut status: SmimeStatus) -> SmimeStatus {
    status.verdict = Some(SmimeVerdict::Invalid);
    status.reason = Some("the message has parts outside the signature".into());
    status.signed_at = None;
    status.expired_on = None;
    status.revocation = None;
    status.signer_der = None;
    status.capabilities = None;
    status
}

/// The S/MIME status of a whole message (`raw`, as the server has it) sent
/// from `from`, checked against `roots` now. `None` when it is not S/MIME.
pub fn verify(raw: &[u8], from: &str, roots: &TrustStore) -> Option<SmimeStatus> {
    let opaque = matches!(shape(raw), Some(Shape::Opaque | Shape::Pkcs7Mime));
    Some(match find(raw)? {
        Ok(Found::Encrypted) => encrypted(),
        Ok(Found::Signed(s)) => {
            let status = check(&s, from, roots, opaque, date_header(raw), now());
            if s.outside { outside_signature(status) } else { status }
        }
        Err(reason) => SmimeStatus {
            kind: SmimeKind::Signed,
            verdict: Some(SmimeVerdict::Invalid),
            signer: None,
            opaque,
            reason: Some(reason),
            signed_at: None,
            expired_on: None,
            revocation: None,
            signer_der: None,
            capabilities: None,
        },
    })
}

/// The message's Date header (Unix seconds).
fn date_header(raw: &[u8]) -> Option<i64> {
    let parsed = MessageParser::default().parse_headers(raw)?;
    parsed.date().filter(|d| d.is_valid()).map(|d| d.to_timestamp())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The status of an encrypted message: nothing to check here.
pub fn encrypted() -> SmimeStatus {
    SmimeStatus { kind: SmimeKind::Encrypted, verdict: None, signer: None, opaque: true, reason: None, signed_at: None, expired_on: None, revocation: None, signer_der: None, capabilities: None }
}

/// The status of a signed message that could not be read to check it.
pub fn not_checked(shape: Shape) -> SmimeStatus {
    if shape == Shape::Encrypted {
        return encrypted();
    }
    SmimeStatus {
        kind: SmimeKind::Signed,
        verdict: Some(SmimeVerdict::NotChecked),
        signer: None,
        opaque: shape != Shape::Detached,
        reason: None,
        signed_at: None,
        expired_on: None,
        revocation: None,
        signer_der: None,
        capabilities: None,
    }
}

/// An invalid signature, with its certificate's details when known.
fn invalid_status(reason: String, signer: Option<&X509Ref>, opaque: bool) -> SmimeStatus {
    SmimeStatus {
        kind: SmimeKind::Signed,
        verdict: Some(SmimeVerdict::Invalid),
        signer: signer.and_then(signer_details),
        opaque,
        reason: Some(reason),
        signed_at: None,
        expired_on: None,
        revocation: None,
        signer_der: None,
        capabilities: None,
    }
}

/// A signature that matches what was signed, to be judged by its
/// certificates ([`judge`]).
struct Matched {
    signer: X509,
    /// The certificates the signature carries.
    chain: Vec<X509>,
    /// Its signingTime attribute (Unix seconds).
    signing_time: Option<i64>,
    /// Its SMIMECapabilities attribute (DER).
    capabilities: Option<Vec<u8>>,
    /// The revocation lists it carries.
    crls: Vec<Crl>,
}

/// Checks a signature: `date` is the message's Date header, `now` the time.
fn check(s: &Signed<'_>, from: &str, roots: &TrustStore, opaque: bool, date: Option<i64>, now: i64) -> SmimeStatus {
    let invalid = |reason: String, signer: Option<&X509Ref>| invalid_status(reason, signer, opaque);
    let p7 = match Pkcs7::from_der(&s.p7) {
        Ok(p) => p,
        Err(e) => return invalid(first_reason(&e), None),
    };
    let Ok(none) = Stack::<X509>::new() else { return invalid("out of memory".into(), None) };
    let signer = match p7.signers(&none, Pkcs7Flags::empty()) {
        Ok(list) => match list.get(0) {
            Some(c) => c.to_owned(),
            None => return invalid("no signer".into(), None),
        },
        Err(e) => return invalid(first_reason(&e), None),
    };

    // The signature over the bytes, the chain apart (to tell why it fails).
    let Ok(empty) = X509StoreBuilder::new().map(X509StoreBuilder::build) else {
        return invalid("out of memory".into(), None);
    };
    let flags = Pkcs7Flags::NOVERIFY | Pkcs7Flags::BINARY;
    let matches = match s.content {
        Some(content) => p7.verify(&none, &empty, Some(content), None, flags).or_else(|e| {
            // Stored with bare LF line ends: signed in canonical form (CRLF).
            let canonical = crlf(content);
            if canonical.as_slice() == content { Err(e) } else { p7.verify(&none, &empty, Some(&canonical), None, flags) }
        }),
        None => p7.verify(&none, &empty, None, None, flags),
    };
    if let Err(e) = matches {
        return invalid(first_reason(&e), Some(&*signer));
    }
    let chain = p7.signed().and_then(|s| s.certificates()).map(|c| c.iter().map(ToOwned::to_owned).collect::<Vec<_>>()).unwrap_or_default();
    let matched = Matched { signer, chain, signing_time: signing_time(&p7), capabilities: capabilities(&p7), crls: revocation::embedded_pkcs7(&p7) };
    judge(matched, from, roots, opaque, date, now)
}

/// The verdict on a signature that matches: its signer's certificate
/// chained to the roots at the time it was signed, and made out to `from`.
fn judge(m: Matched, from: &str, roots: &TrustStore, opaque: bool, date: Option<i64>, now: i64) -> SmimeStatus {
    let Matched { signer, chain, signing_time, capabilities, crls } = m;
    let signed_at = judged_at(&signer, signing_time, date, now);
    // Judged at `now` when not at the signing time: the same clock as the
    // expiry note's below.
    let store = match roots.store_at(Some(signed_at.unwrap_or(now))) {
        Ok(store) => store,
        Err(e) => return invalid_status(first_reason(&e), Some(&*signer), opaque),
    };
    let (mut verdict, mut reason, expires, verified) = match chain_result(&signer, &chain, &store) {
        Ok((expires, verified)) if !made_out_to(&signer, from) => (SmimeVerdict::AddressMismatch, None, expires, verified),
        Ok((expires, verified)) => (SmimeVerdict::Valid, None, expires, verified),
        Err((code, text)) => (chain_verdict(code), Some(text), None, Vec::new()),
    };
    // Revocation now, whenever it was signed (`revocation`): only for a
    // chain that holds, whose issuers' keys check the lists.
    let revocation = revocation::check(&verified, &crls, roots.crls.as_deref(), now);
    let revoked = revocation.as_ref().is_some_and(|r| r.state == RevocationState::Revoked);
    if revoked {
        verdict = SmimeVerdict::Invalid;
        let issuer = revocation.as_ref().is_some_and(|r| r.issuer_revoked);
        reason = Some(if issuer { "issuer certificate revoked" } else { "certificate revoked" }.into());
    }
    SmimeStatus {
        kind: SmimeKind::Signed,
        verdict: Some(verdict),
        signer: signer_details(&signer),
        opaque,
        reason,
        signed_at,
        // Valid when signed, expired since.
        expired_on: expires.filter(|&t| t < now && !revoked),
        revocation,
        // A revoked certificate is not kept, nor what it signed with.
        signer_der: if revoked { None } else { signer.to_der().ok() },
        capabilities: if revoked { None } else { capabilities },
    }
}

/// How far ahead of the server's clock a signing time or Date may be: the
/// sender's clock may run a little fast.
pub const CLOCK_SKEW_SECS: i64 = 3600;

/// When the certificates of a signature are judged, as other mail programs
/// do (`None`: now). A time is plausible when it falls within the signing
/// certificate's validity and is not later than now (give or take
/// [`CLOCK_SKEW_SECS`]).
///
/// - With a signingTime (covered by the signature): that time when it is
///   plausible, else now. A signing time before the certificate was issued,
///   after it expired or in the future is a wrong clock, or an expired
///   certificate passed off as valid; the Date header (which anyone on the
///   way can change) does not stand in for it.
/// - Without one: the message's Date when it is plausible, else now.
fn judged_at(signer: &X509Ref, signing_time: Option<i64>, date: Option<i64>, now: i64) -> Option<i64> {
    let (Some(from), Some(until)) = (unix(signer.not_before()), unix(signer.not_after())) else { return None };
    let plausible = |t: &i64| (from..=until).contains(t) && *t <= now.saturating_add(CLOCK_SKEW_SECS);
    match signing_time {
        Some(t) => Some(t).filter(plausible),
        None => date.filter(plausible),
    }
}

/// The first signer's signed attribute `nid`, when it has one of a type in
/// `ty`: its value, which lives as long as `p7`. Signed attributes are
/// covered by the signature.
fn signed_attribute(p7: &Pkcs7, nid: libc::c_int, ty: &[libc::c_int]) -> Option<*mut openssl_sys::ASN1_STRING> {
    use foreign_types::ForeignType;
    use openssl_sys as ffi;
    // SAFETY: the pointers come from OpenSSL and live as long as `p7`; each
    // is checked for null before use, and the attribute's type is checked
    // before its value is read as a string of that type.
    unsafe {
        let infos = ffi::PKCS7_get_signer_info(p7.as_ptr());
        if infos.is_null() || ffi::OPENSSL_sk_num(infos.cast()) < 1 {
            return None;
        }
        let info = ffi::OPENSSL_sk_value(infos.cast(), 0).cast::<ffi::PKCS7_SIGNER_INFO>();
        if info.is_null() {
            return None;
        }
        let attr = ffi::PKCS7_get_signed_attribute(info, nid);
        if attr.is_null() || !ty.contains(&(*attr).type_) {
            return None;
        }
        let value = (*attr).value.asn1_string;
        (!value.is_null()).then_some(value)
    }
}

/// The first signer's signingTime attribute (Unix seconds), when it has one.
fn signing_time(p7: &Pkcs7) -> Option<i64> {
    use foreign_types::ForeignTypeRef;
    use openssl_sys as ffi;
    // SAFETY: a UTCTime or GeneralizedTime attribute holds an ASN1_TIME.
    unsafe {
        let time = signed_attribute(p7, ffi::NID_pkcs9_signingTime, &[ffi::V_ASN1_UTCTIME, ffi::V_ASN1_GENERALIZEDTIME])?;
        unix(openssl::asn1::Asn1TimeRef::from_ptr(time.cast::<ffi::ASN1_TIME>()))
    }
}

/// The largest SMIMECapabilities attribute kept: a list of some ciphers.
const MAX_CAPABILITIES_BYTES: usize = 4096;

/// The first signer's SMIMECapabilities attribute (RFC 8551 2.5.2), the
/// DER of its SEQUENCE, when it has one.
fn capabilities(p7: &Pkcs7) -> Option<Vec<u8>> {
    use openssl_sys as ffi;
    // SAFETY: a SEQUENCE attribute value is an ASN1_STRING holding the DER
    // of the whole sequence; its data is read for its own length only.
    unsafe {
        let seq = signed_attribute(p7, ffi::NID_SMIMECapabilities, &[ffi::V_ASN1_SEQUENCE])?;
        let len = usize::try_from(ffi::ASN1_STRING_length(seq)).ok().filter(|&l| l > 0 && l <= MAX_CAPABILITIES_BYTES)?;
        let data = ffi::ASN1_STRING_get0_data(seq);
        (!data.is_null()).then(|| std::slice::from_raw_parts(data, len).to_vec())
    }
}

/// The signer's chain checked against the roots (S/MIME signing purpose,
/// dates at the store's time): when the first certificate of the chain
/// expires and the chain built (the signer first, the trust anchor last),
/// or the OpenSSL error code and text when it fails.
fn chain_result(signer: &X509Ref, chain: &[X509], store: &X509Store) -> Result<(Option<i64>, Vec<X509>), (i32, String)> {
    let fail = |e: openssl::error::ErrorStack| (-1, first_reason(&e));
    let mut untrusted = Stack::<X509>::new().map_err(fail)?;
    for c in chain {
        untrusted.push(c.clone()).map_err(fail)?;
    }
    let mut ctx = X509StoreContext::new().map_err(fail)?;
    ctx.init(store, signer, &untrusted, |c| {
        let ok = c.verify_cert()?;
        let expires = || c.chain().and_then(|chain| chain.iter().filter_map(|cert| unix(cert.not_after())).min());
        let built = || c.chain().map(|chain| chain.iter().map(ToOwned::to_owned).collect()).unwrap_or_default();
        Ok(if ok { Ok((expires(), built())) } else { Err((c.error().as_raw(), c.error().error_string().to_string())) })
    })
    .map_err(fail)?
}

// X509_V_ERR_* (x509_vfy.h), stable across OpenSSL versions.
const CERT_NOT_YET_VALID: i32 = 9;
const CERT_HAS_EXPIRED: i32 = 10;
const UNABLE_TO_GET_ISSUER_CERT: i32 = 2;
const DEPTH_ZERO_SELF_SIGNED_CERT: i32 = 18;
const SELF_SIGNED_CERT_IN_CHAIN: i32 = 19;
const UNABLE_TO_GET_ISSUER_CERT_LOCALLY: i32 = 20;
const UNABLE_TO_VERIFY_LEAF_SIGNATURE: i32 = 21;

fn chain_verdict(code: i32) -> SmimeVerdict {
    match code {
        CERT_NOT_YET_VALID | CERT_HAS_EXPIRED => SmimeVerdict::Expired,
        UNABLE_TO_GET_ISSUER_CERT
        | DEPTH_ZERO_SELF_SIGNED_CERT
        | SELF_SIGNED_CERT_IN_CHAIN
        | UNABLE_TO_GET_ISSUER_CERT_LOCALLY
        | UNABLE_TO_VERIFY_LEAF_SIGNATURE => SmimeVerdict::UnknownIssuer,
        // A broken certificate, a wrong purpose, a bad signature in the chain.
        _ => SmimeVerdict::Invalid,
    }
}

/// Whether the certificate is made out to `from` (case ignored).
fn made_out_to(cert: &X509Ref, from: &str) -> bool {
    let from = from.trim().to_ascii_lowercase();
    !from.is_empty() && cert_emails(cert).contains(&from)
}

/// The addresses in a certificate: rfc822Name alternative names, then the
/// subject's emailAddress, lower case, without repeats.
fn cert_emails(cert: &X509Ref) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |e: &str| {
        let e = e.trim().to_ascii_lowercase();
        if !e.is_empty() && !out.contains(&e) {
            out.push(e);
        }
    };
    if let Some(names) = cert.subject_alt_names() {
        for n in &names {
            if let Some(e) = n.email() {
                add(e);
            }
        }
    }
    for entry in cert.subject_name().entries_by_nid(Nid::PKCS9_EMAILADDRESS) {
        if let Ok(e) = entry.data().to_string() {
            add(&e);
        }
    }
    out
}

/// What a certificate (DER) says, as the details show it: `None` when it
/// cannot be read.
pub fn certificate(der: &[u8]) -> Option<SmimeSigner> {
    let cert = X509::from_der(der).ok()?;
    signer_details(&cert)
}

fn signer_details(cert: &X509Ref) -> Option<SmimeSigner> {
    let fingerprint = cert.digest(MessageDigest::sha256()).ok()?.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    Some(SmimeSigner {
        subject: name_text(cert.subject_name()),
        issuer: name_text(cert.issuer_name()),
        emails: cert_emails(cert),
        not_before: unix(cert.not_before()).unwrap_or_default(),
        not_after: unix(cert.not_after()).unwrap_or_default(),
        fingerprint,
        serial: cert.serial_number().to_bn().ok().and_then(|n| n.to_hex_str().ok()).map(|s| s.to_string()).unwrap_or_default(),
    })
}

/// A distinguished name as `CN=…, O=…, C=…` (most specific first).
fn name_text(name: &X509NameRef) -> String {
    let mut parts: Vec<String> = name
        .entries()
        .map(|e| {
            let key = e.object().nid().short_name().unwrap_or("?");
            let value = e.data().to_string().unwrap_or_default();
            format!("{key}={value}")
        })
        .collect();
    parts.reverse();
    parts.join(", ")
}

fn unix(t: &openssl::asn1::Asn1TimeRef) -> Option<i64> {
    let epoch = openssl::asn1::Asn1Time::from_unix(0).ok()?;
    let d = epoch.diff(t).ok()?;
    Some(i64::from(d.days) * 86_400 + i64::from(d.secs))
}

/// `data` with every bare LF made CRLF.
fn crlf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 32);
    let mut prev = 0u8;
    for &b in data {
        if b == b'\n' && prev != b'\r' {
            out.push(b'\r');
        }
        out.push(b);
        prev = b;
    }
    out
}

fn first_reason(e: &openssl::error::ErrorStack) -> String {
    e.errors().first().and_then(|e| e.reason()).unwrap_or("unreadable").to_string()
}

/// The content of an opaque signed message (the MIME entity inside
/// `smime.p7m`), whether or not its signature holds: shown as the message,
/// with the check's result above it. `None` when `raw` is not opaque signed
/// S/MIME or the content can't be read.
pub fn opaque_content(raw: &[u8]) -> Option<Vec<u8>> {
    if !matches!(shape(raw), Some(Shape::Opaque | Shape::Pkcs7Mime)) {
        return None;
    }
    let Some(Ok(Found::Signed(s))) = find(raw) else { return None };
    let p7 = Pkcs7::from_der(&s.p7).ok()?;
    let none = Stack::<X509>::new().ok()?;
    let empty = X509StoreBuilder::new().ok()?.build();
    let mut out = Vec::new();
    p7.verify(&none, &empty, None, Some(&mut out), Pkcs7Flags::NOVERIFY | Pkcs7Flags::NOSIGS).ok()?;
    (!out.is_empty()).then_some(out)
}

/// The enveloped-data (or authEnveloped-data) of an encrypted message, for
/// the browser to decrypt with the user's key: read as OpenSSL reads it (BER
/// with indefinite lengths too) and written out again as DER, which the
/// browser's reader takes more surely. `Err` when `raw` is not encrypted
/// S/MIME or the blob cannot be read.
pub fn envelope(raw: &[u8]) -> Result<Vec<u8>, String> {
    match find(raw) {
        Some(Ok(Found::Encrypted)) => {}
        Some(Err(e)) => return Err(e),
        _ => return Err("not an encrypted S/MIME message".into()),
    }
    let parsed = MessageParser::default().parse(raw).ok_or("unreadable message")?;
    let blob = parsed.parts.first().map(|p| p.contents()).unwrap_or_default();
    if blob.len() > MAX_OPAQUE_BYTES {
        return Err("too large".into());
    }
    let cms = CmsContentInfo::from_der(blob).map_err(|e| first_reason(&e))?;
    cms.to_der().map_err(|e| first_reason(&e))
}
