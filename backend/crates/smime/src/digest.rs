//! The signature inside a message the browser decrypted, checked without
//! the message: the browser sends the signature (CMS signed-data without its
//! content, the detached form) and the digest of what was signed, made with
//! the digest algorithm the signature names. The server never sees the
//! decrypted text.
//!
//! Each signer's signature over its signed attributes is checked, its
//! messageDigest attribute compared with the digest sent, and the signer's
//! certificate judged as for any other signature ([`judge`]: chained to the
//! roots at the time it was signed, made out to From). A signature without
//! signed attributes signs the content itself, which the server does not
//! have: not checked. The digest is the browser's word for what it shows; a
//! client that lies about it lies only to its own user.

use super::*;
use foreign_types::{ForeignType, ForeignTypeRef};
use openssl::asn1::Asn1Object;
use openssl_sys as ffi;

/// Why a signature was refused outright (the request is wrong, not the
/// signature).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestRefusal {
    /// The signature carries its content: it is to come without it.
    Attached,
    /// Larger than [`MAX_SIGNATURE_BYTES`].
    TooLarge,
}

/// The digest algorithms a signature is checked with: SHA-1 (older mail
/// still signs with it) and SHA-2.
const DIGESTS: &[Nid] = &[Nid::SHA1, Nid::SHA224, Nid::SHA256, Nid::SHA384, Nid::SHA512];

#[allow(non_camel_case_types)]
enum CMS_SignerInfo {}

// CMS functions the openssl crate does not bind (OpenSSL 1.1 and 3).
unsafe extern "C" {
    fn CMS_get0_type(cms: *const ffi::CMS_ContentInfo) -> *const ffi::ASN1_OBJECT;
    fn CMS_is_detached(cms: *mut ffi::CMS_ContentInfo) -> libc::c_int;
    fn CMS_get0_SignerInfos(cms: *mut ffi::CMS_ContentInfo) -> *mut ffi::OPENSSL_STACK;
    fn CMS_get1_certs(cms: *mut ffi::CMS_ContentInfo) -> *mut ffi::stack_st_X509;
    fn CMS_get1_crls(cms: *mut ffi::CMS_ContentInfo) -> *mut ffi::stack_st_X509_CRL;
    fn CMS_set1_signers_certs(cms: *mut ffi::CMS_ContentInfo, certs: *mut ffi::stack_st_X509, flags: libc::c_uint) -> libc::c_int;
    fn CMS_SignerInfo_get0_algs(
        si: *mut CMS_SignerInfo,
        pk: *mut *mut ffi::EVP_PKEY,
        signer: *mut *mut ffi::X509,
        pdig: *mut *mut ffi::X509_ALGOR,
        psig: *mut *mut ffi::X509_ALGOR,
    );
    fn CMS_SignerInfo_verify(si: *mut CMS_SignerInfo) -> libc::c_int;
    fn CMS_signed_get_attr_count(si: *const CMS_SignerInfo) -> libc::c_int;
    fn CMS_signed_get_attr_by_NID(si: *const CMS_SignerInfo, nid: libc::c_int, lastpos: libc::c_int) -> libc::c_int;
    fn CMS_signed_get_attr(si: *const CMS_SignerInfo, loc: libc::c_int) -> *mut ffi::X509_ATTRIBUTE;
}

/// The S/MIME status of a signature over content the browser has: `p7` the
/// signed-data without its content (DER or BER), `algorithm` the digest
/// algorithm's OID (dotted), `digest` the content's digest with it, `from`
/// the message's From and `date` its Date. As [`verify`] for the outer
/// signature, but the content's digest stands for the content.
pub fn verify_digest(
    p7: &[u8],
    algorithm: &str,
    digest: &[u8],
    from: &str,
    roots: &TrustStore,
    opaque: bool,
    date: Option<i64>,
) -> Result<SmimeStatus, DigestRefusal> {
    verify_digest_at(p7, algorithm, digest, from, roots, opaque, date, now())
}

