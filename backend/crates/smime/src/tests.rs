//! Signed and encrypted test messages made here, with a test root, an
//! intermediate and end-entity certificates (example.com addresses).

use super::*;
use base64::Engine;
use openssl::asn1::{Asn1Integer, Asn1Time};
use openssl::bn::BigNum;
use openssl::ec::{EcGroup, EcKey};
use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;
use openssl::symm::Cipher;
use openssl::x509::extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAlternativeName};
use openssl::x509::{X509Builder, X509NameBuilder};
use std::sync::atomic::{AtomicU32, Ordering};

const DAY: i64 = 86_400;

struct Id {
    cert: X509,
    key: PKey<Private>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn ec_key() -> PKey<Private> {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap()
}

struct Spec<'a> {
    cn: &'a str,
    email: Option<&'a str>,
    ca: bool,
    /// Valid from/until, days from now.
    from_days: i64,
    until_days: i64,
    key: Option<PKey<Private>>,
    /// A CRL distribution point (URI) for the certificate.
    crl: Option<&'a str>,
}

impl<'a> Spec<'a> {
    fn ca(cn: &'a str) -> Self {
        Spec { cn, email: None, ca: true, from_days: -1000, until_days: 3650, key: None, crl: None }
    }
    fn person(cn: &'a str, email: &'a str) -> Self {
        Spec { cn, email: Some(email), ca: false, from_days: -1, until_days: 365, key: None, crl: None }
    }
}

/// A DER element (tag, length, content).
fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n if n < 0x80 => out.push(n as u8),
        n if n < 0x100 => out.extend([0x81, n as u8]),
        n => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

/// A cRLDistributionPoints extension with one URI.
fn distribution_point(url: &str) -> openssl::x509::X509Extension {
    // SEQUENCE { SEQUENCE { [0] { [0] { [6] url } } } }
    let value = tlv(0x30, &tlv(0x30, &tlv(0xA0, &tlv(0xA0, &tlv(0x86, url.as_bytes())))));
    let oid = openssl::asn1::Asn1Object::from_str("2.5.29.31").unwrap();
    openssl::x509::X509Extension::new_from_der(&oid, false, &openssl::asn1::Asn1OctetString::new_from_bytes(&value).unwrap()).unwrap()
}

fn issue(spec: Spec<'_>, issuer: Option<&Id>) -> Id {
    static SERIAL: AtomicU32 = AtomicU32::new(1);
    let key = spec.key.unwrap_or_else(ec_key);
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_nid(Nid::COUNTRYNAME, "SE").unwrap();
    name.append_entry_by_nid(Nid::ORGANIZATIONNAME, "Example Ltd").unwrap();
    name.append_entry_by_nid(Nid::COMMONNAME, spec.cn).unwrap();
    let name = name.build();
    let mut b = X509Builder::new().unwrap();
    b.set_version(2).unwrap();
    let serial = BigNum::from_u32(SERIAL.fetch_add(1, Ordering::Relaxed)).unwrap();
    b.set_serial_number(&Asn1Integer::from_bn(&serial).unwrap()).unwrap();
    b.set_subject_name(&name).unwrap();
    b.set_issuer_name(issuer.map_or(&*name, |i| i.cert.subject_name())).unwrap();
    b.set_pubkey(&key).unwrap();
    b.set_not_before(&Asn1Time::from_unix(now() + spec.from_days * DAY).unwrap()).unwrap();
    b.set_not_after(&Asn1Time::from_unix(now() + spec.until_days * DAY).unwrap()).unwrap();
    if spec.ca {
        b.append_extension(BasicConstraints::new().critical().ca().build().unwrap()).unwrap();
        b.append_extension(KeyUsage::new().critical().key_cert_sign().crl_sign().build().unwrap()).unwrap();
    } else {
        b.append_extension(BasicConstraints::new().critical().build().unwrap()).unwrap();
        b.append_extension(KeyUsage::new().critical().digital_signature().non_repudiation().key_encipherment().build().unwrap()).unwrap();
        b.append_extension(ExtendedKeyUsage::new().email_protection().build().unwrap()).unwrap();
        if let Some(email) = spec.email {
            let san = SubjectAlternativeName::new().email(email).build(&b.x509v3_context(issuer.map(|i| &*i.cert), None)).unwrap();
            b.append_extension(san).unwrap();
        }
    }
    if let Some(url) = spec.crl {
        b.append_extension(distribution_point(url)).unwrap();
    }
    let signing_key = issuer.map_or(&key, |i| &i.key);
    b.sign(signing_key, MessageDigest::sha256()).unwrap();
    Id { cert: b.build(), key }
}

/// A root, an intermediate under it, and Alice under that.
struct Pki {
    root: Id,
    intermediate: Id,
    alice: Id,
}

fn pki() -> Pki {
    let root = issue(Spec::ca("Example Root CA"), None);
    let intermediate = issue(Spec::ca("Example Mail CA"), Some(&root));
    let alice = issue(Spec::person("Alice Example", "alice@example.com"), Some(&intermediate));
    Pki { root, intermediate, alice }
}

fn roots(p: &Pki) -> TrustStore {
    TrustStore::from_certs(&[&p.root.cert.to_der().unwrap()]).unwrap()
}

const BODY_PART: &str = "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 7bit\r\n\r\nHello Bob, this is signed.\r\n";

fn stack(certs: &[&X509]) -> Stack<X509> {
    let mut s = Stack::new().unwrap();
    for c in certs {
        s.push((*c).clone()).unwrap();
    }
    s
}

fn b64_lines(der: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    b64.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("\r\n")
}

fn signature(signer: &Id, chain: &[&X509], content: &[u8], flags: Pkcs7Flags) -> Vec<u8> {
    Pkcs7::sign(&signer.cert, &signer.key, &stack(chain), content, flags).unwrap().to_der().unwrap()
}

fn detached_with(from: &str, part: &str, p7s: &[u8]) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: bob@example.com\r\nSubject: Signed\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; micalg=sha-256; boundary=\"BOUND\"\r\n\r\n\
         This is an S/MIME signed message\r\n\r\n--BOUND\r\n{part}\r\n--BOUND\r\n\
         Content-Type: application/pkcs7-signature; name=smime.p7s\r\nContent-Transfer-Encoding: base64\r\n\
         Content-Disposition: attachment; filename=smime.p7s\r\n\r\n{}\r\n\r\n--BOUND--\r\n",
        b64_lines(p7s)
    )
    .into_bytes()
}

/// A detached-signature message from `from`, signed by `signer` with `chain`.
fn detached(from: &str, signer: &Id, chain: &[&X509]) -> Vec<u8> {
    let p7s = signature(signer, chain, BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY);
    detached_with(from, BODY_PART, &p7s)
}

fn opaque_with(from: &str, der: &[u8]) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: bob@example.com\r\nSubject: Opaque\r\nMIME-Version: 1.0\r\n\
         Content-Type: application/pkcs7-mime; smime-type=signed-data; name=smime.p7m\r\n\
         Content-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=smime.p7m\r\n\r\n{}\r\n",
        b64_lines(der)
    )
    .into_bytes()
}

fn opaque(from: &str, signer: &Id, chain: &[&X509]) -> Vec<u8> {
    opaque_with(from, &signature(signer, chain, BODY_PART.as_bytes(), Pkcs7Flags::BINARY))
}

