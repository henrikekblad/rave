use super::types::EmailAddress;

// ---- Helper: convert NameAttribute to string ------------------------------

pub fn name_attribute_to_string(attr: &async_imap::types::NameAttribute<'_>) -> String {
    use async_imap::types::NameAttribute;
    match attr {
        NameAttribute::NoInferiors => "\\Noinferiors".to_string(),
        NameAttribute::NoSelect => "\\Noselect".to_string(),
        NameAttribute::Marked => "\\Marked".to_string(),
        NameAttribute::Unmarked => "\\Unmarked".to_string(),
        NameAttribute::All => "\\All".to_string(),
        NameAttribute::Archive => "\\Archive".to_string(),
        NameAttribute::Drafts => "\\Drafts".to_string(),
        NameAttribute::Flagged => "\\Flagged".to_string(),
        NameAttribute::Junk => "\\Junk".to_string(),
        NameAttribute::Sent => "\\Sent".to_string(),
        NameAttribute::Trash => "\\Trash".to_string(),
        NameAttribute::Extension(s) => s.to_string(),
        _ => format!("{attr:?}"),
    }
}

// ---- Helper: convert Flag to string ---------------------------------------

pub fn flag_to_string(flag: &async_imap::types::Flag<'_>) -> String {
    use async_imap::types::Flag;
    match flag {
        Flag::Seen => "\\Seen".to_string(),
        Flag::Answered => "\\Answered".to_string(),
        Flag::Flagged => "\\Flagged".to_string(),
        Flag::Deleted => "\\Deleted".to_string(),
        Flag::Draft => "\\Draft".to_string(),
        Flag::Recent => "\\Recent".to_string(),
        Flag::MayCreate => "\\*".to_string(),
        Flag::Custom(s) => s.to_string(),
    }
}

// ---- Helper: decode RFC 2047 encoded words --------------------------------

/// Decode RFC 2047 encoded-word sequences like `=?utf-8?b?SGVsbG8=?=`.
pub fn decode_rfc2047(input: &str) -> String {
    // Quick check: if there's no encoded-word marker, return as-is.
    if !input.contains("=?") {
        return input.to_string();
    }

    let mut result = String::with_capacity(input.len());
    let mut remaining = input;

    while let Some(start) = remaining.find("=?") {
        // Add any text before the encoded word.
        result.push_str(&remaining[..start]);

        let after_start = &remaining[start + 2..];
        // Find charset?encoding?text?= pattern.
        if let Some(q1) = after_start.find('?') {
            let charset = &after_start[..q1];
            let after_charset = &after_start[q1 + 1..];
            if let Some(q2) = after_charset.find('?') {
                let encoding = &after_charset[..q2];
                let after_encoding = &after_charset[q2 + 1..];
                if let Some(end) = after_encoding.find("?=") {
                    let encoded_text = &after_encoding[..end];
                    let decoded_bytes = match encoding.to_ascii_uppercase().as_str() {
                        "B" => base64::Engine::decode(
                            &base64::engine::general_purpose::STANDARD,
                            encoded_text,
                        )
                        .ok(),
                        "Q" => decode_quoted_printable_header(encoded_text),
                        _ => None,
                    };

                    if let Some(bytes) = decoded_bytes {
                        let text = decode_charset(charset, &bytes);
                        result.push_str(&text);
                    } else {
                        // Failed to decode — keep the original encoded word.
                        let full_len = 2 + q1 + 1 + q2 + 1 + end + 2;
                        result.push_str(&remaining[start..start + full_len]);
                    }

                    // Skip past the encoded word.
                    let skip = q1 + 1 + q2 + 1 + end + 2;
                    remaining = &after_start[skip..];
                    // Strip whitespace between consecutive encoded words (RFC 2047 §6.2).
                    if remaining.starts_with("=?") || remaining.trim_start().starts_with("=?") {
                        remaining = remaining.trim_start();
                    }
                    continue;
                }
            }
        }

        // Malformed encoded word — keep the `=?` and move past it.
        result.push_str("=?");
        remaining = after_start;
    }

    result.push_str(remaining);
    result
}

