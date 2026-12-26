//! How a connection to a mail server failed, readable for people and as a
//! stable code for the frontend, and the small reply checks the IMAP, SMTP
//! and LMTP code shares. The server re-exports these at `crate::error`.

use std::fmt;

/// The kind of connection failure that occurred when trying to reach a mail server.
///
/// Used inside `AuthResult::ServerUnreachable`, `ImapError::ConnectionFailed`,
/// and `SmtpError::ConnectionFailed` so that friendly messages are produced at
/// the error origin rather than forwarding raw OS/TLS error strings to clients.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectError {
    /// TCP connection was refused - wrong port or server not listening.
    ConnectionRefused,
    /// Connection attempt timed out.
    Timeout,
    /// TLS handshake failed - certificate may be invalid or untrusted.
    TlsHandshake,
    /// Server could not be reached - DNS failure, routing issue, or dropped connection.
    Unreachable,
    /// Server sent an unexpected or malformed response.
    BadServerResponse,
    /// The connection worked, but the server's response could not be parsed
    /// (a server that does not follow the IMAP grammar).
    Protocol,
}

impl ConnectError {
    /// Classify a `std::io::Error` into the appropriate variant.
    pub fn from_io(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::ConnectionRefused => ConnectError::ConnectionRefused,
            std::io::ErrorKind::TimedOut => ConnectError::Timeout,
            _ if is_imap_parse_error(e) => ConnectError::Protocol,
            _ => ConnectError::Unreachable,
        }
    }
}

/// The marker async-imap puts in the I/O error it returns when a response
/// does not parse (`"{nom error:?} during parsing of {response:?}"`).
const PARSE_MARKER: &str = " during parsing of ";

/// Whether an I/O error from async-imap is really a response it could not parse.
pub fn is_imap_parse_error(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::Other && e.to_string().contains(PARSE_MARKER)
}

/// At most this many characters of a server's response go into a log line.
const LOG_EXCERPT: usize = 200;

/// An I/O error from an IMAP connection, readable in a log line.
///
/// async-imap's parse errors hold nom's error with the unparsed input as a
/// byte array (`input: [42, 32, ...]`) and the whole response: they become
/// `unparsable IMAP response (<nom code>) at "<where it failed>" in "<response>"`,
/// both as lossy UTF-8 and cut to a couple of hundred characters. Other errors
/// are shown as they are.
pub fn describe_io(e: &std::io::Error) -> String {
    let text = e.to_string();
    let Some((nom, response)) = text.split_once(PARSE_MARKER) else {
        return text;
    };
    let code = nom
        .split_once("code: ")
        .map(|(_, rest)| rest.split(|c: char| !c.is_alphanumeric()).next().unwrap_or(""))
        .filter(|c| !c.is_empty())
        .unwrap_or("?");
    let at = nom
        .split_once("input: [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| {
            let bytes: Vec<u8> = list.split(',').filter_map(|b| b.trim().parse::<u8>().ok()).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        });
    // The response is Debug of a string: drop its quotes, keep its escapes.
    let response = response.trim().trim_start_matches('"').trim_end_matches('"');
    match at {
        Some(at) => format!(
            "unparsable IMAP response ({code}) at {:?} in \"{}\"",
            excerpt(&at),
            excerpt(response)
        ),
        None => format!("unparsable IMAP response ({code}): \"{}\"", excerpt(response)),
    }
}

/// The first `LOG_EXCERPT` characters, with an ellipsis when cut.
fn excerpt(s: &str) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(LOG_EXCERPT).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::ConnectionRefused => {
                write!(f, "Connection refused - check the server address and port")
            }
            ConnectError::Timeout => {
                write!(f, "Connection timed out - the server did not respond")
            }
            ConnectError::TlsHandshake => {
                write!(
                    f,
                    "Could not establish a secure connection - the server's TLS certificate may be invalid or untrusted"
                )
            }
            ConnectError::Unreachable => {
                write!(
                    f,
                    "Could not reach the server - check your network and server settings"
                )
            }
            ConnectError::BadServerResponse => {
                write!(f, "The server returned an unexpected response")
            }
            ConnectError::Protocol => {
                write!(
                    f,
                    "The server answered in a way Rave could not read - please report the server software it runs"
                )
            }
        }
    }
}

impl ConnectError {
    /// The error code for this failure (see [`codes`]), for the client to translate.
    pub fn code(&self) -> &'static str {
        match self {
            ConnectError::ConnectionRefused => codes::SERVER_CONNECTION_REFUSED,
            ConnectError::Timeout => codes::SERVER_TIMEOUT,
            ConnectError::TlsHandshake => codes::SERVER_TLS_FAILED,
            ConnectError::Unreachable => codes::SERVER_UNREACHABLE,
            ConnectError::BadServerResponse => codes::SERVER_BAD_RESPONSE,
            ConnectError::Protocol => codes::SERVER_PROTOCOL,
        }
    }
}