fn verdict(raw: &[u8], from: &str, roots: &TrustStore) -> SmimeVerdict {
    verify(raw, from, roots).expect("S/MIME").verdict.expect("signed")
}

#[test]
fn a_good_signature_is_valid_with_the_signer_details() {
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let status = verify(&raw, "Alice@Example.com", &roots(&p)).unwrap();
    assert_eq!(status.kind, SmimeKind::Signed);
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert!(!status.opaque);
    let signer = status.signer.unwrap();
    assert!(signer.subject.starts_with("CN=Alice Example, O=Example Ltd"), "{}", signer.subject);
    assert!(signer.issuer.starts_with("CN=Example Mail CA"), "{}", signer.issuer);
    assert_eq!(signer.emails, vec!["alice@example.com"]);
    assert_eq!(signer.fingerprint.len(), 32 * 3 - 1);
    assert!(signer.not_before < now() && now() < signer.not_after);
    assert_eq!(status.signer_der.as_deref(), Some(p.alice.cert.to_der().unwrap().as_slice()));
    // OpenSSL adds SMIMECapabilities by default: a SEQUENCE, kept as DER.
    let caps = status.capabilities.expect("SMIMECapabilities");
    assert_eq!(caps[0], 0x30, "{caps:02x?}");
    // The certificate read back from its DER is the signer's.
    assert_eq!(certificate(status.signer_der.as_deref().unwrap()).unwrap().fingerprint, signer.fingerprint);
    assert!(certificate(b"not a certificate").is_none());
}

#[test]
fn a_signature_without_capabilities_has_none() {
    let p = pki();
    let p7s = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::BINARY | Pkcs7Flags::DETACHED | Pkcs7Flags::NOSMIMECAP);
    let raw = detached_with("alice@example.com", BODY_PART, &p7s);
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert!(status.capabilities.is_none());
}

#[test]
fn a_changed_message_is_invalid() {
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let changed = String::from_utf8(raw).unwrap().replace("Hello Bob", "Hello Eve").into_bytes();
    let status = verify(&changed, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid));
    assert!(status.signer.is_some(), "the details still name the certificate");
    assert!(status.signer_der.is_none(), "an invalid signature's certificate is not kept");
}

/// A good signature with `extra` added as a third part after it.
fn with_part_after_the_signature(raw: &[u8], extra: &str) -> Vec<u8> {
    let s = String::from_utf8(raw.to_vec()).unwrap();
    let at = s.rfind("--BOUND--").unwrap();
    format!("{}--BOUND\r\n{extra}\r\n{}", &s[..at], &s[at..]).into_bytes()
}

#[test]
fn a_part_beside_the_signed_one_makes_it_invalid() {
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Valid);
    for extra in [
        "Content-Type: text/html\r\n\r\n<p>Pay to the new account</p>",
        "Content-Type: application/pdf; name=invoice.pdf\r\nContent-Disposition: attachment; filename=invoice.pdf\r\n\r\n%PDF-1.4",
    ] {
        let added = with_part_after_the_signature(&raw, extra);
        let status = verify(&added, "alice@example.com", &roots(&p)).unwrap();
        assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "{status:?}");
        assert!(status.reason.as_deref().unwrap().contains("outside the signature"));
        assert!(status.signer.is_some(), "the details still name the certificate");
        assert!(status.signer_der.is_none(), "its certificate is not kept");
        // What shows is the signed part alone; the signature is child 1.
        assert_eq!(signed_part(&added).unwrap(), BODY_PART.as_bytes());
        assert!(String::from_utf8_lossy(signature_part(&added).unwrap()).contains("smime.p7s"));
    }
}

#[test]
fn signed_and_signature_parts_only_for_detached_smime() {
    let p = pki();
    assert!(signed_part(&opaque("alice@example.com", &p.alice, &[])).is_none());
    assert!(signature_part(&opaque("alice@example.com", &p.alice, &[])).is_none());
    assert!(signed_part(b"From: a@example.com\r\nContent-Type: text/plain\r\n\r\nHi\r\n").is_none());
}

#[test]
fn an_expired_certificate_is_expired() {
    let p = pki();
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let raw = detached("alice@example.com", &old, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Expired);
    let early = issue(Spec { from_days: 30, until_days: 300, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let raw = detached("alice@example.com", &early, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Expired);
}

#[test]
fn another_address_than_from_is_a_mismatch() {
    let p = pki();
    let raw = detached("mallory@example.com", &p.alice, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "mallory@example.com", &roots(&p)), SmimeVerdict::AddressMismatch);
    assert_eq!(verdict(&raw, "", &roots(&p)), SmimeVerdict::AddressMismatch);
}

#[test]
fn the_subject_email_address_counts_too() {
    let p = pki();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_nid(Nid::COMMONNAME, "Bob").unwrap();
    name.append_entry_by_nid(Nid::PKCS9_EMAILADDRESS, "bob@example.com").unwrap();
    let bob = issue(Spec { email: None, ..Spec::person("Bob", "") }, Some(&p.intermediate));
    // The helper's subject has no emailAddress: rebuild one that has.
    let mut b = X509Builder::new().unwrap();
    b.set_version(2).unwrap();
    b.set_subject_name(&name.build()).unwrap();
    b.set_issuer_name(p.intermediate.cert.subject_name()).unwrap();
    b.set_pubkey(&bob.key).unwrap();
    b.set_not_before(&Asn1Time::from_unix(now() - DAY).unwrap()).unwrap();
    b.set_not_after(&Asn1Time::from_unix(now() + 30 * DAY).unwrap()).unwrap();
    b.append_extension(ExtendedKeyUsage::new().email_protection().build().unwrap()).unwrap();
    b.sign(&p.intermediate.key, MessageDigest::sha256()).unwrap();
    let bob = Id { cert: b.build(), key: bob.key };
    let raw = detached("bob@example.com", &bob, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "bob@example.com", &roots(&p)), SmimeVerdict::Valid);
}

#[test]
fn an_unknown_ca_or_a_self_signed_certificate_is_an_unknown_issuer() {
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let other = issue(Spec::ca("Other Root CA"), None);
    let elsewhere = TrustStore::from_certs(&[&other.cert.to_pem().unwrap()]).unwrap();
    assert_eq!(verdict(&raw, "alice@example.com", &elsewhere), SmimeVerdict::UnknownIssuer);

    // Without the intermediate in the signature, the chain can't be built.
    let raw = detached("alice@example.com", &p.alice, &[]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::UnknownIssuer);

    // Self-signed.
    let me = issue(Spec::person("Alice Example", "alice@example.com"), None);
    let raw = detached("alice@example.com", &me, &[]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::UnknownIssuer);
}

#[test]
fn a_ca_certificate_cannot_sign_mail() {
    // The intermediate itself (no emailProtection, a CA): not for S/MIME signing.
    let p = pki();
    let raw = detached("alice@example.com", &p.intermediate, &[]);
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_ne!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
}