enum Failed {
    Attached,
    Invalid(String, Option<X509>),
    NotChecked(String),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_digest_at(
    p7: &[u8],
    algorithm: &str,
    digest: &[u8],
    from: &str,
    roots: &TrustStore,
    opaque: bool,
    date: Option<i64>,
    now: i64,
) -> Result<SmimeStatus, DigestRefusal> {
    if p7.len() > MAX_SIGNATURE_BYTES {
        return Err(DigestRefusal::TooLarge);
    }
    let found = matched(p7, algorithm, digest);
    // Whatever OpenSSL queued on the way is not for the next caller.
    let _ = openssl::error::ErrorStack::get();
    match found {
        Ok(m) => Ok(judge(m, from, roots, opaque, date, now)),
        Err(Failed::Attached) => Err(DigestRefusal::Attached),
        Err(Failed::Invalid(reason, signer)) => Ok(invalid_status(reason, signer.as_deref(), opaque)),
        Err(Failed::NotChecked(reason)) => Ok(SmimeStatus { reason: Some(reason), ..not_checked(if opaque { Shape::Opaque } else { Shape::Detached }) }),
    }
}

/// The reason OpenSSL gives for its last failure (and its error queue emptied).
fn openssl_reason(fallback: &str) -> String {
    let e = openssl::error::ErrorStack::get();
    e.errors().first().and_then(|e| e.reason()).unwrap_or(fallback).to_string()
}

/// The signature checked against the digest: the first signer's certificate
/// and attributes when every signer's signature holds.
fn matched(p7: &[u8], algorithm: &str, digest: &[u8]) -> Result<Matched, Failed> {
    let cms = CmsContentInfo::from_der(p7).map_err(|e| Failed::Invalid(first_reason(&e), None))?;
    let wanted = Asn1Object::from_str(algorithm).map(|o| o.nid()).map_err(|_| Failed::NotChecked("unknown digest algorithm".into()))?;
    if !DIGESTS.contains(&wanted) {
        return Err(Failed::NotChecked("unsupported digest algorithm".into()));
    }
    let size = MessageDigest::from_nid(wanted).map(|m| m.size()).ok_or_else(|| Failed::NotChecked("unsupported digest algorithm".into()))?;
    if digest.len() != size {
        return Err(Failed::NotChecked("digest of the wrong length".into()));
    }
    // SAFETY: every pointer comes from OpenSSL and lives as long as `cms`
    // (the signer infos and their certificates are its own); each is checked
    // for null before use, the certificates' stack (get1: ours) is owned by
    // a `Stack` that frees it, and an attribute's value is read as a string
    // only after its type is checked.
    unsafe {
        let ptr = cms.as_ptr();
        let ty = CMS_get0_type(ptr);
        if ty.is_null() || ffi::OBJ_obj2nid(ty) != ffi::NID_pkcs7_signed {
            return Err(Failed::Invalid("not signed-data".into(), None));
        }
        match CMS_is_detached(ptr) {
            1 => {}
            0 => return Err(Failed::Attached),
            _ => return Err(Failed::Invalid(openssl_reason("not signed-data"), None)),
        }
        let infos = CMS_get0_SignerInfos(ptr);
        let count = if infos.is_null() { 0 } else { ffi::OPENSSL_sk_num(infos.cast_const()) };
        if count < 1 {
            return Err(Failed::Invalid(openssl_reason("no signers"), None));
        }
        let certs = CMS_get1_certs(ptr);
        let chain: Vec<X509> = if certs.is_null() { Vec::new() } else { Stack::<X509>::from_ptr(certs).iter().map(ToOwned::to_owned).collect() };
        // The revocation lists it carries (get1: the stack and its lists are ours).
        let owned = CMS_get1_crls(ptr);
        let crls = crate::revocation::copies(owned);
        crate::revocation::free_crls(owned);
        // Each signer's certificate from those the signature carries.
        if CMS_set1_signers_certs(ptr, std::ptr::null_mut(), 0) < 0 {
            return Err(Failed::Invalid(openssl_reason("signer certificate not found"), None));
        }
        let mut first: Option<Matched> = None;
        for i in 0..count {
            let si = ffi::OPENSSL_sk_value(infos.cast_const(), i).cast::<CMS_SignerInfo>();
            if si.is_null() {
                return Err(Failed::Invalid("no signer".into(), None));
            }
            let (mut signer, mut dig) = (std::ptr::null_mut(), std::ptr::null_mut());
            CMS_SignerInfo_get0_algs(si, std::ptr::null_mut(), &mut signer, &mut dig, std::ptr::null_mut());
            if signer.is_null() {
                let _ = openssl::error::ErrorStack::get();
                return Err(Failed::Invalid("signer certificate not found".into(), None));
            }
            let signer = X509Ref::from_ptr(signer).to_owned();
            if algorithm_nid(dig) != Some(wanted) {
                return Err(Failed::NotChecked("the signers use another digest algorithm".into()));
            }
            if CMS_signed_get_attr_count(si) <= 0 {
                return Err(Failed::NotChecked("signed without signed attributes".into()));
            }
            if CMS_SignerInfo_verify(si) != 1 {
                return Err(Failed::Invalid(openssl_reason("signature failure"), Some(signer)));
            }
            let signed_digest = attribute(si, ffi::NID_pkcs9_messageDigest, &[ffi::V_ASN1_OCTET_STRING]).and_then(|s| string_bytes(s, size));
            if signed_digest.as_deref() != Some(digest) {
                // OpenSSL's words when the content does not match.
                return Err(Failed::Invalid("digest failure".into(), Some(signer)));
            }
            if first.is_none() {
                let signing_time = attribute(si, ffi::NID_pkcs9_signingTime, &[ffi::V_ASN1_UTCTIME, ffi::V_ASN1_GENERALIZEDTIME])
                    .and_then(|t| unix(openssl::asn1::Asn1TimeRef::from_ptr(t.cast::<ffi::ASN1_TIME>())));
                let capabilities = attribute(si, ffi::NID_SMIMECapabilities, &[ffi::V_ASN1_SEQUENCE]).and_then(|s| string_bytes(s, MAX_CAPABILITIES_BYTES));
                first = Some(Matched { signer, chain: chain.clone(), signing_time, capabilities, crls: Vec::new() });
            }
        }
        first.map(|m| Matched { crls, ..m }).ok_or_else(|| Failed::Invalid("no signer".into(), None))
    }
}

/// The NID of an algorithm identifier.
///
/// # Safety
/// `alg` is null or a valid `X509_ALGOR`.
unsafe fn algorithm_nid(alg: *mut ffi::X509_ALGOR) -> Option<Nid> {
    if alg.is_null() {
        return None;
    }
    let mut obj: *const ffi::ASN1_OBJECT = std::ptr::null();
    // SAFETY: `alg` is valid (above); the object stays the algorithm's.
    unsafe {
        ffi::X509_ALGOR_get0(&mut obj, std::ptr::null_mut(), std::ptr::null_mut(), alg.cast_const());
        (!obj.is_null()).then(|| Nid::from_raw(ffi::OBJ_obj2nid(obj)))
    }
}

/// The signer's signed attribute `nid` (its first value), when it has one of
/// a type in `ty`.
///
/// # Safety
/// `si` is a valid signer info; the value lives as long as it.
unsafe fn attribute(si: *mut CMS_SignerInfo, nid: libc::c_int, ty: &[libc::c_int]) -> Option<*mut ffi::ASN1_STRING> {
    // SAFETY: as the function's; each pointer is checked for null.
    unsafe {
        let at = CMS_signed_get_attr_by_NID(si, nid, -1);
        if at < 0 {
            return None;
        }
        let attr = CMS_signed_get_attr(si, at);
        if attr.is_null() {
            return None;
        }
        let value = ffi::X509_ATTRIBUTE_get0_type(attr, 0);
        if value.is_null() || !ty.contains(&(*value).type_) {
            return None;
        }
        let s = (*value).value.asn1_string;
        (!s.is_null()).then_some(s)
    }
}

/// The bytes of a string of at most `max` bytes.
///
/// # Safety
/// `s` is a valid `ASN1_STRING`.
unsafe fn string_bytes(s: *mut ffi::ASN1_STRING, max: usize) -> Option<Vec<u8>> {
    // SAFETY: the data is read for the string's own length only.
    unsafe {
        let len = usize::try_from(ffi::ASN1_STRING_length(s)).ok().filter(|&l| l > 0 && l <= max)?;
        let data = ffi::ASN1_STRING_get0_data(s);
        (!data.is_null()).then(|| std::slice::from_raw_parts(data, len).to_vec())
    }
}
