//! Find the IMAP server of an email address, so the user only types the
//! address (Settings → Other accounts → Add).
//!
//! Tried in order, each with a short timeout:
//! 1. Thunderbird's ISPDB, `https://autoconfig.thunderbird.net/v1.1/<domain>`
//!    (the big providers and many local ones: One.com, Loopia, Binero, ...);
//! 2. the domain's own `https://autoconfig.<domain>/mail/config-v1.1.xml` and
//!    `https://<domain>/.well-known/autoconfig/mail/config-v1.1.xml`;
//! 3. DNS SRV `_imaps._tcp.<domain>`, then `_imap._tcp.<domain>` (RFC 6186).
//!
//! If none answers, the user fills in the server by hand. The HTTP lookups go
//! to hosts named by user input, so they are guarded against SSRF: https only,
//! no redirects, every address the name resolves to must be public, at most
//! 256 KB read, 5 s per request.

use std::time::Duration;

use serde::Serialize;

use super::remote::Security;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BYTES: usize = 256 * 1024;

/// What was found for an address.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Found {
    /// "ispdb", "autoconfig", "srv" or "provider".
    pub source: &'static str,
    pub host: String,
    pub port: u16,
    pub security: &'static str,
    pub username: String,
}

/// The answer to an autoconfig request.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Autoconfig {
    pub server: Option<Found>,
    /// The outgoing (SMTP) server, for an identity sending through the account.
    pub smtp: Option<Found>,
    /// A known provider: "google", "microsoft", "icloud", "yahoo".
    pub provider: Option<&'static str>,
    /// What to tell the user about logging in: "app_password" (Google,
    /// iCloud, Yahoo), "oauth" (Microsoft accepts nothing else), or none.
    pub hint: Option<&'static str>,
}

/// The provider of an address or IMAP host, by name.
pub fn provider_of(domain: &str, host: Option<&str>) -> Option<&'static str> {
    let d = domain.to_ascii_lowercase();
    let h = host.unwrap_or("").to_ascii_lowercase();
    if ["gmail.com", "googlemail.com"].contains(&d.as_str()) || h == "imap.gmail.com" {
        Some("google")
    } else if ["outlook.com", "hotmail.com", "live.com", "msn.com", "outlook.se", "hotmail.se", "live.se"].contains(&d.as_str())
        || d.starts_with("hotmail.")
        || d.starts_with("outlook.")
        || h == "outlook.office365.com"
        || h.ends_with(".outlook.com")
    {
        Some("microsoft")
    } else if ["icloud.com", "me.com", "mac.com"].contains(&d.as_str()) || h == "imap.mail.me.com" {
        Some("icloud")
    } else if d.starts_with("yahoo.") || d == "ymail.com" || h.ends_with("mail.yahoo.com") {
        Some("yahoo")
    } else {
        None
    }
}

fn hint_for(provider: Option<&str>) -> Option<&'static str> {
    match provider {
        Some("microsoft") => Some("oauth"),
        Some("google" | "icloud" | "yahoo") => Some("app_password"),
        _ => None,
    }
}

/// The text of the first `<tag>…</tag>` in `xml`, trimmed.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(xml[start..end].trim())
}

/// The IMAP server in a Thunderbird autoconfig file (`clientConfig`): the
/// first `incomingServer type="imap"`, preferring TLS over STARTTLS.
pub fn parse_config(xml: &str, email: &str) -> Option<(String, u16, Security, String)> {
    parse_servers(xml, email, "incomingServer", "imap")
}

/// The SMTP server in an autoconfig file (`outgoingServer type="smtp"`).
pub fn parse_smtp(xml: &str, email: &str) -> Option<(String, u16, Security, String)> {
    parse_servers(xml, email, "outgoingServer", "smtp")
}