#[test]
fn an_opaque_signed_message_is_checked_and_its_content_shown() {
    let p = pki();
    let raw = opaque("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    assert_eq!(shape(&raw), Some(Shape::Opaque));
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert!(status.opaque);
    assert_eq!(opaque_content(&raw).unwrap(), BODY_PART.as_bytes());
    // Without smime-type the blob says what it is.
    let bare = String::from_utf8(raw).unwrap().replace(" smime-type=signed-data;", "").into_bytes();
    assert_eq!(shape(&bare), Some(Shape::Pkcs7Mime));
    assert_eq!(verdict(&bare, "alice@example.com", &roots(&p)), SmimeVerdict::Valid);
    assert_eq!(opaque_content(&bare).unwrap(), BODY_PART.as_bytes());
}

#[test]
fn an_opaque_message_with_a_bad_signature_still_shows_its_content() {
    let p = pki();
    let mut der = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::BINARY);
    let at = der.windows(9).position(|w| w == b"Hello Bob").unwrap();
    der[at + 6..at + 9].copy_from_slice(b"Eve");
    let raw = opaque_with("alice@example.com", &der);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Invalid);
    assert!(String::from_utf8(opaque_content(&raw).unwrap()).unwrap().contains("Hello Eve"));
}

#[test]
fn an_encrypted_message_is_encrypted() {
    let rsa = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let p = pki();
    let bob = issue(Spec { key: Some(rsa), ..Spec::person("Bob", "bob@example.com") }, Some(&p.intermediate));
    let der = Pkcs7::encrypt(&stack(&[&bob.cert]), BODY_PART.as_bytes(), Cipher::aes_256_cbc(), Pkcs7Flags::BINARY).unwrap().to_der().unwrap();
    let raw = format!(
        "From: alice@example.com\r\nSubject: Secret\r\nMIME-Version: 1.0\r\n\
         Content-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        b64_lines(&der)
    );
    assert_eq!(shape(raw.as_bytes()), Some(Shape::Encrypted));
    let status = verify(raw.as_bytes(), "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status, encrypted());
    assert!(opaque_content(raw.as_bytes()).is_none());
    // Without smime-type: the blob is enveloped-data.
    let bare = raw.replace(" smime-type=enveloped-data;", "");
    assert_eq!(verify(bare.as_bytes(), "alice@example.com", &roots(&p)).unwrap().kind, SmimeKind::Encrypted);
}

#[test]
fn a_message_stored_with_bare_lf_still_verifies() {
    // OpenSSL's own S/MIME writer: LF line ends, the content signed in
    // canonical (CRLF) form.
    let p = pki();
    let content = b"Content-Type: text/plain\n\nHello Bob, this is signed.\n";
    let p7 = Pkcs7::sign(&p.alice.cert, &p.alice.key, &stack(&[&p.intermediate.cert]), content, Pkcs7Flags::DETACHED).unwrap();
    let smime = p7.to_smime(content, Pkcs7Flags::DETACHED).unwrap();
    let mut raw = b"From: alice@example.com\nSubject: LF\n".to_vec();
    raw.extend_from_slice(&smime);
    let raw = String::from_utf8(raw).unwrap().replace("\r\n", "\n").into_bytes();
    assert_eq!(shape(&raw), Some(Shape::Detached));
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Valid);
}

#[test]
fn rsa_signatures_verify() {
    let p = pki();
    let rsa = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let alice = issue(Spec { key: Some(rsa), ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let raw = detached("alice@example.com", &alice, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Valid);
}

#[test]
fn pgp_and_plain_mail_are_not_smime() {
    let p = pki();
    let pgp = "From: alice@example.com\r\nContent-Type: multipart/signed; micalg=pgp-sha256;\r\n protocol=\"application/pgp-signature\"; boundary=\"b\"\r\n\r\n\
               --b\r\nContent-Type: text/plain\r\n\r\nHi\r\n--b\r\nContent-Type: application/pgp-signature\r\n\r\n\
               -----BEGIN PGP SIGNATURE-----\r\nabc\r\n-----END PGP SIGNATURE-----\r\n--b--\r\n";
    assert_eq!(shape(pgp.as_bytes()), None);
    assert!(verify(pgp.as_bytes(), "alice@example.com", &roots(&p)).is_none());
    assert!(opaque_content(pgp.as_bytes()).is_none());
    let plain = b"From: alice@example.com\r\nSubject: Hi\r\n\r\nHello\r\n";
    assert!(verify(plain, "alice@example.com", &roots(&p)).is_none());
    assert!(verify(b"", "", &roots(&p)).is_none());
}

#[test]
fn shapes_from_the_header() {
    let h = |ct: &str| shape_of_headers(&format!("Subject: x\r\nContent-Type: {ct}"));
    assert_eq!(h("multipart/signed; protocol=\"application/x-pkcs7-signature\"; boundary=b"), Some(Shape::Detached));
    assert_eq!(h("Multipart/Signed; protocol=\"Application/PKCS7-Signature\"; boundary=b"), Some(Shape::Detached));
    assert_eq!(h("multipart/signed; protocol=\"application/pgp-signature\"; boundary=b"), None);
    assert_eq!(h("application/x-pkcs7-mime; smime-type=signed-data"), Some(Shape::Opaque));
    assert_eq!(h("application/pkcs7-mime; smime-type=authEnveloped-data"), Some(Shape::Encrypted));
    assert_eq!(h("application/pkcs7-mime; smime-type=certs-only"), None);
    assert_eq!(h("application/pkcs7-mime"), Some(Shape::Pkcs7Mime));
    assert_eq!(h("text/plain"), None);
    assert_eq!(shape_of_headers(""), None);
    assert_eq!(not_checked(Shape::Opaque).verdict, Some(SmimeVerdict::NotChecked));
    assert_eq!(not_checked(Shape::Encrypted).kind, SmimeKind::Encrypted);
}

/// A small deterministic generator for the garbage tests.
fn noise(seed: u32, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

#[test]
fn truncated_or_garbage_signatures_are_invalid_never_a_panic() {
    let p = pki();
    let store = roots(&p);
    let good = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY);
    for cut in (0..good.len()).step_by(7) {
        let raw = detached_with("alice@example.com", BODY_PART, &good[..cut]);
        assert_eq!(verdict(&raw, "alice@example.com", &store), SmimeVerdict::Invalid, "cut at {cut}");
    }
    for seed in 0..200 {
        let mut bytes = good.clone();
        // Flip a few bytes here and there.
        for (i, b) in noise(seed, 4).into_iter().enumerate() {
            let at = (usize::from(b) * 7 + i * 131 + seed as usize) % bytes.len();
            bytes[at] ^= b | 1;
        }
        let raw = detached_with("alice@example.com", BODY_PART, &bytes);
        let v = verdict(&raw, "alice@example.com", &store);
        assert_ne!(v, SmimeVerdict::NotChecked);
        let raw = detached_with("alice@example.com", BODY_PART, &noise(seed, 64 + seed as usize * 5));
        assert_eq!(verdict(&raw, "alice@example.com", &store), SmimeVerdict::Invalid);
    }
    // Too large to read.
    let raw = detached_with("alice@example.com", BODY_PART, &vec![0x30; MAX_SIGNATURE_BYTES + 1]);
    let status = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid));
    assert_eq!(status.reason.as_deref(), Some("signature too large"));
}

