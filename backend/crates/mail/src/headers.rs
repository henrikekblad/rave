//! Header lines Rave adds to fetched mail and reads back, and the addresses
//! read from a header block: plain functions on bytes, which the IMAP
//! client's header sync and the fetch code share. The server re-exports
//! them in `fetch::deliver`, `fetch::source` and `fetch::matching`.

/// The header line added at the top: printable ASCII only, no line breaks.
pub fn fetched_from_header(account_name: &str) -> Vec<u8> {
    format!("X-Rave-Fetched-From: {}\r\n", fetched_from_value(account_name)).into_bytes()
}

/// The header with the delivery's trust token, right below
/// `X-Rave-Fetched-From`.
pub const TOKEN_HEADER: &str = "X-Rave-Fetch-Token";

/// The lines added at the top of a fetched message: the account's name and,
/// with one, the delivery's trust token (hex, as the ledger makes it).
pub fn fetched_headers(account_name: &str, token: Option<&str>) -> Vec<u8> {
    let mut out = fetched_from_header(account_name);
    if let Some(t) = token.filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric())) {
        out.extend(format!("{TOKEN_HEADER}: {t}\r\n").into_bytes());
    }
    out
}

pub use rave_db::fetch_accounts::fetched_from_value;

/// The `X-Rave-Fetched-From` value in a header block (the first one), or ""
/// when it has none: the message arrived directly. Only the header section
/// is read.
pub fn fetched_from_in(headers: &[u8]) -> String {
    let text = String::from_utf8_lossy(headers);
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("X-Rave-Fetched-From")
        {
            return fetched_from_value(value);
        }
    }
    String::new()
}

/// The address in a From header (`Name <a@b>` → `a@b`), lower case.
pub fn sender_address(from: &str) -> String {
    let inner = match (from.rfind('<'), from.rfind('>')) {
        (Some(a), Some(b)) if a < b => &from[a + 1..b],
        _ => from,
    };
    inner.trim().trim_matches('"').to_lowercase()
}

/// The `Delivered-To` and `X-Original-To` addresses of a header block, top to
/// bottom (folded lines joined). Only the header section is read.
pub fn envelope_recipients_in(headers: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(headers);
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    fields
        .into_iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("Delivered-To") || name.eq_ignore_ascii_case("X-Original-To"))
        .map(|(_, value)| sender_address(&value))
        .filter(|a| !a.is_empty())
        .collect()
}