/// Whether a mail server's reply says the mailbox is over its quota (IMAP
/// `[OVERQUOTA]`, RFC 5530, or the wording servers use without it).
pub fn mentions_quota(reply: &str) -> bool {
    let lower = reply.to_ascii_lowercase();
    lower.contains("overquota") || lower.contains("quota exceeded") || lower.contains("over quota")
}

/// The codes of [`ConnectError::code`], as in the server's `error::codes`
/// (which re-exports these): a code must not change meaning once in use.
pub mod codes {
    pub const SERVER_UNREACHABLE: &str = "SERVER_UNREACHABLE";
    pub const SERVER_CONNECTION_REFUSED: &str = "SERVER_CONNECTION_REFUSED";
    pub const SERVER_TIMEOUT: &str = "SERVER_TIMEOUT";
    pub const SERVER_TLS_FAILED: &str = "SERVER_TLS_FAILED";
    pub const SERVER_BAD_RESPONSE: &str = "SERVER_BAD_RESPONSE";
    /// Connected, but the server's response could not be parsed (not IMAP as
    /// Rave reads it); worth reporting with the server software.
    pub const SERVER_PROTOCOL: &str = "SERVER_PROTOCOL";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_errors_have_distinct_codes() {
        let all = [
            ConnectError::ConnectionRefused,
            ConnectError::Timeout,
            ConnectError::TlsHandshake,
            ConnectError::Unreachable,
            ConnectError::BadServerResponse,
            ConnectError::Protocol,
        ];
        let codes: std::collections::HashSet<_> = all.iter().map(ConnectError::code).collect();
        assert_eq!(codes.len(), all.len());
        assert_eq!(ConnectError::Unreachable.code(), "SERVER_UNREACHABLE");
    }

    /// An I/O error as async-imap makes it for a response that does not parse.
    fn parse_error(input: &[u8], response: &str) -> std::io::Error {
        std::io::Error::other(format!(
            "Error(Error {{ input: {input:?}, code: Tag }}) during parsing of {:?}",
            response
        ))
    }

    #[test]
    fn a_response_that_does_not_parse_is_a_protocol_error() {
        let e = parse_error(b"(FLAGS \\Seen)\r\n", "* 1 FETCH (UID 7 FLAGS \\Seen)\r\n");
        assert_eq!(ConnectError::from_io(&e), ConnectError::Protocol);
        assert_eq!(ConnectError::from_io(&e).code(), "SERVER_PROTOCOL");
        assert_ne!(ConnectError::from_io(&e).code(), codes::SERVER_UNREACHABLE);
        // A lost connection is still unreachable.
        let eof = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "bytes remaining in stream");
        assert_eq!(ConnectError::from_io(&eof), ConnectError::Unreachable);
    }

    #[test]
    fn parse_errors_are_logged_as_text_not_bytes() {
        let e = parse_error(b"FLAGS \\Seen)", "* 1 FETCH (UID 7 FLAGS \\Seen)");
        let text = describe_io(&e);
        assert!(text.starts_with("unparsable IMAP response (Tag) at "), "{text}");
        assert!(text.contains("FLAGS"), "{text}");
        assert!(!text.contains("[70, 76"), "{text}");
        // Long responses are cut, invalid UTF-8 is replaced.
        let long = parse_error(&[0xff, b'x'], &"y".repeat(5000));
        let text = describe_io(&long);
        assert!(text.len() < 600, "{}", text.len());
        assert!(text.contains('\u{fffd}') && text.ends_with("...\""), "{text}");
        // Other errors are shown as they are.
        assert_eq!(describe_io(&std::io::Error::other("dns failure")), "dns failure");
    }

    #[test]
    fn connect_error_from_io_connection_refused() {
        let e = std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused");
        assert_eq!(ConnectError::from_io(&e), ConnectError::ConnectionRefused);
    }

    #[test]
    fn connect_error_from_io_timed_out() {
        let e = std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out");
        assert_eq!(ConnectError::from_io(&e), ConnectError::Timeout);
    }

    #[test]
    fn connect_error_from_io_other_is_unreachable() {
        let e = std::io::Error::other("dns failure");
        assert_eq!(ConnectError::from_io(&e), ConnectError::Unreachable);
    }

    #[test]
    fn connect_error_display_messages_are_user_friendly() {
        let cases = [
            (ConnectError::ConnectionRefused, "Connection refused"),
            (ConnectError::Timeout, "Connection timed out"),
            (ConnectError::TlsHandshake, "Could not establish a secure connection"),
            (ConnectError::Unreachable, "Could not reach the server"),
            (ConnectError::BadServerResponse, "The server returned an unexpected response"),
        ];
        for (variant, expected_prefix) in cases {
            let msg = variant.to_string();
            assert!(
                msg.starts_with(expected_prefix),
                "expected '{msg}' to start with '{expected_prefix}'"
            );
        }
    }

    #[test]
    fn quota_replies_are_recognised() {
        assert!(mentions_quota("NO [OVERQUOTA] Quota exceeded (mailbox for user is full)"));
        assert!(mentions_quota("Mailbox is over quota"));
        assert!(!mentions_quota("NO [ALREADYEXISTS] Mailbox exists"));
    }
}