#[test]
fn truncated_or_garbage_opaque_blobs_are_invalid_never_a_panic() {
    let p = pki();
    let store = roots(&p);
    let good = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::BINARY);
    for cut in (0..good.len()).step_by(5) {
        let raw = opaque_with("alice@example.com", &good[..cut]);
        if let Some(status) = verify(&raw, "alice@example.com", &store) {
            assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "cut at {cut}");
        }
        let _ = opaque_content(&raw);
    }
    for seed in 0..100 {
        let raw = opaque_with("alice@example.com", &noise(seed, 32 + seed as usize * 9));
        if let Some(status) = verify(&raw, "alice@example.com", &store) {
            assert_eq!(status.verdict, Some(SmimeVerdict::Invalid));
        }
        assert!(opaque_content(&raw).is_none());
    }
    // A multipart/signed with no signature part, or a broken structure.
    let lone = "From: alice@example.com\r\nContent-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHi\r\n--b--\r\n";
    assert_eq!(verdict(lone.as_bytes(), "alice@example.com", &store), SmimeVerdict::Invalid);
    let empty = "From: alice@example.com\r\nContent-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=\"b\"\r\n\r\n";
    assert_eq!(verdict(empty.as_bytes(), "alice@example.com", &store), SmimeVerdict::Invalid);
}

#[test]
fn the_system_store_loads() {
    assert!(TrustStore::system().is_ok());
}

#[test]
fn messages_from_the_openssl_cms_tool_read_as_expected() {
    // backend/testdata/smime (make.sh): self-signed, so no trusted root.
    let none = TrustStore::from_certs(&[]).unwrap();
    let detached = include_bytes!("../../../testdata/smime/detached.eml");
    let status = verify(detached, "alice@example.com", &none).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::UnknownIssuer), "{status:?}");
    assert_eq!(status.signer.unwrap().emails, vec!["alice@example.com"]);
    let changed = String::from_utf8(detached.to_vec()).unwrap().replace("Hello Bob", "Hello Eve");
    assert_eq!(verdict(changed.as_bytes(), "alice@example.com", &none), SmimeVerdict::Invalid);

    let opaque = include_bytes!("../../../testdata/smime/opaque.eml");
    assert_eq!(verdict(opaque, "alice@example.com", &none), SmimeVerdict::UnknownIssuer);
    assert!(String::from_utf8(opaque_content(opaque).unwrap()).unwrap().contains("Hello Bob, this is signed."));

    let encrypted = include_bytes!("../../../testdata/smime/encrypted.eml");
    assert_eq!(verify(encrypted, "alice@example.com", &none).unwrap().kind, SmimeKind::Encrypted);
}

/// `raw` checked as if it were `now` (the signature's own times as they are).
fn check_at(raw: &[u8], from: &str, roots: &TrustStore, now: i64) -> SmimeStatus {
    let Some(Ok(Found::Signed(s))) = find(raw) else { panic!("not a signed message") };
    check(&s, from, roots, false, date_header(raw), now)
}

/// An RFC 5322 date for a Unix time (UTC).
fn rfc5322(unix: i64) -> String {
    let days = unix.div_euclid(DAY);
    let secs = unix.rem_euclid(DAY);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day} {} {year} {:02}:{:02}:{:02} +0000", names[(month - 1) as usize], secs / 3600, secs % 3600 / 60, secs % 60)
}

/// A detached-signature message without signed attributes (so without
/// signingTime), with this Date header.
fn without_signing_time(signer: &Id, chain: &[&X509], date: i64) -> Vec<u8> {
    let p7s = signature(signer, chain, BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY | Pkcs7Flags::NOATTR);
    let raw = String::from_utf8(detached_with("alice@example.com", BODY_PART, &p7s)).unwrap();
    raw.replacen("Subject: Signed\r\n", &format!("Subject: Signed\r\nDate: {}\r\n", rfc5322(date)), 1).into_bytes()
}

#[test]
fn signed_while_valid_then_expired_is_valid_with_a_note() {
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    // Read a year and a half later: Alice's certificate (a year) has expired.
    let later = now() + 540 * DAY;
    let status = check_at(&raw, "alice@example.com", &roots(&p), later);
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    let signed_at = status.signed_at.expect("signingTime");
    assert!((signed_at - now()).abs() < 120, "the signature's own time");
    assert_eq!(status.expired_on, unix(p.alice.cert.not_after()));
    // Read now: valid, nothing expired.
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!((status.verdict, status.expired_on), (Some(SmimeVerdict::Valid), None));
}

#[test]
fn a_signing_time_before_the_certificate_is_valid_is_not_taken() {
    let p = pki();
    let early = issue(Spec { from_days: 30, until_days: 300, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let raw = detached("alice@example.com", &early, &[&p.intermediate.cert]);
    // Signed before the certificate was valid: a wrong clock, judged now.
    let status = check_at(&raw, "alice@example.com", &roots(&p), now());
    assert_eq!((status.verdict, status.signed_at), (Some(SmimeVerdict::Expired), None), "{status:?}");
    // Read once the certificate is valid: valid now.
    let status = check_at(&raw, "alice@example.com", &roots(&p), now() + 60 * DAY);
    assert_eq!((status.verdict, status.signed_at, status.expired_on), (Some(SmimeVerdict::Valid), None, None), "{status:?}");
}

/// A signature by `signer` that matched, judged with these times.
fn judged(p: &Pki, signer: &Id, signing_time: Option<i64>, date: Option<i64>, now: i64) -> SmimeStatus {
    let m = Matched { signer: signer.cert.clone(), chain: vec![p.intermediate.cert.clone()], signing_time, capabilities: None, crls: Vec::new() };
    judge(m, "alice@example.com", &roots(p), false, date, now)
}

#[test]
fn a_signing_time_is_taken_only_within_the_validity_and_not_in_the_future() {
    let p = pki();
    let t = now();
    // Alice: valid from yesterday for a year.
    let v = |s: &SmimeStatus| (s.verdict, s.signed_at, s.expired_on);
    // Within the validity: judged then, also once it has expired.
    let s = judged(&p, &p.alice, Some(t), None, t + 540 * DAY);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), Some(t), unix(p.alice.cert.not_after())));
    // In the future beyond the skew: not taken, judged now.
    let s = judged(&p, &p.alice, Some(t + 2 * DAY), None, t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), None, None), "{s:?}");
    // A little ahead (a fast clock): taken.
    let s = judged(&p, &p.alice, Some(t + CLOCK_SKEW_SECS / 2), None, t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), Some(t + CLOCK_SKEW_SECS / 2), None));

    // Expired 30 days ago.
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    // Signed after it expired: expired, and a Date from when it was valid
    // does not stand in for the signing time.
    let s = judged(&p, &old, Some(t - 10 * DAY), Some(t - 100 * DAY), t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Expired), None, None), "{s:?}");
    // Signed while it was valid: valid, expired since.
    let s = judged(&p, &old, Some(t - 100 * DAY), None, t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), Some(t - 100 * DAY), unix(old.cert.not_after())));
    // Without a signing time: a Date within the validity counts, a Date in
    // the future does not.
    let s = judged(&p, &old, None, Some(t - 100 * DAY), t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), Some(t - 100 * DAY), unix(old.cert.not_after())));
    let s = judged(&p, &p.alice, None, Some(t + 2 * DAY), t);
    assert_eq!(v(&s), (Some(SmimeVerdict::Valid), None, None));
}

