//! IMAP "modified UTF-7" mailbox names (RFC 3501 §5.1.3).
//!
//! IMAP folder names arrive encoded ("Köp" is "K&APY-p") and must be used that way in
//! IMAP commands, while Sieve `fileinto` takes plain UTF-8 names. Used where folder
//! names cross between the two.

use base64::Engine;

const ENGINE: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
    &base64::alphabet::IMAP_MUTF7,
    base64::engine::GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
);

/// Decode an IMAP mailbox name to UTF-8. Invalid sequences are kept as they are.
pub fn decode(name: &str) -> String {
    if !name.contains('&') {
        return name.to_string();
    }
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let chunk = &after[..end];
        if chunk.is_empty() {
            out.push('&');
        } else {
            let decoded = ENGINE.decode(chunk).ok().and_then(|bytes| {
                if bytes.len() % 2 != 0 {
                    return None;
                }
                let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16(&units).ok()
            });
            match decoded {
                Some(s) => out.push_str(&s),
                None => out.push_str(&rest[start..start + 1 + end + 1]),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Encode a UTF-8 mailbox name for IMAP.
pub fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending: Vec<u16> = Vec::new();
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if !pending.is_empty() {
            let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
            out.push('&');
            out.push_str(&ENGINE.encode(bytes));
            out.push('-');
            pending.clear();
        }
    };
    for ch in name.chars() {
        if (' '..='~').contains(&ch) {
            flush(&mut pending, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn round_trips() {
        assert_eq!(decode("K&APY-p"), "Köp");
        assert_eq!(encode("Köp"), "K&APY-p");
        assert_eq!(decode("A&-B"), "A&B");
        assert_eq!(encode("A&B"), "A&-B");
        for s in ["Räkningar 2026", "Åäö & co", "日本語", "plain/Sub folder"] {
            assert_eq!(decode(&encode(s)), s);
        }
        assert_eq!(decode("bad&!!-x"), "bad&!!-x");
    }
}