/// Decode quoted-printable as used in RFC 2047 headers (underscores = spaces).
pub fn decode_quoted_printable_header(input: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(input.len());
    let mut chars = input.bytes();
    while let Some(b) = chars.next() {
        match b {
            b'_' => bytes.push(b' '),
            b'=' => {
                let hi = chars.next()?;
                let lo = chars.next()?;
                let hex = [hi, lo];
                let hex_str = std::str::from_utf8(&hex).ok()?;
                let byte = u8::from_str_radix(hex_str, 16).ok()?;
                bytes.push(byte);
            }
            _ => bytes.push(b),
        }
    }
    Some(bytes)
}

/// Best-effort charset decoding. UTF-8 and Latin-1 are the most common.
pub fn decode_charset(charset: &str, bytes: &[u8]) -> String {
    match charset.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => String::from_utf8_lossy(bytes).into_owned(),
        "iso-8859-1" | "latin1" | "latin-1" => bytes.iter().map(|&b| b as char).collect(),
        // For other charsets, try UTF-8 first, then fall back to Latin-1.
        _ => String::from_utf8(bytes.to_vec())
            .unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect()),
    }
}

// ---- Helper: convert imap_proto::Address to EmailAddress ------------------

/// Text of an ENVELOPE field (subject, display name): RFC 2047 encoded words are decoded, and
/// raw 8-bit bytes (UTF-8 as Proton Mail Bridge and UTF8=ACCEPT servers send it) are read as
/// UTF-8, with invalid bytes replaced instead of dropping the whole field.
pub fn envelope_text(bytes: &[u8]) -> String {
    decode_rfc2047(&String::from_utf8_lossy(bytes))
}

pub fn imap_address_to_email(addr: &async_imap::imap_proto::types::Address<'_>) -> EmailAddress {
    let name = addr.name.as_deref().map(envelope_text);

    let mailbox = addr
        .mailbox
        .as_ref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    let host = addr
        .host
        .as_ref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");

    let address = if host.is_empty() {
        mailbox.to_string()
    } else {
        format!("{mailbox}@{host}")
    };

    EmailAddress { name, address }
}

// ---- Helper: detect attachments from BODYSTRUCTURE -----------------------

pub fn has_attachments(bs: &async_imap::imap_proto::types::BodyStructure<'_>) -> bool {
    has_attachments_in(bs, false)
}

/// `in_related`: the part sits in a multipart/related, where a part with a
/// Content-ID is a resource of the HTML (an inline image), whatever its
/// disposition says: senders mark such images "attachment" too, and the
/// reader shows them in the mail, not as attachments.
fn has_attachments_in(bs: &async_imap::imap_proto::types::BodyStructure<'_>, in_related: bool) -> bool {
    use async_imap::imap_proto::types::BodyStructure;
    match bs {
        BodyStructure::Basic { other, .. } if in_related && other.id.is_some() => false,
        BodyStructure::Basic { common, .. } => {
            // Check for explicit "attachment" disposition.
            if let Some(ref disp) = common.disposition
                && disp.ty.eq_ignore_ascii_case("attachment")
            {
                return true;
            }
            // Non-text basic parts (image, application, audio, video) are likely attachments.
            let ty = common.ty.ty.to_ascii_lowercase();
            matches!(ty.as_str(), "application" | "image" | "audio" | "video")
        }
        BodyStructure::Text { common, .. } => {
            // Text parts with "attachment" disposition count.
            if let Some(ref disp) = common.disposition {
                return disp.ty.eq_ignore_ascii_case("attachment");
            }
            false
        }
        BodyStructure::Message { body, .. } => has_attachments_in(body, false),
        BodyStructure::Multipart { common, bodies, .. } => {
            let related = common.ty.subtype.eq_ignore_ascii_case("related");
            let signed = common.ty.subtype.eq_ignore_ascii_case("signed");
            // The signature of an S/MIME or OpenPGP signed message (its
            // second part): the reader shows it as a signature status, not
            // as an attachment. A .p7s or .asc anywhere else is a file.
            bodies
                .iter()
                .enumerate()
                .filter(|&(i, b)| !(signed && i == 1 && is_signature_basic(b)))
                .any(|(_, b)| has_attachments_in(b, related))
        }
    }
}