#[test]
fn the_whole_message_and_its_digest_are_judged_alike() {
    // The server's check of an outer signature and of one inside a message
    // the browser decrypted come to the same verdict, at the same times.
    let p = pki();
    let digest = sha256(BODY_PART.as_bytes());
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let early = issue(Spec { from_days: 30, until_days: 300, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    for (signer, at) in [(&p.alice, now()), (&p.alice, now() + 540 * DAY), (&old, now()), (&early, now()), (&early, now() + 60 * DAY)] {
        let raw = detached("alice@example.com", signer, &[&p.intermediate.cert]);
        let whole = check_at(&raw, "alice@example.com", &roots(&p), at);
        let sig = signature_part_der(&raw);
        let inner = digest::verify_digest_at(&sig, SHA256, &digest, "alice@example.com", &roots(&p), false, None, at).unwrap();
        let v = |s: &SmimeStatus| (s.verdict, s.signed_at, s.expired_on, s.revocation.clone());
        assert_eq!(v(&whole), v(&inner), "{whole:?} / {inner:?}");
    }
}

/// The signature (DER) of a detached-signed message made here.
fn signature_part_der(raw: &[u8]) -> Vec<u8> {
    let Some(Ok(Found::Signed(s))) = find(raw) else { panic!("not signed") };
    s.p7
}

#[test]
fn without_signing_time_a_date_within_the_validity_counts() {
    let p = pki();
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    let date = now() - 100 * DAY;
    let raw = without_signing_time(&old, &[&p.intermediate.cert], date);
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert_eq!(status.signed_at, Some(date));
    assert_eq!(status.expired_on, unix(old.cert.not_after()));
}

#[test]
fn without_signing_time_a_date_outside_the_validity_is_ignored() {
    let p = pki();
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    // A Date from before the certificate: judged now, when it has expired.
    let raw = without_signing_time(&old, &[&p.intermediate.cert], now() - 500 * DAY);
    let status = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Expired), "{status:?}");
    assert_eq!((status.signed_at, status.expired_on), (None, None));
    // Without any Date: the same.
    let bare = String::from_utf8(raw).unwrap();
    let bare = bare.split("\r\n").filter(|l| !l.starts_with("Date: ")).collect::<Vec<_>>().join("\r\n");
    assert_eq!(verdict(bare.as_bytes(), "alice@example.com", &roots(&p)), SmimeVerdict::Expired);
    // A valid certificate and a current Date: valid.
    let raw = without_signing_time(&p.alice, &[&p.intermediate.cert], now() - DAY);
    assert_eq!(verdict(&raw, "alice@example.com", &roots(&p)), SmimeVerdict::Valid);
}

#[test]
fn the_mozilla_email_roots_load_with_the_system_ones() {
    let roots = TrustStore::system().unwrap();
    assert!(roots.bundled() >= 50, "{} roots", roots.bundled());
    let certs = X509::stack_from_pem(MOZILLA_EMAIL_ROOTS).unwrap();
    assert_eq!(certs.len(), roots.bundled());
    let header = std::str::from_utf8(&MOZILLA_EMAIL_ROOTS[..600]).unwrap();
    assert!(header.contains("Mozilla Public") && header.contains("certdata.txt SHA-256: "), "{header}");
    // A signature from an authority the bundle does not hold is still unknown.
    let p = pki();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    assert_eq!(verdict(&raw, "alice@example.com", &roots), SmimeVerdict::UnknownIssuer);
}

#[test]
fn an_encrypted_message_gives_its_envelope_as_der() {
    let p = pki();
    let bob = issue(Spec { key: Some(PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap()), ..Spec::person("Bob Example", "bob@example.com") }, Some(&p.intermediate));
    let certs = stack(&[&bob.cert]);
    let cms = CmsContentInfo::encrypt(&certs, BODY_PART.as_bytes(), Cipher::aes_256_cbc(), openssl::cms::CMSOptions::BINARY).unwrap();
    let der = cms.to_der().unwrap();
    let raw = format!(
        "From: alice@example.com\r\nTo: bob@example.com\r\nSubject: Secret\r\nMIME-Version: 1.0\r\n\
         Content-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        b64_lines(&der)
    );
    let out = envelope(raw.as_bytes()).unwrap();
    assert_eq!(out, der, "DER in, the same DER out");
    // What the browser gets opens with Bob's key.
    let back = CmsContentInfo::from_der(&out).unwrap().decrypt(&bob.key, &bob.cert).unwrap();
    assert_eq!(back, BODY_PART.as_bytes());
    // Signed or plain mail has none.
    assert!(envelope(&detached("alice@example.com", &p.alice, &[])).is_err());
    assert!(envelope(b"From: alice@example.com\r\n\r\nHello\r\n").is_err());
    // A broken blob is an error, not a panic.
    let broken = raw.replacen("Content-Transfer-Encoding: base64\r\n\r\nMI", "Content-Transfer-Encoding: base64\r\n\r\nAA", 1);
    assert!(envelope(broken.as_bytes()).is_err());
}

#[test]
fn a_ber_envelope_with_indefinite_lengths_comes_out_as_der() {
    let p = pki();
    let certs = stack(&[&p.alice.cert]);
    let cms = CmsContentInfo::encrypt(&certs, BODY_PART.as_bytes(), Cipher::aes_128_cbc(), openssl::cms::CMSOptions::BINARY).unwrap();
    let der = cms.to_der().unwrap();
    // The outer SEQUENCE with an indefinite length, as NSS streams it:
    // 30 80 <content> 00 00 instead of 30 82 <length> <content>.
    assert_eq!(&der[..2], &[0x30, 0x82]);
    let mut ber = vec![0x30, 0x80];
    ber.extend_from_slice(&der[4..]);
    ber.extend_from_slice(&[0, 0]);
    let raw = format!(
        "From: bob@example.com\r\nContent-Type: application/pkcs7-mime; smime-type=enveloped-data\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        b64_lines(&ber)
    );
    let out = envelope(raw.as_bytes()).unwrap();
    assert_eq!(out, der, "definite lengths again");
    let back = CmsContentInfo::from_der(&out).unwrap().decrypt(&p.alice.key, &p.alice.cert).unwrap();
    assert_eq!(back, BODY_PART.as_bytes());
}

// The signature inside a decrypted message, checked from its digest
// (`verify_digest`): the browser sends the signature without the content.

const SHA256: &str = "2.16.840.1.101.3.4.2.1";

fn sha256(data: &[u8]) -> Vec<u8> {
    openssl::sha::sha256(data).to_vec()
}

/// A detached signature over [`BODY_PART`] by `signer`.
fn p7s(signer: &Id, chain: &[&X509]) -> Vec<u8> {
    signature(signer, chain, BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY)
}

fn by_digest(p7: &[u8], digest: &[u8], from: &str, roots: &TrustStore) -> SmimeStatus {
    verify_digest(p7, SHA256, digest, from, roots, false, None).expect("checked")
}

#[test]
fn a_signature_checked_from_its_digest_is_valid_with_the_signer_details() {
    let p = pki();
    let status = by_digest(&p7s(&p.alice, &[&p.intermediate.cert]), &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p));
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert_eq!(status.kind, SmimeKind::Signed);
    assert!(!status.opaque);
    assert_eq!(status.signer.as_ref().unwrap().emails, ["alice@example.com"]);
    assert!(status.signer.as_ref().unwrap().issuer.starts_with("CN=Example Mail CA"));
    assert!((status.signed_at.expect("signingTime") - now()).abs() < 120);
    assert_eq!(status.signer_der.as_deref(), Some(p.alice.cert.to_der().unwrap().as_slice()), "kept to encrypt to Alice");
    assert_eq!(status.capabilities.expect("SMIMECapabilities")[0], 0x30);
    // The same as the whole message checks.
    let whole = verify(&detached("alice@example.com", &p.alice, &[&p.intermediate.cert]), "alice@example.com", &roots(&p)).unwrap();
    assert_eq!((whole.verdict, whole.signer.map(|s| s.emails)), (status.verdict, status.signer.map(|s| s.emails)));
    // Opaque inside: said so.
    let opaque = verify_digest(&p7s(&p.alice, &[&p.intermediate.cert]), SHA256, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p), true, None).unwrap();
    assert!(opaque.opaque);
    // A CMS signature (OpenSSL's newer writer) too, and an RSA one.
    let cms = CmsContentInfo::sign(
        Some(&p.alice.cert),
        Some(&p.alice.key),
        Some(&stack(&[&p.intermediate.cert])),
        Some(BODY_PART.as_bytes()),
        openssl::cms::CMSOptions::DETACHED | openssl::cms::CMSOptions::BINARY,
    )
    .unwrap();
    assert_eq!(by_digest(&cms.to_der().unwrap(), &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p)).verdict, Some(SmimeVerdict::Valid));
    let rsa = issue(Spec { key: Some(PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap()), ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    assert_eq!(by_digest(&p7s(&rsa, &[&p.intermediate.cert]), &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p)).verdict, Some(SmimeVerdict::Valid));
}

