//! HTTP for calendar sources (ICS subscriptions and CalDAV accounts) and
//! the other URLs that users type: a guarded client.
//!
//! - Names resolve through [`PolicyResolver`] inside reqwest's own connect (no
//!   rebinding gap) and proxies from the environment are ignored
//!   (`net_guard::guarded_client`); IP literals are checked here, since they
//!   never reach a resolver.
//! - Public hosts over https only (plain http too for files signed in
//!   themselves, [`CalendarHttp::for_signed_files`]). Private hosts only when the administrator
//!   lists them in `CALENDAR_ALLOWED_PRIVATE_HOSTS` ([`PrivateHosts`]); those
//!   may also use plain http. Link-local and cloud metadata addresses are
//!   refused even when listed, loopback unless a listed range is a loopback
//!   range (or a listed name resolves there).
//! - Redirects are followed by hand, at most [`MAX_REDIRECTS`], each target
//!   checked again; https never redirects to http. A redirect is not kept.
//! - The body is streamed and refused above [`MAX_BODY_BYTES`]; a connection
//!   that sends nothing for [`IDLE_TIMEOUT`], or a fetch over
//!   [`TOTAL_TIMEOUT`], fails.
//! - Conditional requests with the last copy's `ETag` / `Last-Modified`.
//! - Errors never carry the URL (it may be a secret address).

use std::net::IpAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use rave_mail::net_guard::{is_metadata_ip, is_non_public_ip};

/// Largest calendar body fetched.
pub const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the next bytes.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest a whole fetch (redirects and body) may take.
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest URL accepted.
pub const MAX_URL_LEN: usize = 4096;
/// Marks the resolver's refusals in reqwest's error chain.
pub const REFUSED_MARK: &str = "calendar host not allowed";

/// The private hosts calendar URLs may reach (`CALENDAR_ALLOWED_PRIVATE_HOSTS`).
#[derive(Debug, Clone, Default)]
pub struct PrivateHosts {
    /// Host names (lowercase) and the port they are listed with, if any.
    names: Vec<(String, Option<u16>)>,
    nets: Vec<ipnet::IpNet>,
}

impl PrivateHosts {
    /// `radicale.internal`, `radicale.internal:5232`, `192.168.1.0/24`,
    /// `192.168.1.20`, `fd12::/64`, separated by commas or white space.
    pub fn parse(raw: &str) -> Result<Self, String> {
        Self::parse_for(raw, "CALENDAR_ALLOWED_PRIVATE_HOSTS")
    }

    /// [`Self::parse`] for another setting of the same format (`var` names it in errors).
    pub fn parse_for(raw: &str, var: &str) -> Result<Self, String> {
        let mut out = PrivateHosts::default();
        for item in raw.split([',', ' ', '\t', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(net) = ipnet::IpNet::from_str(item) {
                out.nets.push(net.trunc());
                continue;
            }
            if let Ok(ip) = IpAddr::from_str(item.trim_start_matches('[').trim_end_matches(']')) {
                out.nets.push(ipnet::IpNet::from(ip));
                continue;
            }
            let (host, port) = match item.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') => {
                    (h, Some(p.parse::<u16>().map_err(|_| format!("{var}: bad port in `{item}`"))?))
                }
                _ => (item, None),
            };
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            let valid = !host.is_empty()
                && host.len() <= 253
                && host.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            if !valid {
                return Err(format!("{var}: `{item}` is not a host name, address or range"));
            }
            out.names.push((host, port));
        }
        Ok(out)
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.nets.is_empty()
    }

    /// Whether `host` is listed by name (with any port).
    pub fn name_listed(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.names.iter().any(|(n, _)| *n == host)
    }

    /// Whether `host:port` is listed by name.
    fn name_and_port_listed(&self, host: &str, port: u16) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.names.iter().any(|(n, p)| *n == host && p.is_none_or(|p| p == port))
    }

    /// Whether an address is in a listed range. Loopback counts only for a
    /// range that is itself loopback (`127.0.0.1/32`, `::1`), not `0.0.0.0/0`.
    fn ip_listed(&self, ip: IpAddr) -> bool {
        self.nets.iter().any(|n| n.contains(&ip) && (!ip.is_loopback() || n.network().is_loopback()))
    }

    /// Whether a connection to `ip` is allowed; `listed_name`: the URL named
    /// a host listed by name.
    pub fn ip_allowed(&self, ip: IpAddr, listed_name: bool) -> bool {
        let ip = canonical(ip);
        if always_refused(ip) {
            return false;
        }
        if !is_non_public_ip(ip) {
            return true;
        }
        listed_name || self.ip_listed(ip)
    }
}