/// Whether a body is a single detached signature part ([`is_signature_part`]).
fn is_signature_basic(bs: &async_imap::imap_proto::types::BodyStructure<'_>) -> bool {
    matches!(bs, async_imap::imap_proto::types::BodyStructure::Basic { common, .. } if is_signature_part(&common.ty.ty, &common.ty.subtype))
}

/// A detached signature part (`application/pkcs7-signature`,
/// `application/x-pkcs7-signature`, `application/pgp-signature`).
pub fn is_signature_part(ty: &str, subtype: &str) -> bool {
    ty.eq_ignore_ascii_case("application")
        && ["pkcs7-signature", "x-pkcs7-signature", "pgp-signature"].iter().any(|s| subtype.eq_ignore_ascii_case(s))
}

pub use crate::db::fetch_accounts::safe_message_id;

/// A Message-ID as a quoted IMAP string, if it is safe to send.
pub fn quoted_message_id(id: &str) -> Option<String> {
    safe_message_id(id).then(|| format!("\"{}\"", id.replace('\\', "\\\\").replace('"', "\\\"")))
}

#[cfg(test)]
mod message_id_tests {
    use super::*;

    #[test]
    fn only_printable_ascii_ids_are_searched() {
        assert_eq!(quoted_message_id("<a\"b@x>").as_deref(), Some("\"<a\\\"b@x>\""));
        for bad in ["<a@x>\r\nA1 DELETE INBOX", "<a\tb@x>", "<a b@x>", "", "<\u{e5}@x>"] {
            assert!(quoted_message_id(bad).is_none(), "{bad:?}");
        }
        assert!(!safe_message_id(&"a".repeat(999)));
    }
}

#[cfg(test)]
mod envelope_tests {
    use super::*;
    use async_imap::imap_proto::{self, types::{AttributeValue, Response}};

    /// 8-bit bytes in an ENVELOPE quoted string (#159): the response parses,
    /// and a byte that is not UTF-8 is replaced rather than dropping the name.
    #[test]
    fn invalid_utf8_in_a_display_name_is_replaced() {
        let line = b"* 1 FETCH (UID 1 ENVELOPE (NIL \"Hi \xff\" ((\"M\xc3\xbcller \xff\" NIL \"info\" \"example.com\")) NIL NIL NIL NIL NIL NIL NIL))\r\n";
        let (_, resp) = imap_proto::parser::parse_response(line).expect("parses");
        let Response::Fetch(_, attrs) = resp else { panic!("not a fetch") };
        let env = attrs
            .iter()
            .find_map(|a| if let AttributeValue::Envelope(e) = a { Some(e) } else { None })
            .expect("envelope");
        let from = imap_address_to_email(&env.from.as_ref().unwrap()[0]);
        assert_eq!(from.name.as_deref(), Some("Müller \u{fffd}"));
        assert_eq!(from.address, "info@example.com");
        assert_eq!(envelope_text(env.subject.as_deref().unwrap()), "Hi \u{fffd}");
    }
}

#[cfg(test)]
mod attachment_tests {
    use super::*;
    use async_imap::imap_proto::{self, types::{AttributeValue, Response}};

    fn structure_has_attachments(bodystructure: &str) -> bool {
        let line = format!("* 1 FETCH (BODYSTRUCTURE {bodystructure})\r\n");
        let (_, resp) = imap_proto::parser::parse_response(line.as_bytes()).expect("parses");
        let Response::Fetch(_, attrs) = resp else { panic!("not a fetch") };
        let bs = attrs
            .iter()
            .find_map(|a| if let AttributeValue::BodyStructure(bs) = a { Some(bs) } else { None })
            .expect("bodystructure");
        has_attachments(bs)
    }