fn parse_servers(xml: &str, email: &str, element: &str, kind: &str) -> Option<(String, u16, Security, String)> {
    let (local, domain) = email.split_once('@')?;
    let mut best: Option<(String, u16, Security, String)> = None;
    let mut rest = xml;
    let (open_tag, close_tag) = (format!("<{element}"), format!("</{element}>"));
    let (type_dq, type_sq) = (format!("type=\"{kind}\""), format!("type='{kind}'"));
    while let Some(pos) = rest.find(&open_tag) {
        let block_start = pos;
        let Some(end_rel) = rest[block_start..].find(&close_tag) else { break };
        let block = &rest[block_start..block_start + end_rel];
        rest = &rest[block_start + end_rel + 1..];
        let head = &block[..block.find('>').unwrap_or(block.len())];
        if !head.contains(&type_dq) && !head.contains(&type_sq) {
            continue;
        }
        let (Some(host), Some(port)) = (tag(block, "hostname"), tag(block, "port").and_then(|p| p.parse::<u16>().ok())) else {
            continue;
        };
        let security = match tag(block, "socketType").unwrap_or("SSL").to_ascii_uppercase().as_str() {
            "SSL" | "TLS" => Security::Tls,
            "STARTTLS" => Security::StartTls,
            _ => continue, // plain: never offered
        };
        let username = tag(block, "username")
            .unwrap_or("%EMAILADDRESS%")
            .replace("%EMAILADDRESS%", email)
            .replace("%EMAILLOCALPART%", local)
            .replace("%EMAILDOMAIN%", domain);
        let host = host.replace("%EMAILDOMAIN%", domain);
        let better = match &best {
            None => true,
            Some(b) => b.2 != Security::Tls && security == Security::Tls,
        };
        if better {
            best = Some((host, port, security, username));
        }
    }
    best
}

fn http_client() -> Option<reqwest::Client> {
    crate::net_guard::guarded_client()
        .timeout(TIMEOUT)
        .connect_timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .user_agent("Rave webmail autoconfig")
        .build()
        .ok()
}

/// GET an https URL, at most `MAX_BYTES` of it, as text.
async fn get_text(client: &reqwest::Client, url: &str) -> Option<String> {
    let mut resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = tokio::time::timeout(TIMEOUT, resp.chunk()).await.ok()?.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            return None;
        }
    }
    String::from_utf8(body).ok()
}