/// An IPv4-mapped IPv6 address as IPv4 (so ranges and loopback apply).
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

/// Never reached, whatever is listed: cloud metadata, link-local,
/// unspecified, multicast and broadcast.
fn always_refused(ip: IpAddr) -> bool {
    if is_metadata_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.octets()[0] == 0,
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_multicast() || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// Resolves names and refuses any address the policy does not allow.
pub struct PolicyResolver {
    policy: Arc<PrivateHosts>,
}

impl PolicyResolver {
    pub fn new(policy: Arc<PrivateHosts>) -> Self {
        PolicyResolver { policy }
    }
}

impl Resolve for PolicyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let policy = Arc::clone(&self.policy);
        Box::pin(async move {
            let listed = policy.name_listed(&host);
            let addrs = tokio::net::lookup_host(format!("{host}:0")).await?;
            let mut out = Vec::new();
            for addr in addrs {
                if !policy.ip_allowed(addr.ip(), listed) {
                    return Err(format!("{REFUSED_MARK}: {host} resolves to {}", addr.ip()).into());
                }
                out.push(addr);
            }
            if out.is_empty() {
                return Err("the name does not resolve".into());
            }
            let addrs: Addrs = Box::new(out.into_iter());
            Ok(addrs)
        })
    }
}

/// Why a fetch failed (`rave-calendar`).
pub use rave_calendar::fail::FetchFail;

/// The error codes of fetches and of reading what they return (`rave-calendar`).
pub use rave_calendar::codes;

/// `webcal://` and `webcals://` as https (calendar apps' scheme for "subscribe").
pub fn normalize_url(raw: &str) -> String {
    let raw = raw.trim();
    let lower = raw.get(..10).unwrap_or(raw).to_ascii_lowercase();
    if lower.starts_with("webcals://") {
        format!("https://{}", &raw[10..])
    } else if lower.starts_with("webcal://") {
        format!("https://{}", &raw[9..])
    } else {
        raw.to_string()
    }
}

