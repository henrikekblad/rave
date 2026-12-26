//! Attachments of a message from its BODYSTRUCTURE, so the search index can
//! fetch only the parts it reads (`BODY.PEEK[2]`, ...) instead of the whole
//! message, and decode them (base64, quoted-printable) itself.

use async_imap::imap_proto::types::{BodyContentCommon, BodyContentSinglePart, BodyStructure, ContentEncoding};
use base64::Engine;

use super::parse::decode_rfc2047;

/// One attachment found in a BODYSTRUCTURE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartInfo {
    /// IMAP section, e.g. `2` or `1.3`.
    pub section: String,
    /// `type/subtype`, lower case.
    pub content_type: String,
    pub filename: Option<String>,
    pub content_id: Option<String>,
    /// Size once decoded (estimated from the encoded size).
    pub size: u64,
    pub encoding: Encoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Base64,
    QuotedPrintable,
    /// 7bit, 8bit, binary: as is.
    Identity,
}

/// The attachments in a BODYSTRUCTURE, in order. `None` for a message that
/// is a single non-text part (the whole message is the attachment: fetch it
/// as a whole).
pub fn attachment_parts(bs: &BodyStructure<'_>) -> Option<Vec<PartInfo>> {
    if !matches!(bs, BodyStructure::Multipart { .. }) {
        return if is_attachment(bs, true) { None } else { Some(Vec::new()) };
    }
    let mut out = Vec::new();
    walk(bs, "", &mut out);
    Some(out)
}

fn walk(bs: &BodyStructure<'_>, section: &str, out: &mut Vec<PartInfo>) {
    match bs {
        BodyStructure::Multipart { bodies, .. } => {
            for (i, body) in bodies.iter().enumerate() {
                let child = if section.is_empty() { (i + 1).to_string() } else { format!("{section}.{}", i + 1) };
                walk(body, &child, out);
            }
        }
        BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. } | BodyStructure::Message { common, other, .. } => {
            if is_attachment(bs, false) {
                out.push(part_info(section, common, other));
            }
        }
    }
}

/// Text parts are the message body unless they are marked as an attachment or
/// have a file name; other parts (application, image, an attached message)
/// are attachments.
fn is_attachment(bs: &BodyStructure<'_>, top_level: bool) -> bool {
    match bs {
        BodyStructure::Multipart { .. } => false,
        BodyStructure::Text { common, .. } => {
            common.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment")) || filename(common).is_some()
        }
        BodyStructure::Message { .. } => !top_level,
        BodyStructure::Basic { common, .. } => {
            let ty = common.ty.ty.to_ascii_lowercase();
            ty != "multipart" && !(top_level && ty == "text")
        }
    }
}

fn part_info(section: &str, common: &BodyContentCommon<'_>, other: &BodyContentSinglePart<'_>) -> PartInfo {
    let encoding = match other.transfer_encoding {
        ContentEncoding::Base64 => Encoding::Base64,
        ContentEncoding::QuotedPrintable => Encoding::QuotedPrintable,
        _ => Encoding::Identity,
    };
    let octets = u64::from(other.octets);
    let size = match encoding {
        Encoding::Base64 => octets / 4 * 3,
        _ => octets,
    };
    let content_type = format!("{}/{}", common.ty.ty, common.ty.subtype).to_ascii_lowercase();
    let mut filename = filename(common);
    if filename.is_none() && content_type == "message/rfc822" {
        filename = Some("message.eml".to_string());
    }
    PartInfo {
        section: section.to_string(),
        content_type,
        filename,
        content_id: other.id.as_deref().map(|id| id.trim_matches(|c| c == '<' || c == '>').to_string()),
        size,
        encoding,
    }
}

/// The file name from Content-Disposition (`filename`, RFC 2231 `filename*`
/// with continuations) or Content-Type (`name`), RFC 2047 words decoded.
fn filename(common: &BodyContentCommon<'_>) -> Option<String> {
    let from = |params: Option<&Vec<(std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>)>>, key: &str| -> Option<String> {
        let params = params?;
        let get = |k: &str| params.iter().find(|(pk, _)| pk.eq_ignore_ascii_case(k)).map(|(_, v)| v.to_string());
        if let Some(v) = get(key) {
            return Some(decode_rfc2047(&v));
        }
        if let Some(v) = get(&format!("{key}*")) {
            return Some(decode_rfc2231(&v, true));
        }
        // Continuations: name*0*=utf-8''..., name*1*=...
        let mut joined = String::new();
        let mut encoded = false;
        for i in 0.. {
            if let Some(v) = get(&format!("{key}*{i}*")) {
                encoded |= i == 0;
                joined.push_str(&v);
            } else if let Some(v) = get(&format!("{key}*{i}")) {
                joined.push_str(&v);
            } else {
                break;
            }
        }
        (!joined.is_empty()).then(|| if encoded { decode_rfc2231(&joined, true) } else { joined })
    };
    from(common.disposition.as_ref().and_then(|d| d.params.as_ref()), "filename")
        .or_else(|| from(common.ty.params.as_ref(), "name"))
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
}