/// A domain we may put into URLs and DNS names: letters, digits, dots, dashes,
/// and not an IP address in any spelling (reqwest connects to an IP literal
/// without asking the guarded resolver, and `0x7f.1` or `127.1` parse as IPv4).
pub fn valid_domain(domain: &str) -> bool {
    let last = domain.rsplit('.').next().unwrap_or("");
    let looks_numeric = last.chars().all(|c| c.is_ascii_digit()) || last.to_ascii_lowercase().starts_with("0x");
    domain.parse::<std::net::IpAddr>().is_err()
        && !looks_numeric
        && !domain.is_empty()
        && domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Look the address up. `None` for an address we cannot use.
pub async fn lookup(email: &str) -> Option<Autoconfig> {
    let email = email.trim();
    let (_, domain) = email.rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    if !valid_domain(&domain) {
        return None;
    }
    let mut server = None;
    let mut smtp = None;
    if let Some(client) = http_client() {
        let urls = [
            ("ispdb", format!("https://autoconfig.thunderbird.net/v1.1/{domain}")),
            ("autoconfig", format!("https://autoconfig.{domain}/mail/config-v1.1.xml?emailaddress={}", urlencode(email))),
            ("autoconfig", format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml")),
        ];
        for (source, url) in urls {
            if let Some(xml) = get_text(&client, &url).await
                && let Some((host, port, security, username)) = parse_config(&xml, email)
            {
                server = Some(Found { source, host, port, security: security.as_str(), username });
                smtp = parse_smtp(&xml, email)
                    .map(|(host, port, security, username)| Found { source, host, port, security: security.as_str(), username });
                break;
            }
        }
    }
    if server.is_none() {
        for (name, security) in [(format!("_imaps._tcp.{domain}"), Security::Tls), (format!("_imap._tcp.{domain}"), Security::StartTls)] {
            if let Some((host, port)) = srv::lookup(&name).await {
                server = Some(Found { source: "srv", host, port, security: security.as_str(), username: email.to_string() });
                break;
            }
        }
    }
    if smtp.is_none()
        && let Some((host, port, security)) = server.as_ref().and_then(|s| crate::smtp::provider_smtp(&s.host))
    {
        smtp = Some(Found { source: "provider", host: host.into(), port, security, username: email.to_string() });
    }
    if smtp.is_none() {
        for (name, security) in [(format!("_submissions._tcp.{domain}"), Security::Tls), (format!("_submission._tcp.{domain}"), Security::StartTls)] {
            if let Some((host, port)) = srv::lookup(&name).await {
                smtp = Some(Found { source: "srv", host, port, security: security.as_str(), username: email.to_string() });
                break;
            }
        }
    }
    let provider = provider_of(&domain, server.as_ref().map(|s| s.host.as_str()));
    Some(Autoconfig { server, smtp, provider, hint: hint_for(provider) })
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// A minimal DNS SRV lookup over UDP against the system's resolver (no
/// resolver library in the build), for RFC 6186.
pub mod srv {
    use std::time::Duration;

    /// The first nameserver in /etc/resolv.conf.
    fn nameserver() -> Option<std::net::SocketAddr> {
        let conf = std::fs::read_to_string("/etc/resolv.conf").ok()?;
        conf.lines().find_map(|l| {
            let ip = l.trim().strip_prefix("nameserver")?.trim();
            let ip: std::net::IpAddr = ip.split('%').next()?.parse().ok()?;
            Some(std::net::SocketAddr::new(ip, 53))
        })
    }

    #[cfg(test)]
    pub fn query(id: u16, name: &str) -> Vec<u8> {
        query_typed(id, name, 33)
    }

    /// A query for `qtype` (33 SRV, 16 TXT). TXT queries announce EDNS0 with a
    /// 1232-byte UDP payload, so DMARC and BIMI records over 512 bytes fit.
    pub fn query_typed(id: u16, name: &str, qtype: u16) -> Vec<u8> {
        let edns = qtype == 16;
        let mut q = Vec::with_capacity(64);
        q.extend_from_slice(&id.to_be_bytes());
        // RD, 1 question, and the OPT record as additional for EDNS0.
        q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, u8::from(edns)]);
        for label in name.trim_end_matches('.').split('.') {
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.push(0); // root
        q.extend_from_slice(&qtype.to_be_bytes());
        q.extend_from_slice(&[0, 1]); // QCLASS IN
        if edns {
            // OPT: root name, type 41, payload 1232, no extended flags, no data.
            q.extend_from_slice(&[0, 0, 41, 0x04, 0xD0, 0, 0, 0, 0, 0, 0]);
        }
        q
    }

    /// Read a (possibly compressed) name at `pos`; returns it and the position after it.
    fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
        let mut labels = Vec::new();
        let mut end = None;
        for _ in 0..64 {
            let len = *msg.get(pos)? as usize;
            if len == 0 {
                return Some((labels.join("."), end.unwrap_or(pos + 1)));
            }
            if len & 0xc0 == 0xc0 {
                let ptr = ((len & 0x3f) << 8) | *msg.get(pos + 1)? as usize;
                end.get_or_insert(pos + 2);
                pos = ptr;
                continue;
            }
            labels.push(String::from_utf8_lossy(msg.get(pos + 1..pos + 1 + len)?).to_string());
            pos += 1 + len;
        }
        None
    }

    /// The best SRV target of an answer (lowest priority, then highest weight),
    /// unless it is "." (service not offered).
    pub fn parse(id: u16, msg: &[u8]) -> Option<(String, u16)> {
        if msg.len() < 12 || u16::from_be_bytes([msg[0], msg[1]]) != id || msg[3] & 0x0f != 0 {
            return None;
        }
        let qd = u16::from_be_bytes([msg[4], msg[5]]);
        let an = u16::from_be_bytes([msg[6], msg[7]]);
        let mut pos = 12;
        for _ in 0..qd {
            pos = read_name(msg, pos)?.1 + 4;
        }
        let mut best: Option<(u16, u16, String, u16)> = None;
        for _ in 0..an {
            let (_, p) = read_name(msg, pos)?;
            let rtype = u16::from_be_bytes([*msg.get(p)?, *msg.get(p + 1)?]);
            let rdlen = u16::from_be_bytes([*msg.get(p + 8)?, *msg.get(p + 9)?]) as usize;
            let rdata = p + 10;
            if rtype == 33 {
                let prio = u16::from_be_bytes([*msg.get(rdata)?, *msg.get(rdata + 1)?]);
                let weight = u16::from_be_bytes([*msg.get(rdata + 2)?, *msg.get(rdata + 3)?]);
                let port = u16::from_be_bytes([*msg.get(rdata + 4)?, *msg.get(rdata + 5)?]);
                let (target, _) = read_name(msg, rdata + 6)?;
                if best.as_ref().is_none_or(|b| prio < b.0 || (prio == b.0 && weight > b.1)) {
                    best = Some((prio, weight, target, port));
                }
            }
            pos = rdata + rdlen;
        }
        let (_, _, target, port) = best?;
        (!target.is_empty() && port != 0).then_some((target, port))
    }

    pub async fn lookup(name: &str) -> Option<(String, u16)> {
        let (id, msg) = exchange(name, 33).await.ok()?;
        parse(id, &msg)
    }

    /// Why a TXT lookup gave no answer: the name has none (NXDOMAIN or no TXT),
    /// or the lookup itself failed (no resolver, timeout, truncated, SERVFAIL).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TxtError {
        Failed,
    }

    /// The TXT records at `name`, each with its strings joined. `Ok(vec![])`
    /// when there are none (NXDOMAIN or NOERROR without TXT).
    pub async fn txt(name: &str) -> Result<Vec<String>, TxtError> {
        let (id, msg) = exchange(name, 16).await.map_err(|_| TxtError::Failed)?;
        parse_txt(id, &msg)
    }

    async fn exchange(name: &str, qtype: u16) -> Result<(u16, Vec<u8>), ()> {
        let server = nameserver().ok_or(())?;
        let bind = if server.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
        let sock = tokio::net::UdpSocket::bind(bind).await.map_err(|_| ())?;
        let id: u16 = rand::random();
        sock.send_to(&query_typed(id, name, qtype), server).await.map_err(|_| ())?;
        let mut buf = vec![0u8; 1500];
        let (n, from) = tokio::time::timeout(Duration::from_secs(3), sock.recv_from(&mut buf))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if from != server {
            return Err(());
        }
        buf.truncate(n);
        Ok((id, buf))
    }

    /// The TXT answers of a response (see [`txt`]).
    pub fn parse_txt(id: u16, msg: &[u8]) -> Result<Vec<String>, TxtError> {
        if msg.len() < 12 || u16::from_be_bytes([msg[0], msg[1]]) != id {
            return Err(TxtError::Failed);
        }
        // Truncated: the records did not fit; better none than half of them.
        if msg[2] & 0x02 != 0 {
            return Err(TxtError::Failed);
        }
        match msg[3] & 0x0f {
            0 => {}
            3 => return Ok(Vec::new()), // NXDOMAIN
            _ => return Err(TxtError::Failed),
        }
        let qd = u16::from_be_bytes([msg[4], msg[5]]);
        let an = u16::from_be_bytes([msg[6], msg[7]]);
        let mut pos = 12;
        for _ in 0..qd {
            pos = read_name(msg, pos).ok_or(TxtError::Failed)?.1 + 4;
        }
        let mut out = Vec::new();
        for _ in 0..an {
            let (_, p) = read_name(msg, pos).ok_or(TxtError::Failed)?;
            let field = |i: usize| msg.get(i).copied().ok_or(TxtError::Failed);
            let rtype = u16::from_be_bytes([field(p)?, field(p + 1)?]);
            let rdlen = u16::from_be_bytes([field(p + 8)?, field(p + 9)?]) as usize;
            let rdata = p + 10;
            let data = msg.get(rdata..rdata + rdlen).ok_or(TxtError::Failed)?;
            if rtype == 16 {
                let mut text = Vec::new();
                let mut i = 0;
                while i < data.len() {
                    let len = data[i] as usize;
                    text.extend_from_slice(data.get(i + 1..i + 1 + len).ok_or(TxtError::Failed)?);
                    i += 1 + len;
                }
                out.push(String::from_utf8_lossy(&text).into_owned());
            }
            pos = rdata + rdlen;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISPDB_GMAIL: &str = r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="googlemail.com">
    <incomingServer type="pop3">
      <hostname>pop.gmail.com</hostname><port>995</port><socketType>SSL</socketType>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap.gmail.com</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username>
      <authentication>OAuth2</authentication>
      <authentication>password-cleartext</authentication>
    </incomingServer>
  </emailProvider>
</clientConfig>"#;

    #[test]
    fn reads_the_imap_server_of_an_autoconfig_file() {
        let (host, port, sec, user) = parse_config(ISPDB_GMAIL, "anna@gmail.com").unwrap();
        assert_eq!((host.as_str(), port, sec, user.as_str()), ("imap.gmail.com", 993, Security::Tls, "anna@gmail.com"));
        let starttls = r#"<incomingServer type="imap"><hostname>mail.%EMAILDOMAIN%</hostname><port>143</port>
            <socketType>STARTTLS</socketType><username>%EMAILLOCALPART%</username></incomingServer>"#;
        let (host, port, sec, user) = parse_config(starttls, "bo@example.se").unwrap();
        assert_eq!((host.as_str(), port, sec, user.as_str()), ("mail.example.se", 143, Security::StartTls, "bo"));
        let plain = r#"<incomingServer type="imap"><hostname>h</hostname><port>143</port><socketType>plain</socketType></incomingServer>"#;
        assert!(parse_config(plain, "a@b.se").is_none(), "unencrypted servers are never suggested");
    }

    #[test]
    fn reads_the_smtp_server_too() {
        let xml = r#"<outgoingServer type="smtp"><hostname>smtp.gmail.com</hostname><port>465</port>
            <socketType>SSL</socketType><username>%EMAILADDRESS%</username></outgoingServer>"#;
        let (host, port, sec, user) = parse_smtp(xml, "anna@gmail.com").unwrap();
        assert_eq!((host.as_str(), port, sec, user.as_str()), ("smtp.gmail.com", 465, Security::Tls, "anna@gmail.com"));
        assert!(parse_config(xml, "anna@gmail.com").is_none());
    }

    #[test]
    fn providers_and_hints() {
        assert_eq!(provider_of("hotmail.com", None), Some("microsoft"));
        assert_eq!(provider_of("work.se", Some("outlook.office365.com")), Some("microsoft"));
        assert_eq!(provider_of("work.example", Some("imap.gmail.com")), Some("google"));
        assert_eq!(hint_for(provider_of("icloud.com", None)), Some("app_password"));
        assert_eq!(provider_of("loopia.se", None), None);
    }

    #[test]
    fn domains_are_checked() {
        assert!(valid_domain("example.com"));
        assert!(!valid_domain("localhost"));
        assert!(!valid_domain("a/b.com"));
        assert!(!valid_domain("evil.com:8080"));
        // IP literals in any spelling.
        for ip in ["10.0.0.1", "127.1", "0x7f.1", "0x7f000001.0X1", "1.2.3.4", "169.254.169.254"] {
            assert!(!valid_domain(ip), "{ip}");
        }
        assert!(valid_domain("mail.0xide.com"));
    }

    #[tokio::test]
    async fn bad_addresses_are_refused() {
        assert!(lookup("no-at-sign").await.is_none());
        assert!(lookup("a@127.0.0.1:80/x").await.is_none());
    }

    #[test]
    fn srv_answers_are_parsed() {
        let id = 0x1234;
        let mut msg = srv::query(id, "_imaps._tcp.example.com");
        msg[2] = 0x81;
        msg[3] = 0x80;
        msg[7] = 2; // two answers
        for (prio, weight, target) in [(10u16, 5u16, "b.example.com"), (5, 0, "imap.example.com")] {
            msg.extend_from_slice(&[0xc0, 12, 0, 33, 0, 1, 0, 0, 0, 60]);
            let mut rdata = Vec::new();
            rdata.extend_from_slice(&prio.to_be_bytes());
            rdata.extend_from_slice(&weight.to_be_bytes());
            rdata.extend_from_slice(&993u16.to_be_bytes());
            for l in target.split('.') {
                rdata.push(l.len() as u8);
                rdata.extend_from_slice(l.as_bytes());
            }
            rdata.push(0);
            msg.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
            msg.extend_from_slice(&rdata);
        }
        assert_eq!(srv::parse(id, &msg), Some(("imap.example.com".to_string(), 993)));
        assert_eq!(srv::parse(id + 1, &msg), None, "another query's answer");
    }

    #[test]
    fn txt_answers_are_parsed() {
        let id = 0x4321;
        let query = srv::query_typed(id, "_dmarc.example.com", 16);
        assert_eq!(query[11], 1, "EDNS0 announced");
        assert_eq!(&query[query.len() - 11..query.len() - 8], &[0, 0, 41]);
        // The answer: the question without the OPT record, then the TXT records.
        let mut msg = query[..query.len() - 11].to_vec();
        msg[2] = 0x81;
        msg[3] = 0x80;
        msg[7] = 2;
        msg[11] = 0;
        for strings in [vec!["v=DMARC1; p=reject;", " pct=100"], vec!["other"]] {
            msg.extend_from_slice(&[0xc0, 12, 0, 16, 0, 1, 0, 0, 0, 60]);
            let mut rdata = Vec::new();
            for s in strings {
                rdata.push(s.len() as u8);
                rdata.extend_from_slice(s.as_bytes());
            }
            msg.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
            msg.extend_from_slice(&rdata);
        }
        assert_eq!(srv::parse_txt(id, &msg).unwrap(), vec!["v=DMARC1; p=reject; pct=100".to_string(), "other".to_string()]);
        assert!(srv::parse_txt(id + 1, &msg).is_err(), "another query's answer");
        let mut truncated = msg.clone();
        truncated[2] |= 0x02;
        assert!(srv::parse_txt(id, &truncated).is_err(), "truncated");
        let mut nx = msg[..query.len() - 11].to_vec();
        nx[3] = 0x83;
        nx[7] = 0;
        assert_eq!(srv::parse_txt(id, &nx).unwrap(), Vec::<String>::new(), "NXDOMAIN: no records");
        let mut servfail = nx.clone();
        servfail[3] = 0x82;
        assert!(srv::parse_txt(id, &servfail).is_err());
        let mut cut = msg.clone();
        cut.truncate(cut.len() - 3);
        assert!(srv::parse_txt(id, &cut).is_err(), "cut short");
    }

    /// Against the real internet: `cargo test autoconfig_live -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn autoconfig_live() {
        let g = lookup("someone@gmail.com").await.unwrap();
        assert_eq!(g.server.as_ref().unwrap().host, "imap.gmail.com");
        assert_eq!(g.provider, Some("google"));
        let h = lookup("someone@hotmail.com").await.unwrap();
        assert_eq!((h.provider, h.hint), (Some("microsoft"), Some("oauth")));
        assert_eq!(srv::lookup("_imaps._tcp.fastmail.com").await.unwrap().1, 993);
        let l = lookup("someone@loopia.se").await.unwrap();
        println!("loopia: {l:?}");
        println!("one.com: {:?}", lookup("someone@one.com").await);
    }
}
