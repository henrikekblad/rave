//! SMTP: sending a message ([`client`]), its errors and the message types.
//! The identities' own outgoing servers (their settings, checks and
//! passwords) stay in the server's `smtp::identity`.

pub mod client;
pub mod error;
pub mod types;

/// Outgoing servers of the providers that share their login with IMAP, for
/// an identity sending through a connected account: (host, port, security).
pub fn provider_smtp(imap_host: &str) -> Option<(&'static str, u16, &'static str)> {
    match imap_host.to_ascii_lowercase().as_str() {
        "imap.gmail.com" => Some(("smtp.gmail.com", 465, "tls")),
        "outlook.office365.com" | "imap-mail.outlook.com" => Some(("smtp.office365.com", 587, "starttls")),
        "imap.mail.me.com" => Some(("smtp.mail.me.com", 587, "starttls")),
        "imap.mail.yahoo.com" => Some(("smtp.mail.yahoo.com", 465, "tls")),
        "imap.fastmail.com" => Some(("smtp.fastmail.com", 465, "tls")),
        _ => None,
    }
}