/// `charset'language'percent-encoded` (RFC 2231), read as UTF-8 (Latin-1 for
/// a declared ISO-8859-1).
fn decode_rfc2231(value: &str, with_charset: bool) -> String {
    let (charset, rest) = match (with_charset, value.splitn(3, '\'').collect::<Vec<_>>().as_slice()) {
        (true, [charset, _lang, rest]) => (charset.to_ascii_lowercase(), *rest),
        _ => (String::new(), value),
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(h), Some(l)) = (hex(raw[i + 1]), hex(raw[i + 2]))
        {
            bytes.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    if charset == "iso-8859-1" || charset == "latin1" {
        bytes.iter().map(|&b| b as char).collect()
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Decode a part's content transfer encoding.
pub fn decode(data: &[u8], encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Identity => data.to_vec(),
        Encoding::Base64 => {
            let clean: Vec<u8> = data.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
            let engine = base64::engine::GeneralPurpose::new(
                &base64::alphabet::STANDARD,
                base64::engine::GeneralPurposeConfig::new()
                    .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
                    .with_decode_allow_trailing_bits(true),
            );
            engine.decode(&clean).unwrap_or_default()
        }
        Encoding::QuotedPrintable => decode_qp(data),
    }
}

fn decode_qp(data: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'=' {
            // Soft line break.
            if data.get(i + 1) == Some(&b'\r') && data.get(i + 2) == Some(&b'\n') {
                i += 3;
                continue;
            }
            if data.get(i + 1) == Some(&b'\n') {
                i += 2;
                continue;
            }
            if let (Some(h), Some(l)) = (data.get(i + 1).and_then(|&b| hex(b)), data.get(i + 2).and_then(|&b| hex(b))) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::imap_proto::types::{AttributeValue, Response};

    fn structure_of(fetch: &[u8], check: impl FnOnce(&BodyStructure<'_>)) {
        let (_, response) = async_imap::imap_proto::parser::parse_response(fetch).expect("a FETCH response");
        let Response::Fetch(_, attrs) = response else { panic!("not a FETCH") };
        let bs = attrs
            .iter()
            .find_map(|a| match a {
                AttributeValue::BodyStructure(bs) => Some(bs),
                _ => None,
            })
            .expect("BODYSTRUCTURE");
        check(bs);
    }

    #[test]
    fn finds_attachments_in_a_multipart_message() {
        // text + html alternative, a PDF, an inline image, a .docx with an
        // RFC 2231 name, and an attached message.
        let fetch = b"* 1 FETCH (UID 7 BODYSTRUCTURE (((\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" 10 1 NIL NIL NIL NIL)(\"text\" \"html\" (\"charset\" \"utf-8\") NIL NIL \"quoted-printable\" 20 1 NIL NIL NIL NIL) \"alternative\" (\"boundary\" \"b2\") NIL NIL NIL)(\"application\" \"pdf\" (\"name\" \"=?utf-8?q?offert_=C3=A5r.pdf?=\") NIL NIL \"base64\" 4000 NIL (\"attachment\" (\"filename\" \"=?utf-8?q?offert_=C3=A5r.pdf?=\")) NIL NIL)(\"image\" \"png\" NIL \"<logo@x>\" NIL \"base64\" 400 NIL (\"inline\" NIL) NIL NIL)(\"application\" \"octet-stream\" NIL NIL NIL \"base64\" 800 NIL (\"attachment\" (\"filename*\" \"utf-8''r%C3%A4kning.docx\")) NIL NIL)(\"message\" \"rfc822\" NIL NIL NIL \"7bit\" 300 (NIL \"Fwd\" NIL NIL NIL NIL NIL NIL NIL NIL) (\"text\" \"plain\" NIL NIL NIL \"7bit\" 5 1 NIL NIL NIL NIL) 10 NIL NIL NIL NIL) \"mixed\" (\"boundary\" \"b1\") NIL NIL NIL))\r\n";
        structure_of(fetch, |bs| {
            let parts = attachment_parts(bs).expect("multipart");
            let summary: Vec<(&str, &str, Option<&str>, u64)> =
                parts.iter().map(|p| (p.section.as_str(), p.content_type.as_str(), p.filename.as_deref(), p.size)).collect();
            assert_eq!(
                summary,
                [
                    ("2", "application/pdf", Some("offert år.pdf"), 3000),
                    ("3", "image/png", None, 300),
                    ("4", "application/octet-stream", Some("räkning.docx"), 600),
                    ("5", "message/rfc822", Some("message.eml"), 300),
                ]
            );
            assert_eq!(parts[1].content_id.as_deref(), Some("logo@x"));
            assert_eq!(parts[0].encoding, Encoding::Base64);
        });
    }

    #[test]
    fn single_part_messages() {
        structure_of(b"* 1 FETCH (BODYSTRUCTURE (\"text\" \"plain\" NIL NIL NIL \"7bit\" 10 1 NIL NIL NIL NIL))\r\n", |bs| {
            assert_eq!(attachment_parts(bs), Some(vec![]));
        });
        structure_of(b"* 1 FETCH (BODYSTRUCTURE (\"application\" \"pdf\" NIL NIL NIL \"base64\" 400 NIL NIL NIL NIL))\r\n", |bs| {
            assert_eq!(attachment_parts(bs), None, "the whole message is the attachment");
        });
    }

    #[test]
    fn decodes_transfer_encodings() {
        assert_eq!(decode(b"aGVs\r\nbG8=", Encoding::Base64), b"hello");
        assert_eq!(decode(b"aGVsbG8", Encoding::Base64), b"hello", "missing padding");
        assert_eq!(decode(b"r=C3=A4k=\r\nning", Encoding::QuotedPrintable), "räkning".as_bytes());
        assert_eq!(decode(b"a=ZZ", Encoding::QuotedPrintable), b"a=ZZ");
        assert_eq!(decode_rfc2231("iso-8859-1''r%E4k", true), "räk");
    }
}