/// `scheme://host[:port]` of a URL (its path or query may be a secret).
pub fn url_display(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let host = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    match url.port() {
        Some(p) => format!("{}://{host}:{p}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    }
}

/// The validators of the copy Rave has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug)]
pub enum Fetched {
    NotModified,
    Body { bytes: Vec<u8>, validators: Validators },
}

pub struct CalendarHttp {
    client: reqwest::Client,
    policy: Arc<PrivateHosts>,
    /// Plain http to public hosts too (content signed in itself: S/MIME
    /// revocation lists, [`Self::for_signed_files`]).
    public_http: bool,
    accept: &'static str,
    max_body: usize,
}

impl CalendarHttp {
    pub fn new(policy: PrivateHosts) -> Result<Self, String> {
        Self::build(policy, format!("Rave/{} (calendar)", crate::version::server()), false, "text/calendar, application/calendar+json;q=0.1, */*;q=0.5", MAX_BODY_BYTES)
    }

    /// The same guarded client for files that are signed in themselves
    /// (S/MIME revocation lists, the server's `smime_crl`): public hosts over plain
    /// http too, as their distribution points mostly are; bodies up to
    /// `max_body`.
    pub fn for_signed_files(policy: PrivateHosts, agent: &'static str, accept: &'static str, max_body: usize) -> Result<Self, String> {
        Self::build(policy, agent.to_string(), true, accept, max_body)
    }

    fn build(policy: PrivateHosts, agent: String, public_http: bool, accept: &'static str, max_body: usize) -> Result<Self, String> {
        let policy = Arc::new(policy);
        let client = rave_mail::net_guard::guarded_client()
            .dns_resolver(Arc::new(PolicyResolver { policy: Arc::clone(&policy) }))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(IDLE_TIMEOUT)
            .timeout(TOTAL_TIMEOUT)
            .https_only(false)
            .user_agent(agent)
            .build()
            .map_err(|e| format!("calendar HTTP client: {e}"))?;
        Ok(CalendarHttp { client, policy, public_http, accept, max_body })
    }

    /// Check a URL before it is stored or fetched (not its address: names
    /// are checked when they resolve).
    pub fn check_url(&self, raw: &str) -> Result<url::Url, FetchFail> {
        check_url_with(&self.policy, raw, self.public_http)
    }

    /// GET a calendar: `NotModified` when the server says the copy with
    /// `validators` is current.
    pub async fn fetch(&self, raw_url: &str, validators: &Validators) -> Result<Fetched, FetchFail> {
        match tokio::time::timeout(TOTAL_TIMEOUT, self.fetch_inner(raw_url, validators)).await {
            Ok(r) => r,
            Err(_) => Err(FetchFail::new(codes::TIMEOUT)),
        }
    }

    async fn fetch_inner(&self, raw_url: &str, validators: &Validators) -> Result<Fetched, FetchFail> {
        let mut current = self.check_url(raw_url)?;
        for hop in 0..=MAX_REDIRECTS {
            if hop > 0 {
                // Checked again: a redirect may point anywhere.
                current = self.check_url(current.as_str())?;
            }
            let mut req = self
                .client
                .get(current.clone())
                .header(reqwest::header::ACCEPT, self.accept);
            if let Some(etag) = &validators.etag {
                req = req.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(lm) = &validators.last_modified {
                req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
            }
            let resp = req.send().await.map_err(classify)?;
            let status = resp.status();
            if status.is_redirection() && status != reqwest::StatusCode::NOT_MODIFIED {
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| FetchFail::new(codes::HTTP_STATUS).detail(format!("{} without Location", status.as_u16())))?;
                let next = current.join(location).map_err(|_| FetchFail::new(codes::BAD_URL).detail("redirect"))?;
                if current.scheme() == "https" && next.scheme() != "https" {
                    return Err(FetchFail::new(codes::HTTP_NOT_ALLOWED).detail("redirect from https to http"));
                }
                current = next;
                continue;
            }
            if status == reqwest::StatusCode::NOT_MODIFIED {
                return Ok(Fetched::NotModified);
            }
            if !status.is_success() {
                return Err(status_fail(status, resp.headers()));
            }
            if resp.content_length().is_some_and(|n| n > self.max_body as u64) {
                return Err(FetchFail::new(codes::TOO_LARGE));
            }
            let header = |name: reqwest::header::HeaderName| {
                resp.headers().get(name).and_then(|v| v.to_str().ok()).filter(|v| v.len() <= 256).map(str::to_string)
            };
            let new_validators = Validators { etag: header(reqwest::header::ETAG), last_modified: header(reqwest::header::LAST_MODIFIED) };
            let mut resp = resp;
            let mut bytes = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(classify)? {
                if bytes.len() + chunk.len() > self.max_body {
                    return Err(FetchFail::new(codes::TOO_LARGE));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(Fetched::Body { bytes, validators: new_validators });
        }
        Err(FetchFail::new(codes::REDIRECTS))
    }
}

/// One answer to a WebDAV request ([`CalendarHttp::send_once`]).
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Vec<u8>,
}

impl CalendarHttp {
    /// One request, no redirects followed (the caller decides), the URL
    /// checked first, the body streamed and refused above `max_body`. Any
    /// status is returned as is.
    pub async fn send_once(
        &self,
        method: &str,
        url: &url::Url,
        headers: &[(&'static str, String)],
        body: Option<&str>,
        max_body: usize,
    ) -> Result<Answer, FetchFail> {
        let url = self.check_url(url.as_str())?;
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| FetchFail::new(codes::BAD_URL).detail("method"))?;
        let mut req = self.client.request(method, url);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        if let Some(b) = body {
            if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
                req = req.header(reqwest::header::CONTENT_TYPE, "application/xml; charset=utf-8");
            }
            req = req.body(b.to_string());
        }
        let work = async {
            let mut resp = req.send().await.map_err(classify)?;
            if resp.content_length().is_some_and(|n| n > max_body as u64) {
                return Err(FetchFail::new(codes::TOO_LARGE));
            }
            let status = resp.status().as_u16();
            let headers = resp.headers().clone();
            let mut bytes = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(classify)? {
                if bytes.len() + chunk.len() > max_body {
                    return Err(FetchFail::new(codes::TOO_LARGE));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Answer { status, headers, body: bytes })
        };
        match tokio::time::timeout(TOTAL_TIMEOUT, work).await {
            Ok(r) => r,
            Err(_) => Err(FetchFail::new(codes::TIMEOUT)),
        }
    }
}

/// The fail for an unexpected status (see `status_fail`).
pub fn status_fail_of(status: u16, headers: &reqwest::header::HeaderMap) -> FetchFail {
    status_fail(reqwest::StatusCode::from_u16(status).unwrap_or(reqwest::StatusCode::BAD_GATEWAY), headers)
}

/// See [`CalendarHttp::check_url`].
pub fn check_url(policy: &PrivateHosts, raw: &str) -> Result<url::Url, FetchFail> {
    check_url_with(policy, raw, false)
}

/// [`check_url`], with plain http to public hosts allowed when `public_http`.
fn check_url_with(policy: &PrivateHosts, raw: &str, public_http: bool) -> Result<url::Url, FetchFail> {
    let raw = normalize_url(raw);
    if raw.len() > MAX_URL_LEN || raw.chars().any(char::is_control) {
        return Err(FetchFail::new(codes::BAD_URL));
    }
    let url = url::Url::parse(&raw).map_err(|_| FetchFail::new(codes::BAD_URL))?;
    let https = match url.scheme() {
        "https" => true,
        "http" => false,
        _ => return Err(FetchFail::new(codes::BAD_URL).detail("scheme")),
    };
    // Credentials in the URL would travel to every redirect target.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(FetchFail::new(codes::BAD_URL).detail("credentials"));
    }
    let port = url.port_or_known_default().ok_or_else(|| FetchFail::new(codes::BAD_URL))?;
    let listed_private = match url.host() {
        Some(url::Host::Ipv4(ip)) => check_ip(policy, ip.into())?,
        Some(url::Host::Ipv6(ip)) => check_ip(policy, ip.into())?,
        Some(url::Host::Domain(d)) => {
            if d.is_empty() || d.parse::<IpAddr>().is_ok() {
                return Err(FetchFail::new(codes::BAD_URL));
            }
            if policy.name_listed(d) {
                if !policy.name_and_port_listed(d, port) {
                    return Err(FetchFail::new(codes::REFUSED).detail(format!("port {port}")));
                }
                true
            } else {
                false
            }
        }
        None => return Err(FetchFail::new(codes::BAD_URL)),
    };
    if !https && !listed_private && !public_http {
        return Err(FetchFail::new(codes::HTTP_NOT_ALLOWED));
    }
    Ok(url)
}

/// An IP literal: allowed or not, and whether it is a listed private one.
fn check_ip(policy: &PrivateHosts, ip: IpAddr) -> Result<bool, FetchFail> {
    if !policy.ip_allowed(ip, false) {
        return Err(FetchFail::new(codes::REFUSED));
    }
    Ok(is_non_public_ip(canonical(ip)))
}

fn status_fail(status: reqwest::StatusCode, headers: &reqwest::header::HeaderMap) -> FetchFail {
    match status.as_u16() {
        404 | 410 => FetchFail::new(codes::NOT_FOUND).detail(status.as_u16().to_string()),
        401 | 403 => FetchFail::new(codes::DENIED).detail(status.as_u16().to_string()),
        429 | 503 => {
            let retry_after = headers
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            FetchFail { code: codes::RATE_LIMITED, detail: Some(status.as_u16().to_string()), retry_after }
        }
        s => FetchFail::new(codes::HTTP_STATUS).detail(s.to_string()),
    }
}

/// A reqwest error as a fail, without the URL.
fn classify(e: reqwest::Error) -> FetchFail {
    let timeout = e.is_timeout();
    let chain = format!("{:?}", e.without_url());
    if chain.contains(REFUSED_MARK) {
        return FetchFail::new(codes::REFUSED);
    }
    if timeout {
        return FetchFail::new(codes::TIMEOUT);
    }
    if chain.contains("certificate") || chain.contains("Certificate") {
        return FetchFail::new(codes::CONNECT).detail("certificate");
    }
    if chain.contains("does not resolve") || chain.contains("failed to lookup") || chain.contains("dns error") {
        return FetchFail::new(codes::CONNECT).detail("name");
    }
    FetchFail::new(codes::CONNECT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(raw: &str) -> PrivateHosts {
        PrivateHosts::parse(raw).unwrap()
    }

    #[test]
    fn webcal_links_become_https() {
        assert_eq!(normalize_url(" webcal://example.com/a.ics "), "https://example.com/a.ics");
        assert_eq!(normalize_url("WEBCALS://example.com/a.ics"), "https://example.com/a.ics");
        assert_eq!(normalize_url("https://example.com/a.ics"), "https://example.com/a.ics");
    }

    #[test]
    fn the_allowlist_reads_names_ports_and_ranges() {
        let p = policy("radicale.internal:5232, cal.lan 192.168.1.0/24,10.0.0.7 fd12::/64");
        assert!(p.name_and_port_listed("radicale.internal", 5232));
        assert!(!p.name_and_port_listed("radicale.internal", 80));
        assert!(p.name_and_port_listed("CAL.LAN.", 8080));
        assert!(p.ip_allowed("192.168.1.20".parse().unwrap(), false));
        assert!(p.ip_allowed("10.0.0.7".parse().unwrap(), false));
        assert!(!p.ip_allowed("10.0.0.8".parse().unwrap(), false));
        assert!(p.ip_allowed("fd12::5".parse().unwrap(), false));
        assert!(p.ip_allowed("::ffff:192.168.1.9".parse().unwrap(), false), "mapped IPv4");
        assert!(PrivateHosts::parse("bad host!").is_err());
        assert!(PrivateHosts::parse("host:99999").is_err());
        assert!(PrivateHosts::parse("").unwrap().is_empty());
    }

    #[test]
    fn metadata_link_local_and_loopback_stay_refused() {
        // Everything listed, still refused.
        let p = policy("0.0.0.0/0, ::/0");
        for ip in ["169.254.169.254", "169.254.10.1", "fe80::1", "fd00:ec2::254", "168.63.129.16", "100.100.100.200", "192.0.0.192", "0.0.0.0", "224.0.0.1"] {
            assert!(!p.ip_allowed(ip.parse().unwrap(), true), "{ip}");
        }
        // Loopback only through a loopback range (or a listed name).
        assert!(!p.ip_allowed("127.0.0.1".parse().unwrap(), false));
        assert!(policy("127.0.0.1/32").ip_allowed("127.0.0.1".parse().unwrap(), false));
        assert!(!policy("127.0.0.1/32").ip_allowed("127.0.0.2".parse().unwrap(), false));
        assert!(p.ip_allowed("127.0.0.1".parse().unwrap(), true));
        // Nothing listed: private refused, public fine.
        let none = PrivateHosts::default();
        assert!(!none.ip_allowed("192.168.1.1".parse().unwrap(), false));
        assert!(none.ip_allowed("93.184.215.14".parse().unwrap(), false));
    }

    #[test]
    fn urls_are_checked_before_any_request() {
        let none = PrivateHosts::default();
        assert!(check_url(&none, "https://calendar.example.com/feed.ics").is_ok());
        assert!(check_url(&none, "webcal://calendar.example.com/feed.ics").is_ok());
        assert!(check_url(&none, "https://calendar.example.com:8443/feed.ics").is_ok());
        let code = |p: &PrivateHosts, u: &str| check_url(p, u).unwrap_err().code;
        assert_eq!(code(&none, "http://calendar.example.com/feed.ics"), codes::HTTP_NOT_ALLOWED);
        assert_eq!(code(&none, "ftp://calendar.example.com/feed.ics"), codes::BAD_URL);
        assert_eq!(code(&none, "https://user:pw@calendar.example.com/feed.ics"), codes::BAD_URL);
        assert_eq!(code(&none, "https://192.168.1.20/feed.ics"), codes::REFUSED);
        assert_eq!(code(&none, "https://[::1]/feed.ics"), codes::REFUSED);
        assert_eq!(code(&none, "https://169.254.169.254/latest/meta-data"), codes::REFUSED);
        assert_eq!(code(&none, "https://0x7f000001/feed.ics"), codes::REFUSED, "numeric host spellings are IPs");
        assert_eq!(code(&none, "not a url"), codes::BAD_URL);

        let lan = policy("radicale.internal:5232, 192.168.1.0/24");
        assert!(check_url(&lan, "http://radicale.internal:5232/cal.ics").is_ok());
        assert_eq!(code(&lan, "http://radicale.internal:80/cal.ics"), codes::REFUSED);
        assert!(check_url(&lan, "http://192.168.1.20:5232/cal.ics").is_ok());
        assert_eq!(code(&lan, "http://192.168.2.20/cal.ics"), codes::REFUSED);
        assert_eq!(code(&lan, "https://169.254.169.254/"), codes::REFUSED);

        // Signed files: public http too, the private hosts as before.
        assert!(check_url_with(&none, "http://crl.example.com/ca.crl", true).is_ok());
        assert_eq!(check_url_with(&none, "http://192.168.1.20/ca.crl", true).unwrap_err().code, codes::REFUSED);
        assert_eq!(check_url_with(&none, "http://169.254.169.254/latest", true).unwrap_err().code, codes::REFUSED);
        assert_eq!(check_url_with(&none, "ldap://crl.example.com/ca.crl", true).unwrap_err().code, codes::BAD_URL);
    }
}