    const TEXT: &str = r#"("text" "plain" ("charset" "utf-8") NIL NIL "7bit" 10 1 NIL NIL NIL NIL)"#;
    const HTML: &str = r#"("text" "html" ("charset" "utf-8") NIL NIL "7bit" 20 1 NIL NIL NIL NIL)"#;

    #[test]
    fn an_inline_image_of_the_html_is_not_an_attachment_even_marked_so() {
        // multipart/alternative(text, multipart/related(html, image with a
        // Content-ID and "attachment")), as some senders write it.
        let image = r#"("image" "png" ("name" "banner.png") "<banner@x>" NIL "base64" 100 NIL ("attachment" ("filename" "banner.png")) NIL NIL)"#;
        let bs = format!(r#"({TEXT}({HTML}{image} "related" ("boundary" "b2") NIL NIL NIL) "alternative" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(!structure_has_attachments(&bs));
    }

    #[test]
    fn a_real_attachment_still_counts() {
        let pdf = r#"("application" "pdf" ("name" "a.pdf") NIL NIL "base64" 100 NIL ("attachment" ("filename" "a.pdf")) NIL NIL)"#;
        let bs = format!(r#"({TEXT}{pdf} "mixed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
        // An image without a Content-ID in a related part is not referenced by the HTML: it counts.
        let loose = r#"("image" "png" ("name" "x.png") NIL NIL "base64" 100 NIL NIL NIL NIL)"#;
        let bs = format!(r#"({HTML}{loose} "related" ("boundary" "b2") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
    }

    #[test]
    fn the_signature_of_a_signed_message_is_not_an_attachment() {
        for (sub, name) in [("pkcs7-signature", "smime.p7s"), ("x-pkcs7-signature", "smime.p7s"), ("pgp-signature", "signature.asc")] {
            let sig = format!(r#"("application" "{sub}" ("name" "{name}") NIL NIL "base64" 100 NIL ("attachment" ("filename" "{name}")) NIL NIL)"#);
            let bs = format!(r#"(({TEXT}{HTML} "alternative" ("boundary" "b2") NIL NIL NIL){sig} "signed" ("boundary" "b1" "protocol" "application/{sub}") NIL NIL NIL)"#);
            assert!(!structure_has_attachments(&bs), "{sub}");
        }
        // A real attachment inside the signed part still counts.
        let pdf = r#"("application" "pdf" ("name" "a.pdf") NIL NIL "base64" 100 NIL ("attachment" ("filename" "a.pdf")) NIL NIL)"#;
        let sig = r#"("application" "pkcs7-signature" ("name" "smime.p7s") NIL NIL "base64" 100 NIL ("attachment" ("filename" "smime.p7s")) NIL NIL)"#;
        let bs = format!(r#"(({TEXT}{pdf} "mixed" ("boundary" "b2") NIL NIL NIL){sig} "signed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
        // A signed message forwarded inside another keeps its signature out.
        let inner = format!(r#"({TEXT}{sig} "signed" ("boundary" "b3") NIL NIL NIL)"#);
        let bs = format!(r#"({TEXT}{inner} "mixed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(!structure_has_attachments(&bs));
    }

    #[test]
    fn a_signature_file_elsewhere_is_an_attachment() {
        let sig = r#"("application" "pkcs7-signature" ("name" "smime.p7s") NIL NIL "base64" 100 NIL ("attachment" ("filename" "smime.p7s")) NIL NIL)"#;
        let asc = r#"("application" "pgp-signature" ("name" "release.asc") NIL NIL "base64" 100 NIL ("attachment" ("filename" "release.asc")) NIL NIL)"#;
        // Attached to plain mail.
        let bs = format!(r#"({TEXT}{asc} "mixed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
        // As a part of the signed part, or a third part of multipart/signed.
        let bs = format!(r#"(({TEXT}{asc} "mixed" ("boundary" "b2") NIL NIL NIL){sig} "signed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
        let bs = format!(r#"({TEXT}{sig}{asc} "signed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
        // The first part of multipart/signed is never the signature.
        let bs = format!(r#"({sig}{TEXT} "signed" ("boundary" "b1") NIL NIL NIL)"#);
        assert!(structure_has_attachments(&bs));
    }
}