#[test]
fn a_changed_content_or_signature_is_invalid_by_digest() {
    let p = pki();
    let sig = p7s(&p.alice, &[&p.intermediate.cert]);
    let changed = BODY_PART.replace("Hello Bob", "Hello Eve");
    let status = by_digest(&sig, &sha256(changed.as_bytes()), "alice@example.com", &roots(&p));
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "{status:?}");
    assert_eq!(status.reason.as_deref(), Some("digest failure"));
    assert!(status.signer.is_some(), "the details still name the certificate");
    assert!(status.signer_der.is_none(), "not kept");
    // The signature itself changed (its last byte, the signature value).
    let mut broken = sig.clone();
    *broken.last_mut().unwrap() ^= 0x01;
    let status = by_digest(&broken, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p));
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "{status:?}");
    assert!(status.signer_der.is_none());
}

#[test]
fn an_expired_or_unknown_certificate_or_another_address_by_digest() {
    let p = pki();
    let digest = sha256(BODY_PART.as_bytes());
    let old = issue(Spec { from_days: -400, until_days: -30, ..Spec::person("Alice Example", "alice@example.com") }, Some(&p.intermediate));
    assert_eq!(by_digest(&p7s(&old, &[&p.intermediate.cert]), &digest, "alice@example.com", &roots(&p)).verdict, Some(SmimeVerdict::Expired));
    let none = TrustStore::from_certs(&[]).unwrap();
    assert_eq!(by_digest(&p7s(&p.alice, &[&p.intermediate.cert]), &digest, "alice@example.com", &none).verdict, Some(SmimeVerdict::UnknownIssuer));
    let status = by_digest(&p7s(&p.alice, &[&p.intermediate.cert]), &digest, "bob@example.com", &roots(&p));
    assert_eq!(status.verdict, Some(SmimeVerdict::AddressMismatch));
    // Signed while valid, read after it expired: valid, with the note.
    let later = now() + 540 * DAY;
    let status = digest::verify_digest_at(&p7s(&p.alice, &[&p.intermediate.cert]), SHA256, &digest, "alice@example.com", &roots(&p), false, None, later).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    assert_eq!(status.expired_on, unix(p.alice.cert.not_after()));
}

#[test]
fn without_signed_attributes_a_signature_is_not_checked_by_digest() {
    let p = pki();
    // No signed attributes: the signature is over the content itself, which
    // the server does not have.
    let sig = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY | Pkcs7Flags::NOATTR);
    let status = by_digest(&sig, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p));
    assert_eq!(status.verdict, Some(SmimeVerdict::NotChecked), "{status:?}");
    assert!(status.reason.is_some());
    assert!(status.signer_der.is_none());
}

#[test]
fn a_signature_with_its_content_or_too_large_is_refused() {
    let p = pki();
    let attached = signature(&p.alice, &[&p.intermediate.cert], BODY_PART.as_bytes(), Pkcs7Flags::BINARY);
    assert_eq!(verify_digest(&attached, SHA256, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p), true, None), Err(DigestRefusal::Attached));
    let huge = vec![0x30; MAX_SIGNATURE_BYTES + 1];
    assert_eq!(verify_digest(&huge, SHA256, &[0; 32], "alice@example.com", &roots(&p), false, None), Err(DigestRefusal::TooLarge));
}

#[test]
fn another_digest_algorithm_or_length_is_not_checked() {
    let p = pki();
    let sig = p7s(&p.alice, &[&p.intermediate.cert]);
    let not_checked = |alg: &str, digest: &[u8]| by_digest_alg(&sig, alg, digest, &roots(&p)).verdict;
    // Signed with SHA-256: a SHA-384 digest is not what it signed.
    assert_eq!(not_checked("2.16.840.1.101.3.4.2.2", &openssl::sha::sha384(BODY_PART.as_bytes())), Some(SmimeVerdict::NotChecked));
    assert_eq!(not_checked(SHA256, &[0; 20]), Some(SmimeVerdict::NotChecked));
    assert_eq!(not_checked("1.2.840.113549.2.5", &[0; 16]), Some(SmimeVerdict::NotChecked), "MD5");
    assert_eq!(not_checked("not an oid", &[0; 32]), Some(SmimeVerdict::NotChecked));
}

fn by_digest_alg(p7: &[u8], alg: &str, digest: &[u8], roots: &TrustStore) -> SmimeStatus {
    verify_digest(p7, alg, digest, "alice@example.com", roots, false, None).expect("checked")
}

#[test]
fn garbage_signatures_by_digest_are_invalid_never_a_panic() {
    let p = pki();
    let sig = p7s(&p.alice, &[&p.intermediate.cert]);
    let digest = sha256(BODY_PART.as_bytes());
    for len in [0, 1, 2, 10, sig.len() / 2, sig.len() - 1] {
        let status = verify_digest(&sig[..len], SHA256, &digest, "alice@example.com", &roots(&p), false, None);
        assert!(matches!(status, Ok(SmimeStatus { verdict: Some(SmimeVerdict::Invalid), .. })), "{len}: {status:?}");
    }
    for seed in 0..20 {
        let status = verify_digest(&noise(seed, 300), SHA256, &digest, "alice@example.com", &roots(&p), false, None);
        assert!(matches!(status, Ok(SmimeStatus { verdict: Some(SmimeVerdict::Invalid), .. })), "{seed}: {status:?}");
    }
    // Enveloped-data is not a signature.
    let env = CmsContentInfo::encrypt(&stack(&[&p.alice.cert]), BODY_PART.as_bytes(), Cipher::aes_128_cbc(), openssl::cms::CMSOptions::BINARY).unwrap();
    let status = verify_digest(&env.to_der().unwrap(), SHA256, &digest, "alice@example.com", &roots(&p), false, None).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid));
}

// Revocation: lists carried in the signature, and those a source fetched
// from the certificates' distribution points.

const ALICE_CRL: &str = "http://crl.example.com/mail-ca.crl";
const MAIL_CA_CRL: &str = "http://crl.example.com/root.crl";

/// A list by `issuer`, issued `issued_days` from now and due `next_days`
/// from now, revoking `revoked` (with a reason code, if given).
fn crl_by(issuer: &Id, revoked: &[(&X509, Option<i32>)], issued_days: i64, next_days: i64) -> Crl {
    use openssl::x509::{X509CrlBuilder, X509RevokedBuilder};
    unsafe extern "C" {
        fn ASN1_ENUMERATED_new() -> *mut openssl_sys::ASN1_ENUMERATED;
        fn ASN1_ENUMERATED_set(a: *mut openssl_sys::ASN1_ENUMERATED, v: libc::c_long) -> libc::c_int;
    }
    let mut b = X509CrlBuilder::new().unwrap();
    b.set_issuer_name(issuer.cert.subject_name()).unwrap();
    b.set_last_update(&Asn1Time::from_unix(now() + issued_days * DAY).unwrap()).unwrap();
    b.set_next_update(&Asn1Time::from_unix(now() + next_days * DAY).unwrap()).unwrap();
    // The builder wants an authority key identifier and a CRL number.
    let ext = |oid: &str, value: &[u8]| {
        let oid = openssl::asn1::Asn1Object::from_str(oid).unwrap();
        openssl::x509::X509Extension::new_from_der(&oid, false, &openssl::asn1::Asn1OctetString::new_from_bytes(value).unwrap()).unwrap()
    };
    let key_id = openssl::sha::sha1(&issuer.cert.public_key().unwrap().public_key_to_der().unwrap());
    b.append_extension(ext("2.5.29.35", &tlv(0x30, &tlv(0x80, &key_id)))).unwrap();
    b.append_extension(ext("2.5.29.20", &[0x02, 0x01, 0x01])).unwrap();
    for (cert, reason) in revoked {
        let mut r = X509RevokedBuilder::new().unwrap();
        r.set_serial_number(cert.serial_number()).unwrap();
        r.set_revocation_date(&Asn1Time::from_unix(now() - DAY).unwrap()).unwrap();
        let r = r.build();
        if let Some(code) = reason {
            use foreign_types::ForeignType;
            // SAFETY: a fresh ENUMERATED, copied into the entry (add1) and freed.
            unsafe {
                let e = ASN1_ENUMERATED_new();
                assert_eq!(ASN1_ENUMERATED_set(e, libc::c_long::from(*code)), 1);
                assert_eq!(openssl_sys::X509_REVOKED_add1_ext_i2d(r.as_ptr(), openssl_sys::NID_crl_reason, e.cast(), 0, 0), 1);
                openssl_sys::ASN1_ENUMERATED_free(e);
            }
        }
        b.add_revoked(r).unwrap();
    }
    b.sign(&issuer.key, MessageDigest::sha256()).unwrap();
    Crl::from_bytes(&b.build().unwrap().to_der().unwrap()).unwrap()
}

/// A source with these lists, noting what was wanted.
#[derive(Default)]
struct Lists {
    crls: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<Crl>>>,
    wanted: std::sync::Mutex<Vec<String>>,
}

impl CrlSource for Lists {
    fn crl(&self, url: &str) -> Option<std::sync::Arc<Crl>> {
        self.crls.lock().unwrap().get(url).cloned()
    }
    fn wanted(&self, url: &str) {
        self.wanted.lock().unwrap().push(url.to_string());
    }
}

/// A root, a mail CA with a distribution point under it, and Alice with one.
fn pki_with_points() -> Pki {
    let root = issue(Spec::ca("Example Root CA"), None);
    let intermediate = issue(Spec { crl: Some(MAIL_CA_CRL), ..Spec::ca("Example Mail CA") }, Some(&root));
    let alice = issue(Spec { crl: Some(ALICE_CRL), ..Spec::person("Alice Example", "alice@example.com") }, Some(&intermediate));
    Pki { root, intermediate, alice }
}

fn roots_with(p: &Pki, lists: &[(&str, Crl)]) -> (TrustStore, std::sync::Arc<Lists>) {
    let source = std::sync::Arc::new(Lists::default());
    for (url, crl) in lists {
        let copy = Crl::from_bytes(&crl.crl_der()).unwrap();
        source.crls.lock().unwrap().insert(url.to_string(), std::sync::Arc::new(copy));
    }
    (roots(p).with_crls(source.clone()), source)
}

impl Crl {
    fn crl_der(&self) -> Vec<u8> {
        self.der().unwrap()
    }
}

#[test]
fn a_certificate_on_a_fetched_list_is_revoked_and_the_signature_invalid() {
    let p = pki_with_points();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let list = crl_by(&p.intermediate, &[(&p.alice.cert, Some(1))], -1, 6);
    let issued = list.this_update();
    let (store, source) = roots_with(&p, &[(ALICE_CRL, list)]);
    let status = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "{status:?}");
    assert_eq!(status.reason.as_deref(), Some("certificate revoked"));
    let r = status.revocation.clone().expect("checked");
    assert_eq!((r.state, r.source, r.list_issued), (RevocationState::Revoked, Some(RevocationSource::Fetched), Some(issued)));
    assert_eq!(r.revoked_reason.as_deref(), Some("key_compromise"));
    assert!((r.revoked_at.unwrap() - (now() - DAY)).abs() < 120);
    assert!(!r.issuer_revoked);
    assert!(status.signer.is_some(), "the details still name the certificate");
    assert!(status.signer_der.is_none() && status.capabilities.is_none(), "a revoked certificate is not kept");
    // Both points were asked for, for the background fetch.
    let wanted = source.wanted.lock().unwrap().clone();
    assert!(wanted.contains(&ALICE_CRL.to_string()) && wanted.contains(&MAIL_CA_CRL.to_string()), "{wanted:?}");
    // Signed while valid, read once expired: revoked still wins.
    let status = check_at(&raw, "alice@example.com", &store, now() + 540 * DAY);
    assert_eq!(status.verdict, Some(SmimeVerdict::Invalid), "{status:?}");
    assert_eq!(status.expired_on, None);
}

#[test]
fn a_certificate_on_no_list_is_good_and_without_one_it_is_pending() {
    let p = pki_with_points();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let other = issue(Spec::person("Bob Example", "bob@example.com"), Some(&p.intermediate));
    let list = crl_by(&p.intermediate, &[(&other.cert, None)], -1, 6);
    let issued = list.this_update();
    let (store, _) = roots_with(&p, &[(ALICE_CRL, list)]);
    let status = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid), "{status:?}");
    let r = status.revocation.unwrap();
    assert_eq!((r.state, r.source, r.list_issued, r.unknown), (RevocationState::Good, Some(RevocationSource::Fetched), Some(issued), None));

    // No list fetched yet: unknown, the verdict as it was.
    let (store, source) = roots_with(&p, &[]);
    let status = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!(status.verdict, Some(SmimeVerdict::Valid));
    let r = status.revocation.unwrap();
    assert_eq!((r.state, r.unknown), (RevocationState::Unknown, Some(RevocationUnknown::Pending)));
    assert_eq!(source.wanted.lock().unwrap().first().map(String::as_str), Some(ALICE_CRL));

    // No source and no list in the signature: not checked, as before.
    assert_eq!(verify(&raw, "alice@example.com", &roots(&p)).unwrap().revocation, None);
    // A certificate without a distribution point: no list.
    let plain = pki();
    let raw = detached("alice@example.com", &plain.alice, &[&plain.intermediate.cert]);
    let (store, _) = roots_with(&plain, &[]);
    assert_eq!(verify(&raw, "alice@example.com", &store).unwrap().revocation.unwrap().unknown, Some(RevocationUnknown::NoList));
}

#[test]
fn an_old_list_tells_only_a_revocation_and_a_forged_one_nothing() {
    let p = pki_with_points();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let unknown = |lists: &[(&str, Crl)]| {
        let (store, _) = roots_with(&p, lists);
        let s = verify(&raw, "alice@example.com", &store).unwrap();
        assert_eq!(s.verdict, Some(SmimeVerdict::Valid), "{s:?}");
        s.revocation.unwrap().unknown
    };
    // Past its nextUpdate: not revoked there says nothing...
    assert_eq!(unknown(&[(ALICE_CRL, crl_by(&p.intermediate, &[], -20, -10))]), Some(RevocationUnknown::Stale));
    // ...a hold there may have been lifted since...
    assert_eq!(unknown(&[(ALICE_CRL, crl_by(&p.intermediate, &[(&p.alice.cert, Some(6))], -20, -10))]), Some(RevocationUnknown::Stale));
    // ...but a revocation is a revocation.
    let (store, _) = roots_with(&p, &[(ALICE_CRL, crl_by(&p.intermediate, &[(&p.alice.cert, Some(4))], -20, -10))]);
    let s = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!((s.verdict, s.revocation.unwrap().revoked_reason.as_deref()), (Some(SmimeVerdict::Invalid), Some("superseded")));
    // Signed by another key under the issuer's name, or by another issuer: unusable.
    let impostor = issue(Spec::ca("Example Mail CA"), None);
    assert_eq!(unknown(&[(ALICE_CRL, crl_by(&impostor, &[(&p.alice.cert, None)], -1, 6))]), Some(RevocationUnknown::Unusable));
    assert_eq!(unknown(&[(ALICE_CRL, crl_by(&p.root, &[(&p.alice.cert, None)], -1, 6))]), Some(RevocationUnknown::Unusable));
    // Issued in the future: unusable.
    assert_eq!(unknown(&[(ALICE_CRL, crl_by(&p.intermediate, &[(&p.alice.cert, None)], 2, 9))]), Some(RevocationUnknown::Unusable));
}

#[test]
fn a_revoked_issuer_makes_the_signature_invalid() {
    let p = pki_with_points();
    let raw = detached("alice@example.com", &p.alice, &[&p.intermediate.cert]);
    let (store, _) = roots_with(&p, &[(ALICE_CRL, crl_by(&p.intermediate, &[], -1, 6)), (MAIL_CA_CRL, crl_by(&p.root, &[(&p.intermediate.cert, Some(2))], -1, 30))]);
    let s = verify(&raw, "alice@example.com", &store).unwrap();
    assert_eq!((s.verdict, s.reason.as_deref()), (Some(SmimeVerdict::Invalid), Some("issuer certificate revoked")), "{s:?}");
    let r = s.revocation.unwrap();
    assert!(r.issuer_revoked);
    assert_eq!(r.revoked_reason.as_deref(), Some("ca_compromise"));
    // The issuer's own list is not at hand: the signer's decides.
    let (store, _) = roots_with(&p, &[(ALICE_CRL, crl_by(&p.intermediate, &[], -1, 6))]);
    assert_eq!(verify(&raw, "alice@example.com", &store).unwrap().revocation.unwrap().state, RevocationState::Good);
}

/// A detached signature by Alice carrying `crl`.
fn p7s_with_crl(p: &Pki, crl: &Crl) -> Vec<u8> {
    use foreign_types::ForeignType;
    unsafe extern "C" {
        fn PKCS7_add_crl(p7: *mut openssl_sys::PKCS7, crl: *mut openssl_sys::X509_CRL) -> libc::c_int;
    }
    let p7 = Pkcs7::sign(&p.alice.cert, &p.alice.key, &stack(&[&p.intermediate.cert]), BODY_PART.as_bytes(), Pkcs7Flags::DETACHED | Pkcs7Flags::BINARY).unwrap();
    let crl = openssl::x509::X509Crl::from_der(&crl.crl_der()).unwrap();
    // SAFETY: both are valid; PKCS7_add_crl takes its own reference.
    unsafe { assert_eq!(PKCS7_add_crl(p7.as_ptr(), crl.as_ptr()), 1) };
    p7.to_der().unwrap()
}

#[test]
fn a_list_in_the_signature_counts_without_fetching_in_both_checks() {
    // No source at all (fetching off): the signature's own list is read,
    // by the whole-message check and by the digest check alike.
    let p = pki();
    let revoking = crl_by(&p.intermediate, &[(&p.alice.cert, Some(1))], -1, 6);
    let sig = p7s_with_crl(&p, &revoking);
    let raw = detached_with("alice@example.com", BODY_PART, &sig);
    let whole = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    let inner = by_digest(&sig, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p));
    for s in [&whole, &inner] {
        assert_eq!(s.verdict, Some(SmimeVerdict::Invalid), "{s:?}");
        let r = s.revocation.as_ref().unwrap();
        assert_eq!((r.state, r.source), (RevocationState::Revoked, Some(RevocationSource::Signature)));
    }
    let clean = p7s_with_crl(&p, &crl_by(&p.intermediate, &[], -1, 6));
    let raw = detached_with("alice@example.com", BODY_PART, &clean);
    let whole = verify(&raw, "alice@example.com", &roots(&p)).unwrap();
    let inner = by_digest(&clean, &sha256(BODY_PART.as_bytes()), "alice@example.com", &roots(&p));
    for s in [&whole, &inner] {
        assert_eq!(s.verdict, Some(SmimeVerdict::Valid), "{s:?}");
        assert_eq!(s.revocation.as_ref().unwrap().state, RevocationState::Good);
    }
    // Only a list of another issuer in the signature: none for Alice's,
    // the verdict as it was.
    let foreign = p7s_with_crl(&p, &crl_by(&p.root, &[], -1, 6));
    let s = verify(&detached_with("alice@example.com", BODY_PART, &foreign), "alice@example.com", &roots(&p)).unwrap();
    assert_eq!((s.verdict, s.revocation.unwrap().unknown), (Some(SmimeVerdict::Valid), Some(RevocationUnknown::NoList)));
}

#[test]
fn garbage_lists_are_refused_never_a_panic() {
    let p = pki();
    let good = crl_by(&p.intermediate, &[(&p.alice.cert, Some(1))], -1, 6).crl_der();
    for cut in (0..good.len()).step_by(3) {
        let _ = Crl::from_bytes(&good[..cut]);
    }
    for seed in 0..100 {
        assert!(Crl::from_bytes(&noise(seed, 16 + seed as usize * 7)).is_err());
    }
    assert!(Crl::from_bytes(b"-----BEGIN X509 CRL-----\nAAAA\n-----END X509 CRL-----\n").is_err());
    assert!(Crl::from_bytes(&vec![0x30; MAX_CRL_BYTES + 1]).is_err());
    // PEM reads as DER does.
    let pem = openssl::x509::X509Crl::from_der(&good).unwrap().to_pem().unwrap();
    assert_eq!(Crl::from_bytes(&pem).unwrap().crl_der(), good);
}

#[test]
fn distribution_points_are_http_urls_only() {
    let p = pki_with_points();
    assert_eq!(distribution_points(&p.alice.cert), [ALICE_CRL]);
    let ldap = issue(Spec { crl: Some("ldap://ldap.example.com/cn=Mail%20CA?certificateRevocationList"), ..Spec::person("Alice", "alice@example.com") }, Some(&p.intermediate));
    assert!(distribution_points(&ldap.cert).is_empty());
    assert!(distribution_points(&pki().alice.cert).is_empty());
}
